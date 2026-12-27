//! Text that is JSON (tool arguments, a tool's JSON output) is read token by token, so no
//! pattern has to read escaped JSON. Each string is decoded and detected on its own (a string
//! that is JSON itself recurses), and what is found is mapped back to bytes of the text. A value
//! under a credential-named key is one finding whole, a string or any number, unless it cannot be a
//! secret (`weak.rs`): then it is read as any other string. Ported from the previous build's redactor.

use std::ops::Range;
use std::sync::OnceLock;

use regex::Regex;

use super::{Context, Detector, Hit, Kind, context::Arguments, weak};

/// Preserve the HTTP authentication scheme, which is useful when reading a
/// request. Keep the original field classification and fingerprint the value.
pub(super) fn field_hit(key: &str, value: &str) -> Option<Hit> {
    if !weak::can_be_field_secret(key, value) {
        return None;
    }
    let mut secret = value;
    if key.eq_ignore_ascii_case("authorization")
        && let Some(arg) = weak::auth_argument(value)
        && !arg.is_empty()
    {
        secret = arg;
    }
    Some(Hit {
        kind: Kind::CredentialField,
        range: value.len() - secret.len()..value.len(),
        value: secret.to_string(),
    })
}

/// What is found in `text` read as JSON, or `None` unless the whole text is a JSON object, array
/// or string.
pub(super) fn detect_json(det: &Detector, text: &str, depth: u32) -> Option<Vec<Hit>> {
    if !text.trim_start().starts_with(['{', '[', '"']) {
        return None;
    }
    let mut hits = Vec::new();
    // The last credential key decoded, by its token's range: every element of an array under it
    // shares it, so it is decoded once.
    let mut last_key: Option<((usize, usize), String)> = None;
    for tok in json_tokens(text, Field::PLAIN)?.0 {
        let raw = &text[tok.start..tok.end];
        let string = raw.starts_with('"');
        // A value under a credential-named key that cannot be a secret (too short, an id, a
        // placeholder) is read as any other string.
        let key = match tok.field {
            Field::Secret(at) => {
                if last_key.as_ref().is_none_or(|(r, _)| *r != at) {
                    last_key = Some((at, decode(&text[at.0..at.1]).0));
                }
                Some(last_key.as_ref().expect("just set").1.as_str())
            }
            _ => None,
        };
        if !string {
            if let Some(key) = key {
                // Compare numbers as detect_value does, retaining their original spelling.
                // Oversized numbers without a serde representation are gated as written.
                let can_be = match serde_json::from_str::<serde_json::Number>(raw) {
                    Ok(n) => weak::can_be_secret_number(key, &n),
                    Err(_) => weak::can_be_bare_secret(key, raw, true),
                };
                if can_be {
                    hits.push(Hit {
                        kind: Kind::CredentialField,
                        range: tok.start..tok.end,
                        value: raw.to_string(),
                    });
                }
            }
            continue;
        }
        let (s, map) = decode(raw);
        let mut push = |mut hit: Hit| {
            let range = map.encoded(&hit.range);
            hit.range = tok.start + range.start..tok.start + range.end;
            hits.push(hit);
        };
        if let Some(hit) = key.and_then(|key| field_hit(key, &s)) {
            push(hit);
        } else {
            for hit in det.detect_at(&s, depth + 1, tok.field.context()) {
                push(hit);
            }
        }
    }
    Some(hits)
}

/// Personal-detail hits in `text` read as JSON, ignoring credential-key classification so personal
/// details that overlap secrets are still recovered on read in `PlaceholderMode::All` (ADR 0011).
pub(super) fn detect_personal_json(det: &Detector, text: &str, depth: u32) -> Option<Vec<Hit>> {
    if !text.trim_start().starts_with(['{', '[', '"']) {
        return None;
    }
    let mut hits = Vec::new();
    for tok in json_tokens(text, Field::PLAIN)?.0 {
        let raw = &text[tok.start..tok.end];
        if !raw.starts_with('"') {
            continue;
        }
        let (s, map) = decode(raw);
        for h in det.detect_personal_at(&s, depth + 1) {
            let range = map.encoded(&h.range);
            hits.push(Hit {
                kind: h.kind,
                range: tok.start + range.start..tok.start + range.end,
                value: h.value,
            });
        }
    }
    Some(hits)
}

/// A session ID is often a harmless correlation ID. Only treat a direct
/// string value in an authentication POST response as a credential. Parse
/// the complete object so nested diagnostics and following lines stay separate.
pub(super) fn auth_sessions(text: &str) -> std::collections::HashMap<Range<usize>, String> {
    let mut out = std::collections::HashMap::new();
    if !text.contains('{') || !text.contains('/') {
        return out;
    }
    static RESPONSE: OnceLock<Regex> = OnceLock::new();
    let response = RESPONSE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\bPOST[ \t]+/(?:v[0-9]+/)?(?:auth|login|sign-?in)/?[ \t]+",
            r"(?:->|=>|2[0-9]{2})[ \t]+\{"
        ))
        .expect("valid authentication response regex")
    });
    let mut at = 0;
    while let Some(header) = response.find_at(text, at) {
        at = header.end();
        let start = at - 1;
        let body = &text[start..];
        let Some((tokens, len)) = json_tokens(body, Field::AuthResponse) else {
            continue;
        };
        at = start + len;
        for tok in tokens {
            if matches!(tok.field, Field::SessionId) {
                let (value, _) = decode(&body[tok.start..tok.end]);
                if weak::opaque_token(&value) && weak::can_be_secret("token", &value) {
                    out.insert(start + tok.start + 1..start + tok.end - 1, value);
                }
            }
        }
    }
    out
}

/// Whether a key names a credential, so that its value is a secret whole.
fn is_credential_key(key: &str) -> bool {
    if weak::code_key(key) {
        return true;
    }
    if weak::is_identifier_name(key) || weak::is_pass_suffixed(key) {
        return false;
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(?:[A-Za-z0-9]*[_-]+)*(?:password|passwd|passphrase|x-access-key|pass|secret|(?:client|webhook|signing)[_-]?secret|secret[_-]?(?:access[_-]?)?key|token|personalaccesstoken|access[_-]?token|refresh[_-]?token|auth[_-]?token|api[_-]?key|apikey|private[_-]?key|authorization|credentials?)$")
            .expect("valid key regex")
    })
    .is_match(key)
}

/// Where each byte of a decoded string came from in its token.
enum Map {
    /// No escapes: decoded byte `i` is token byte `i + 1`, after the opening quote.
    Plain,
    /// For each decoded byte, the token bytes it was decoded from.
    Escaped(Vec<(usize, usize)>),
}

impl Map {
    /// The token bytes a non-empty range of decoded bytes came from.
    fn encoded(&self, r: &Range<usize>) -> Range<usize> {
        match self {
            Map::Plain => r.start + 1..r.end + 1,
            Map::Escaped(m) => m[r.start].0..m[r.end - 1].1,
        }
    }
}

/// Decode a JSON string token (quotes included, already checked by `string_end`), with where
/// each byte came from. A lone surrogate (`\ud800`), which no Rust string can hold, becomes
/// U+FFFD instead of failing, so one odd escape does not send a whole document to the text
/// scanner.
fn decode(raw: &str) -> (String, Map) {
    let inner = &raw[1..raw.len() - 1];
    if !inner.contains('\\') {
        return (inner.to_string(), Map::Plain);
    }
    let b = inner.as_bytes();
    let hex = |i: usize| {
        inner
            .get(i..i + 4)
            .and_then(|h| u32::from_str_radix(h, 16).ok())
    };
    let mut out = String::with_capacity(inner.len());
    let mut map = Vec::with_capacity(inner.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' {
            let len = inner[i..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&inner[i..i + len]);
            map.extend((i..i + len).map(|k| (k + 1, k + 2)));
            i += len;
            continue;
        }
        let (c, len) = match b[i + 1] {
            b'b' => ('\u{8}', 2),
            b'f' => ('\u{c}', 2),
            b'n' => ('\n', 2),
            b'r' => ('\r', 2),
            b't' => ('\t', 2),
            b'u' => {
                let hi = hex(i + 2).unwrap_or(0xFFFD);
                let pair = (0xD800..0xDC00).contains(&hi)
                    && b.get(i + 6..i + 8) == Some(b"\\u")
                    && hex(i + 8).is_some_and(|lo| (0xDC00..0xE000).contains(&lo));
                if pair {
                    let lo = hex(i + 8).expect("checked");
                    let c = char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00));
                    (c.unwrap_or('\u{FFFD}'), 12)
                } else {
                    (char::from_u32(hi).unwrap_or('\u{FFFD}'), 6)
                }
            }
            other => (other as char, 2),
        };
        out.push(c);
        map.extend(std::iter::repeat_n((i + 1, i + 1 + len), c.len_utf8()));
        i += len;
    }
    (out, Map::Escaped(map))
}

/// A JSON token to look into.
struct Tok {
    start: usize,
    end: usize,
    field: Field<(usize, usize)>,
}

/// Both JSON paths use the same context. A credential key is borrowed in a
/// parsed value, or stored as its token range when reading encoded JSON.
#[derive(Clone, Copy)]
pub(super) enum Field<K> {
    Text(Context),
    Secret(K),
    // Only strings in an array can be credentials here. A scalar is often a usage count.
    TokenList(K),
    Login,
    AuthResponse,
    SessionId,
    Environment,
    EnvName,
    EnvValue,
}

impl<K: Copy> Field<K> {
    pub(super) const PLAIN: Self = Self::Text(Context::Plain);

    /// Scope ambiguous names to their direct container. In particular, a pin
    /// outside an authentication object can be a hardware pin or a map marker.
    pub(super) fn member(self, name: &str, key: K) -> Self {
        if matches!(self, Self::AuthResponse)
            && (name.eq_ignore_ascii_case("sessionId") || name.eq_ignore_ascii_case("session_id"))
        {
            Self::SessionId
        } else if matches!(self, Self::Login) && name.eq_ignore_ascii_case("pin") {
            Self::Secret(key)
        } else if matches!(self, Self::Environment) && name == "name" {
            Self::EnvName
        } else if matches!(self, Self::Environment) && name == "value" {
            Self::EnvValue
        } else if ["login", "auth", "authentication"]
            .iter()
            .any(|k| name.eq_ignore_ascii_case(k))
        {
            Self::Login
        } else if name.eq_ignore_ascii_case("env") || name.eq_ignore_ascii_case("environment") {
            Self::Environment
        } else if name.eq_ignore_ascii_case("tokens") {
            Self::TokenList(key)
        } else if name.eq_ignore_ascii_case("cookie") || name.eq_ignore_ascii_case("set-cookie") {
            Self::Text(Context::Cookie)
        } else if is_credential_key(name) {
            Self::Secret(key)
        } else {
            Self::PLAIN
        }
    }

    /// Resolve a name/value pair only inside an environment object.
    pub(super) fn env_key(name: &str, key: K) -> Self {
        if is_credential_key(name) {
            Self::Secret(key)
        } else {
            Self::PLAIN
        }
    }

    /// Only called for string elements. Keep explicit flag semantics first.
    pub(super) fn argument(self, flag: Context) -> Self {
        match self {
            Self::TokenList(key) if matches!(flag, Context::Plain) => Self::Secret(key),
            Self::Text(Context::Plain) if matches!(flag, Context::Plain) => {
                Self::Text(Context::ArrayItem)
            }
            Self::SessionId | Self::TokenList(_) | Self::Text(Context::Plain) => Self::Text(flag),
            _ => self,
        }
    }

    pub(super) fn context(self) -> Context {
        match self {
            Self::Text(context) => context,
            _ => Context::Plain,
        }
    }
}

/// The strings (and numbers under credential-named keys) of a JSON document, with their byte ranges; `None` unless
/// the whole text is valid JSON. An authentication log may append metadata after the response.
/// Return the consumed length so the caller can resume at the next log entry.
/// Iterative, so nesting depth costs no stack.
fn json_tokens(text: &str, root: Field<(usize, usize)>) -> Option<(Vec<Tok>, usize)> {
    // A field applies to the elements of an array but not the members of an object.
    // A command flag only applies to the immediately following string at the same level.
    enum Frame {
        Obj {
            parent: Field<(usize, usize)>,
            field: Field<(usize, usize)>,
            env_name: Option<(usize, usize)>,
            env_value: Option<usize>,
        },
        Arr {
            field: Field<(usize, usize)>,
            args: Arguments,
        },
    }
    #[derive(PartialEq)]
    enum Want {
        Value,
        ValueOrEnd,
        Key,
        KeyOrEnd,
        Colon,
        CommaOrEnd,
    }
    let b = text.as_bytes();
    let (mut toks, mut stack) = (Vec::new(), Vec::new());
    let (mut want, mut i) = (Want::Value, 0);
    loop {
        if matches!(root, Field::AuthResponse) && stack.is_empty() && want == Want::CommaOrEnd {
            return Some((toks, i));
        }
        while matches!(b.get(i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            if matches!(root, Field::AuthResponse) && matches!(b[i], b'\n' | b'\r') {
                return None;
            }
            i += 1;
        }
        let Some(&c) = b.get(i) else {
            return (stack.is_empty() && want == Want::CommaOrEnd).then_some((toks, i));
        };
        match want {
            Want::Value | Want::ValueOrEnd => {
                if want == Want::ValueOrEnd && c == b']' {
                    stack.pop();
                    i += 1;
                    want = Want::CommaOrEnd;
                    continue;
                }
                let field = match stack.last_mut() {
                    Some(Frame::Obj { field, .. }) => *field,
                    Some(Frame::Arr { field, args }) => {
                        if c != b'"' {
                            args.advance("");
                        }
                        *field
                    }
                    None => root,
                };
                match c {
                    b'"' => {
                        let end = string_end(b, i)?;
                        let field = if let Some(Frame::Arr { args, .. }) = stack.last_mut() {
                            let arg = &text[i + 1..end - 1];
                            let flag = if arg.contains('\\')
                                && (matches!(args, Arguments::Start)
                                    || arg.starts_with(['-', '\\']))
                            {
                                args.advance(&decode(&text[i..end]).0)
                            } else {
                                args.advance(arg)
                            };
                            field.argument(flag)
                        } else {
                            field
                        };
                        if let Some(Frame::Obj {
                            env_name,
                            env_value,
                            ..
                        }) = stack.last_mut()
                        {
                            match field {
                                Field::EnvName => *env_name = Some((i, end)),
                                Field::EnvValue => *env_value = Some(toks.len()),
                                _ => {}
                            }
                        }
                        toks.push(Tok {
                            start: i,
                            end,
                            field,
                        });
                        i = end;
                    }
                    b'{' => {
                        stack.push(Frame::Obj {
                            parent: field,
                            field: Field::PLAIN,
                            env_name: None,
                            env_value: None,
                        });
                        i += 1;
                        want = Want::KeyOrEnd;
                        continue;
                    }
                    b'[' => {
                        stack.push(Frame::Arr {
                            field,
                            args: Arguments::default(),
                        });
                        i += 1;
                        want = Want::ValueOrEnd;
                        continue;
                    }
                    b't' | b'f' | b'n' => {
                        let lit = [&b"true"[..], b"false", b"null"]
                            .into_iter()
                            .find(|l| b[i..].starts_with(l))?;
                        i += lit.len();
                    }
                    b'-' | b'0'..=b'9' => {
                        let end = number_end(b, i)?;
                        if matches!(field, Field::Secret(_)) {
                            toks.push(Tok {
                                start: i,
                                end,
                                field,
                            });
                        }
                        i = end;
                    }
                    _ => return None,
                }
                want = Want::CommaOrEnd;
            }
            Want::Key | Want::KeyOrEnd => {
                if want == Want::KeyOrEnd && c == b'}' {
                    stack.pop();
                    i += 1;
                    want = Want::CommaOrEnd;
                    continue;
                }
                if c != b'"' {
                    return None;
                }
                let end = string_end(b, i)?;
                let Some(Frame::Obj { parent, field, .. }) = stack.last_mut() else {
                    return None;
                };
                *field = parent.member(&decode(&text[i..end]).0, (i, end));
                toks.push(Tok {
                    start: i,
                    end,
                    field: Field::PLAIN,
                });
                i = end;
                want = Want::Colon;
            }
            Want::Colon => {
                if c != b':' {
                    return None;
                }
                i += 1;
                want = Want::Value;
            }
            Want::CommaOrEnd => {
                match (stack.last(), c) {
                    (Some(Frame::Obj { .. }), b',') => want = Want::Key,
                    (Some(Frame::Arr { .. }), b',') => want = Want::Value,
                    (Some(Frame::Obj { .. }), b'}') | (Some(Frame::Arr { .. }), b']') => {
                        // JSON members can arrive in either order. Resolve once at
                        // object close, without searching adjacent or nested objects.
                        if let Some(Frame::Obj {
                            env_name: Some((a, b)),
                            env_value: Some(v),
                            ..
                        }) = stack.pop()
                        {
                            toks[v].field = Field::env_key(&decode(&text[a..b]).0, (a, b));
                        }
                    }
                    _ => return None,
                }
                i += 1;
            }
        }
    }
}

/// The end (past the closing quote) of the JSON string starting at `b[i]`.
fn string_end(b: &[u8], i: usize) -> Option<usize> {
    let mut j = i + 1;
    loop {
        match *b.get(j)? {
            b'"' => return Some(j + 1),
            b'\\' => match *b.get(j + 1)? {
                b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => j += 2,
                b'u' if b.get(j + 2..j + 6)?.iter().all(u8::is_ascii_hexdigit) => j += 6,
                _ => return None,
            },
            0..0x20 => return None,
            _ => j += 1,
        }
    }
}

/// The end of the JSON number starting at `b[i]`.
fn number_end(b: &[u8], i: usize) -> Option<usize> {
    let digits = |j: &mut usize| {
        let s = *j;
        while b.get(*j).is_some_and(u8::is_ascii_digit) {
            *j += 1;
        }
        *j > s
    };
    let mut j = i + usize::from(b[i] == b'-');
    match *b.get(j)? {
        b'0' => j += 1,
        b'1'..=b'9' => {
            digits(&mut j);
        }
        _ => return None,
    }
    if b.get(j) == Some(&b'.') {
        j += 1;
        if !digits(&mut j) {
            return None;
        }
    }
    if matches!(b.get(j), Some(b'e' | b'E')) {
        j += 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if !digits(&mut j) {
            return None;
        }
    }
    Some(j)
}
