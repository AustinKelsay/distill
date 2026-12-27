//! Credentials in command arguments, HTTP headers and explicit statements.
//! The same context applies to a decoded JSON string and a parsed tool argument.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use regex::Regex;

use super::weak;

#[derive(Clone, Copy, Default)]
pub(super) enum Context {
    #[default]
    Plain,
    ArrayItem,
    FileOperand,
    Cookie,
    Password,
    Token,
    User,
}

/// File utilities take literal paths after `--`. Do not disable flag detection
/// for command wrappers that forward everything after `--` to another tool.
#[derive(Default)]
pub(super) enum Arguments {
    #[default]
    Start,
    Files(Context),
    Paths,
    Next(Context),
}

impl Arguments {
    pub(super) fn advance(&mut self, arg: &str) -> Context {
        let previous = match self {
            Self::Next(context) | Self::Files(context) => *context,
            Self::Paths => Context::FileOperand,
            _ => Context::Plain,
        };
        *self = match self {
            Self::Start if matches!(arg.rsplit('/').next(), Some("cp" | "mv" | "ln" | "rm")) => {
                Self::Files(Context::Plain)
            }
            Self::Files(_) if arg == "--" => Self::Paths,
            Self::Files(_) => Self::Files(Context::after(arg)),
            Self::Paths => Self::Paths,
            _ => Self::Next(Context::after(arg)),
        };
        previous
    }
}

impl Context {
    pub(super) fn after(flag: &str) -> Self {
        match flag {
            "--password" | "--passwd" => Self::Password,
            "--token" | "--access-token" | "--auth-token" | "--api-key" | "--client-secret" => {
                Self::Token
            }
            "-u" | "--user" => Self::User,
            _ => Self::Plain,
        }
    }

    /// A flag and its argument can be separate array elements. For a user/password
    /// pair keep the username and colon. A URL after an unrelated -u is not a pair.
    pub(super) fn argument(self, word: &str) -> Option<Range<usize>> {
        let value = match self {
            Self::Password if !word.starts_with('-') && !matches!(word, "PASSWORD" | "PASSWD") => {
                word
            }
            Self::Token if !word.starts_with('-') => {
                return weak::can_be_secret("token", word).then_some(0..word.len());
            }
            Self::User => {
                let (user, password) = word.split_once(':')?;
                if user.contains('/') || password.starts_with("//") {
                    return None;
                }
                password
            }
            _ => return None,
        };
        weak::can_be_secret("password", value).then_some(word.len() - value.len()..word.len())
    }
}

const FLAG_NAME: &str = r"(?:--password|--passwd|--user|-u|--token|--access-token|--auth-token|--api-key|--client-secret)";

const QUOTED: &str = r#""(?:[^"\\]|\\[^\r\n])*"|'[^']*'"#;

/// Adjacent quoted, escaped and bare fragments make one shell word.
/// Only an unquoted, unescaped backtick can close a Markdown code span.
pub(super) fn shell_word(markdown: bool) -> String {
    let delimiter = if markdown { "`" } else { "" };
    format!(r#"(?:[^\s"'|;\\{delimiter}]|\\[^\r\n]|{QUOTED})+"#)
}

fn inline_argument(code: &str, pending: Context) -> bool {
    static WORD: OnceLock<Regex> = OnceLock::new();
    let word = WORD.get_or_init(|| {
        Regex::new(&format!(r"\A{}\z", shell_word(false))).expect("valid shell word")
    });
    // Markdown itself can delimit a password with spaces. Check the whole
    // phrase for a mix of characters, but avoid commands like `echo build9!`.
    word.is_match(code)
        || (matches!(pending, Context::Password)
            && weak::mixed_password(code)
            && code.split_whitespace().next().is_some_and(|first| {
                !first
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b"-_./".contains(&b))
            }))
}

/// Pair backticks in a quotation independently of the containing command.
/// A label can mention an option or contain an actual example with a value.
fn inline_quotes(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    static QUOTES: OnceLock<Regex> = OnceLock::new();
    let quotes = QUOTES.get_or_init(|| {
        // Shell words can combine bare prefixes with quoted fragments.
        Regex::new(&format!(
            r#"(?:^|[ \t]|((?:=|--?[\w-]+(?:[ \t]+|=))[^\s"'`]*)|(?:^|[ \t])([^\s"'`=]+))({QUOTED})"#
        ))
        .expect("valid shell quotes")
    });
    let mut from = 0;
    std::iter::from_fn(move || {
        while let Some(c) = quotes.captures_at(text, from) {
            let m = c.get(3).expect("quoted argument");
            let word = m.as_str();
            // In prose an apostrophe inside a word can otherwise pair
            // with the opening quote of a later argument.
            if c.get(2).is_some()
                && word.starts_with('\'')
                && word[1..].starts_with(char::is_alphanumeric)
                && word[..word.len() - 1]
                    .ends_with(|c: char| c.is_whitespace() || matches!(c, '`' | '='))
            {
                from = m.start() + 1;
                continue;
            }
            from = m.end();
            if !word.contains('`') {
                continue;
            }
            if quotes
                .captures_iter(&word[1..word.len() - 1])
                .any(|nested| nested.get(1).is_some() && nested[3].contains('`'))
            {
                // Quoted prose can enclose the entire command. Look inside
                // it for option values instead of treating it as one value.
                from = m.start() + 1;
                continue;
            }
            return Some(m.range());
        }
        None
    })
}

/// A command can contain several flags. Only the final word can request
/// an argument from the next code span.
fn inline_command(code: &str) -> Option<Context> {
    if unquote(code, 0..code.len()).start != 0 {
        return None;
    }
    let last = code.split_whitespace().next_back()?;
    let flag = Context::after(last.strip_suffix('=').unwrap_or(last));
    code.split_whitespace()
        .any(|word| {
            let name = word.split_once('=').map_or(word, |(name, _)| name);
            !matches!(Context::after(name), Context::Plain)
        })
        .then_some(flag)
}

#[derive(Clone, Copy)]
struct InlineSpan {
    end: usize,
    flag: Option<Context>,
    // Last delimiter of the adjacent value, or the command's own end.
    through: usize,
    // A competing command can prevent this span from opening on its
    // own, but a preceding flag can still claim it as its argument.
    argument_only: bool,
}

/// Match equal-width runs. A stray backtick cannot close in the middle
/// of a later command or its adjacent argument. A complete enclosing
/// span still owns all of its literal backticks.
fn inline_spans(
    text: &str,
    runs: &mut Vec<Range<usize>>,
    boundaries: &mut Vec<Range<usize>>,
    values: &mut Vec<Range<usize>>,
) {
    let mut next = HashMap::new();
    let mut spans: Vec<Option<InlineSpan>> = vec![None; runs.len()];
    let mut command: Option<(usize, bool)> = None;
    for (i, run) in runs.iter().enumerate().rev() {
        let Some(end) = next.insert(run.len(), i) else {
            continue;
        };
        let code = &text[run.end..runs[end].start];
        let flag = inline_command(code);
        let mut through = end;
        if !matches!(flag, None | Some(Context::Plain))
            && let Some(Some(value)) = spans.get(end + 1)
            && value.flag.is_none()
        {
            let gap = &text[runs[end].end..runs[end + 1].start];
            if !gap.is_empty() && gap.bytes().all(|b| matches!(b, b' ' | b'\t')) {
                through = value.end;
            }
        }
        let mut direct = Vec::new();
        if flag.is_some() && through == end {
            flags(code, Context::Plain, &mut direct);
        }
        // Keep a complete command when its closer doubles as a possible
        // opener in the following prose. A plain span at that boundary
        // can only be used as the adjacent value of a preceding flag.
        let overlap = command.filter(|&(start, _)| start <= end);
        let argument_only = overlap.is_some_and(|(start, guarded)| {
            if flag.is_none()
                || (start < end && inline_command(&text[run.end..runs[start].start]).is_none())
            {
                return true;
            }
            if through > end {
                return false;
            }
            // A flag mention cannot claim a password that starts in
            // the next command. A guarded later command only yields
            // when its opener sits inside an earlier password literal.
            let boundary = runs[start].start - run.end;
            !direct
                .iter()
                .any(|arg| arg.start < boundary && (!guarded || arg.end > boundary))
        });
        spans[i] = Some(InlineSpan {
            end,
            flag,
            through,
            argument_only,
        });
        if argument_only {
            continue;
        }
        // A flag with a separate argument establishes its own boundary.
        // Otherwise a flag in the prose between two code spans could
        // turn the first closing delimiter into an opener.
        let before = &text[..run.start];
        if flag.is_some()
            && (through > end
                || before.is_empty()
                || before.ends_with(char::is_whitespace)
                || (!before.ends_with(char::is_alphanumeric)
                    && !code.starts_with(char::is_whitespace)
                    && !code.ends_with(char::is_whitespace)))
        {
            command = Some((i, through > end || !direct.is_empty()));
        }
    }
    let mut at = 0;
    while at < runs.len() {
        let open = &runs[at];
        let span = spans[at];
        at += 1;
        let Some(span) = span.filter(|span| !span.argument_only) else {
            continue;
        };
        at = span.through + 1;
        let Some(flag) = span.flag else { continue };
        boundaries.extend([open.clone(), runs[span.end].clone()]);
        if span.through > span.end {
            let range = runs[span.end + 1].end..runs[span.through].start;
            let arg = unquote(text, range.clone());
            if inline_argument(&text[range], flag)
                && let Some(r) = flag.argument(&text[arg.clone()])
            {
                values.push(unquote(text, arg.start + r.start..arg.start + r.end));
            }
        }
    }
    runs.clear();
}

/// Split only at inline commands. A trailing flag can take an adjacent
/// inline literal, but cannot consume prose or the next command.
fn command_sections(
    text: &str,
    values: &mut Vec<Range<usize>>,
) -> impl Iterator<Item = Range<usize>> + use<> {
    let mut boundaries = Vec::new();
    if text.contains('`') && (text.contains("--") || text.contains("-u")) {
        // Only credential assignments and flags introduce protected words.
        // A colon in prose does not turn the following quotation into a value.
        static DELIMITERS: OnceLock<Regex> = OnceLock::new();
        let delimiters = DELIMITERS.get_or_init(|| {
            let assignment = super::assign::ASSIGNMENT_PREFIX;
            let word = shell_word(true);
            Regex::new(&format!(
                r"(?:(?:{assignment})|{FLAG_NAME}(?:[ \t]+|=)){word}|\\[\\`]|`+|[\r\n]"
            ))
            .expect("valid command delimiter regex")
        });
        let mut quotes = inline_quotes(text).peekable();
        let mut outer = Vec::new();
        let mut inner = Vec::new();
        for d in delimiters.find_iter(text) {
            if d.as_str().contains(['\r', '\n']) {
                inline_spans(text, &mut inner, &mut boundaries, values);
                inline_spans(text, &mut outer, &mut boundaries, values);
                continue;
            }
            if !d.as_str().starts_with('`') {
                continue;
            }
            while quotes.next_if(|r| r.end <= d.start()).is_some() {
                inline_spans(text, &mut inner, &mut boundaries, values);
            }
            if quotes.peek().is_some_and(|r| r.start <= d.start()) {
                inner.push(d.range());
            } else {
                outer.push(d.range());
            }
        }
        inline_spans(text, &mut inner, &mut boundaries, values);
        inline_spans(text, &mut outer, &mut boundaries, values);
    }
    // An inner pair closes first. Split at the delimiters in source order.
    boundaries.sort_unstable_by_key(|r| r.start);
    let mut from = 0;
    boundaries
        .into_iter()
        .chain(std::iter::once(text.len()..text.len()))
        .map(move |r| {
            let section = from..r.start;
            from = r.end;
            section
        })
        .filter(|r| !r.is_empty())
}

pub(super) fn credentials(text: &str, context: Context) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    if matches!(context, Context::Cookie) {
        cookies(text, 0, &mut out);
    }
    if text.contains(':') {
        static HEADER: OnceLock<Regex> = OnceLock::new();
        let header = HEADER.get_or_init(|| {
            Regex::new(r"(?i)\b(?:set-)?cookie[ \t]*:").expect("valid header regex")
        });
        for h in header.find_iter(text) {
            cookies(text, h.end(), &mut out);
        }
    }
    // An auth_token cookie is also an assignment. Its semicolon belongs
    // to the header, whereas a shell or config value can contain one.
    out.sort_unstable_by_key(|r| r.start);
    let path = matches!(context, Context::FileOperand);
    let mut assignments = Vec::new();
    for section in command_sections(text, &mut assignments) {
        let part = &text[section.clone()];
        let mut found = super::assign::assignments(
            part,
            |at| {
                out.binary_search_by_key(&(section.start + at), |r| r.start)
                    .is_ok_and(|i| text[out[i].end..].starts_with(';'))
            },
            path,
        );
        if !path && (part.contains("-u") || part.contains("--")) {
            flags(part, context, &mut found);
        }
        assignments.extend(
            found
                .into_iter()
                .map(|r| section.start + r.start..section.start + r.end),
        );
    }
    out.retain(|r| weak::can_be_secret("cookie", &text[r.clone()]));
    out.extend(assignments);
    // Skip the more detailed prose rules for ordinary log lines and tool output.
    static CUE: OnceLock<Regex> = OnceLock::new();
    let cue = CUE.get_or_init(|| {
        Regex::new(
            r"(?i)pass|key|token|use|enter|type|try|contrase|clave|recovery|backup|credential|vault",
        )
        .expect("valid disclosure cues")
    });
    if cue.is_match(text) {
        disclosures(text, &mut out);
        password_instructions(text, &mut out);
        passphrases(text, &mut out);
        key_instructions(text, &mut out);
        introduced_api_keys(text, &mut out);
        recovery_codes(text, &mut out);
    }
    if let Some(range) = context.argument(text) {
        out.push(range);
    }
    out
}

fn flags(text: &str, context: Context, out: &mut Vec<Range<usize>>) {
    static FLAG: OnceLock<Regex> = OnceLock::new();
    let flag = FLAG.get_or_init(|| {
        let word = shell_word(false);
        Regex::new(&format!(r"(?:^|[\s`])({FLAG_NAME})(?:[ \t]+|=)({word})"))
            .expect("valid credential flag regex")
    });
    for c in flag.captures_iter(text) {
        let word = c.get(2).expect("argument");
        let attached = matches!(context, Context::ArrayItem)
            && text.starts_with(&c[1])
            && text.as_bytes().get(c[1].len()) == Some(&b'=')
            && word.end() == text.len();
        let range = word.range();
        if !attached && weak::flag_reference_with_period(&text[range.clone()]) {
            continue;
        }
        let arg = unquote(text, range);
        if let Some(r) = Context::after(&c[1]).argument(&text[arg.clone()]) {
            out.push(unquote(text, arg.start + r.start..arg.start + r.end));
        }
    }
}

fn unquote(text: &str, range: Range<usize>) -> Range<usize> {
    match text[range.clone()].as_bytes() {
        [b'"', .., b'"'] | [b'\'', .., b'\''] | [b'`', .., b'`'] => range.start + 1..range.end - 1,
        _ => range,
    }
}

/// Read consecutive name/value pairs, stopping at the end of this header. A bare
/// session ID in ordinary text can identify a conversation rather than a login.
fn cookies(text: &str, mut at: usize, out: &mut Vec<Range<usize>>) {
    static PAIR: OnceLock<Regex> = OnceLock::new();
    let pair = PAIR.get_or_init(|| {
        Regex::new(r#"^[ \t]*([\w.-]+)[ \t]*=[ \t]*"?([^\s;,"']*)"?[ \t]*(;?)"#)
            .expect("valid cookie pair regex")
    });
    while let Some(c) = pair.captures(&text[at..]) {
        let name = c[1].to_ascii_lowercase();
        let name = name
            .strip_prefix("__host-")
            .or_else(|| name.strip_prefix("__secure-"))
            .unwrap_or(&name);
        if matches!(
            name,
            "session"
                | "sessionid"
                | "session_id"
                | "sid"
                | "auth_token"
                | "login_ticket"
                | "csrftoken"
                | "csrf_token"
                | "xsrf-token"
                | "jsessionid"
                | "phpsessid"
                | "connect.sid"
        ) {
            let value = c.get(2).expect("cookie value");
            out.push(at + value.start()..at + value.end());
        }
        if c[3].is_empty() {
            break;
        }
        at += c.get(0).expect("whole pair").end();
    }
}

/// In prose, require a password-like value or a clearly delimited passphrase.
/// Never interpret the next ordinary word after "password is" as a credential.
fn disclosures(text: &str, out: &mut Vec<Range<usize>>) {
    static LITERAL: OnceLock<Regex> = OnceLock::new();
    let literal = LITERAL.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\b(password|passwd|passphrase|api[ _-]key|(?:access|api|auth|registry|refresh|bearer)[ _-]token)",
            r"[ \t]+(?:(?P<verb>is|was)[ \t]+)?",
            r#"(?P<literal>"[^"\r\n]+"|'[^'\r\n]+'|`[^`\r\n]+`|(?P<bare>[^\s"'`]+))"#,
        )).expect("valid disclosure regex")
    });
    for c in literal.captures_iter(text) {
        let word = c.name("literal").expect("literal");
        let quoted = c.name("bare").is_none();
        let start = word.start() + usize::from(quoted);
        let value = if quoted {
            &text[start..word.end() - 1]
        } else {
            word.as_str().trim_end_matches(['.', ',', ';'])
        };
        let name = &c[1];
        let password = name.eq_ignore_ascii_case("password") || name.eq_ignore_ascii_case("passwd");
        let phrase = name.eq_ignore_ascii_case("passphrase");
        let stated = c.name("verb").is_some();
        let plausible = if password || phrase {
            (quoted && phrase && weak::word_phrase(value) && !weak::phrase_description(value))
                || (plausible_password(value)
                    && (stated || quoted || value.starts_with(|c: char| c.is_ascii_punctuation())))
        } else {
            stated && !value.contains(char::is_whitespace) && weak::opaque_key(value)
        };
        if plausible && weak::can_be_secret(name, value) {
            out.push(start..start + value.len());
        }
    }
}

/// Verbs like "use" are common outside authentication. Require a specific
/// login instruction and a mixed literal. In Spanish, "clave" on its own
/// can also mean a map key, so require an access or unlock phrase.
fn password_instructions(text: &str, out: &mut Vec<Range<usize>>) {
    static INSTRUCTION: OnceLock<Regex> = OnceLock::new();
    static PURPOSE: OnceLock<Regex> = OnceLock::new();
    let instruction = INSTRUCTION.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\b(?:",
            r"(?P<verb>use|enter|type|try)[ \t]+",
            r"|(?:changed?|updated?|set|reset)[ \t]+(?:(?:the|my|your)[ \t]+)?(?:[\w-]+[ \t]+)?password[ \t]+to[ \t]+",
            r"|password[ \t]+for[ \t]+[\w.@-]+(?:[ \t]+is[ \t]+|[ \t]*[:=][ \t]*)",
            r"|mot[ \t]+de[ \t]+passe(?:[ \t]+est[ \t]+|[ \t]*[:=][ \t]*)",
            r"|passwort(?:[ \t]+für[ \t]+[\w.-]+)?(?:[ \t]+(?:lautet|ist)[ \t]+|[ \t]*[:=][ \t]*)",
            r"|(?P<network>for)[ \t]+(?:the[ \t]+)?(?:[\w-]+[ \t]+)?(?:wi-?fi|wlan),?[ \t]+use[ \t]+",
            r"|(?:contrase[ñn]a(?:[ \t]+(?:del|de(?:[ \t]+la)?)[ \t]+[\w-]+)?",
            r"|clave[ \t]+(?:de[ \t]+acceso|para[ \t]+(?:abrir|desbloquear)(?:[ \t]+(?:el|la))?[ \t]+[\w-]+))",
            r"(?:[ \t]+es[ \t]+|[ \t]*[:=][ \t]*)",
            r#")(?P<word>(?:"(?:[^"\\\r\n]|\\[^\r\n])+"|'[^'\r\n]+'|`[^`\r\n]+`|\S)\S*)"#,
        )).expect("valid password instruction regex")
    });
    let purpose = PURPOSE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)^[ \t]+(?:",
            r"(?P<login>to[ \t]+(?:sign[ \t]+in|log[ \t]+in|get[ \t]+into|authenticate))",
            r"(?P<target>[ \t]+(?:to|on)[ \t]+(?:(?P<web>(?:the[ \t]+)?(?:[\w-]+[ \t]+)?",
            r"(?:site|website|portal|app|dashboard))|[\w-]+))?",
            r"|(?:as|when[ \t]+(?:prompted|(?:the[ \t]+)?[\w-]+[ \t]+asks)[ \t]+for)",
            r"[ \t]+(?:(?:your|a|the)[ \t]+)?password(?P<hint>[ \t-]+hints?)?)\b",
        ))
        .expect("valid password purpose regex")
    });
    for c in instruction.captures_iter(text) {
        let word = c.name("word").expect("instruction value");
        let raw = word.as_str().trim_end_matches(['.', ',', ';']);
        let range = unquote(text, word.start()..word.start() + raw.len());
        let value = &text[range.clone()];
        let password_context = if c.name("verb").is_some() {
            let Some(suffix) = purpose.captures(&text[word.end()..]) else {
                continue;
            };
            if suffix.name("hint").is_some() {
                continue;
            }
            suffix.name("login").is_none()
                || (suffix.name("target").is_some()
                    && login_password(value, suffix.name("web").is_some()))
        } else {
            c.name("network").is_none()
        };
        if !value.contains("://")
            && (password_context || (weak::mixed_password(value) && !login_setting(value)))
            && plausible_password(value)
            && weak::can_be_secret("password", value)
        {
            out.push(range);
        }
    }
}

/// Without an explicit password label, avoid ordinary numbered usernames
/// like first_last23. A user@host or a machine name is especially likely
/// for remote shells, so require a web destination for those shapes.
fn login_password(value: &str, web: bool) -> bool {
    static NUMBERED: OnceLock<Regex> = OnceLock::new();
    static WEB: OnceLock<Regex> = OnceLock::new();
    let numbered = NUMBERED.get_or_init(|| {
        Regex::new(r"^(?:\p{Lu}\p{Ll}{7,}[0-9]{2,}|\p{L}{3,}[0-9]{2,}[-_]\p{L}{3,})$")
            .expect("valid numbered password regex")
    });
    numbered.is_match(value)
        || (web
            && WEB
                .get_or_init(|| {
                    Regex::new(r"^(?:\p{L}{4,}@\p{L}{4,}|\p{L}{3,}[-_]\p{L}{3,}[-_])[0-9]{2,}$")
                        .expect("valid web password regex")
                })
                .is_match(value))
}

/// In an instruction without the word "password", preserve usernames,
/// keyboard shortcuts and combinations of settings like WPA2+AES. A plus
/// between two mixed-case words still looks like a generated passphrase.
fn login_setting(value: &str) -> bool {
    value.contains('@')
        || value.split_whitespace().any(|part| {
            part.contains('+')
                && !part.split('+').all(|word| {
                    word.starts_with(char::is_alphabetic)
                        && word.chars().any(char::is_lowercase)
                        && word.chars().any(char::is_uppercase)
                })
        })
}

/// A length requirement ("12+characters") can also look mixed.
fn plausible_password(value: &str) -> bool {
    (weak::mixed_password(value) || word_password(value))
        && !value.split_once('+').is_some_and(|(n, unit)| {
            !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && unit.chars().all(char::is_alphabetic)
        })
}

/// Accept multiple words and digits only in explicit password statements.
/// A version, algorithm or length description often has a numeric suffix
/// followed by a unit, as in "UTF8-encoded" or "12-characters".
fn word_password(value: &str) -> bool {
    if !value.bytes().any(|b| b.is_ascii_digit())
        || !value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
    {
        return false;
    }
    let mut parts = value.split(['-', '_']);
    let first = parts.next().unwrap_or_default();
    let stem = first.trim_end_matches(|c: char| c.is_ascii_digit());
    if !stem.chars().any(char::is_lowercase) {
        return false;
    }
    let joined = stem.chars().skip(1).any(char::is_uppercase);
    let compound = parts.any(|part| part.chars().filter(|c| c.is_alphabetic()).nth(1).is_some());
    let suffix = value.rsplit('-').next().unwrap_or_default();
    if matches!(
        suffix.to_ascii_lowercase().as_str(),
        "encoded" | "encrypted" | "compatible" | "based" | "enabled" | "bit" | "bits" | "hashed"
    ) {
        return false;
    }
    // A long title-cased word with a numeric suffix can be a password
    // even without a symbol. Exclude short product names like Windows11.
    let numbered = first == value
        && stem.starts_with(char::is_uppercase)
        && stem.chars().all(char::is_alphabetic)
        && stem.chars().count() >= weak::MIN_SECRET_CHARS
        && first.len() - stem.len() >= 2;
    joined
        || numbered
        || (compound
            && (stem.len() < first.len()
                || value.contains('_')
                || value.ends_with(|c: char| c.is_ascii_digit())))
}

/// An unquoted list of words has no reliable delimiter inside a sentence.
/// Require an explicit choice or unlock instruction and inspect the clause so a
/// description of the phrase isn't shortened to a plausible-looking prefix.
fn passphrases(text: &str, out: &mut Vec<Range<usize>>) {
    static CHOICE: OnceLock<Regex> = OnceLock::new();
    let choice = CHOICE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\b(?:",
            r"vault[ \t]+(?:pass)?phrase[ \t]+(?:I|we)[ \t]+",
            r"(?:chose|picked|selected|used|set)[ \t]+(?:is|was)",
            r"|unlock[ \t]+(?:[\w-]+[ \t]+)+with[ \t]+(?:the[ \t]+)?passphrase",
            r"|(?:I|we)[ \t]+(?:picked|chose|selected|set)[ \t]+(?:a|the|my|our)[ \t]+passphrase",
            r"(?:[ \t]+for[ \t]+[\w-]+)?\.[ \t]+it(?:['’]s|[ \t]+is)",
            r"|(?:my|our|the)[ \t]+passphrase[ \t]+for[ \t]+[\w-]+[ \t]+is",
            r")[ \t]+([^.!?;\r\n]+)"
        ))
        .expect("valid passphrase regex")
    });
    for c in choice.captures_iter(text) {
        let clause = c.get(1).expect("phrase");
        let end = clause.start() + clause.as_str().trim_end().len();
        let range = unquote(text, clause.start()..end);
        let value = &text[range.clone()];
        if weak::word_phrase(value)
            && !describes_phrase(value)
            && weak::can_be_field_secret("passphrase", value)
        {
            out.push(range);
        }
    }
}

fn describes_phrase(value: &str) -> bool {
    static PROSE: OnceLock<Regex> = OnceLock::new();
    // Be conservative with a bare clause. A leading adverb or past
    // participle, comparison, or time reference suggests a description
    // of the phrase ("rejected twice last night") rather than its value.
    let prose = PROSE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)^(?:\p{L}{3,}(?:ed|ly))\b|",
            r"\b(?:a|an|the|and|or|but|to|in|on|at|by|of|for|as|with|from|my|our|your|you|we|it|is|was|",
            r"no|not|never|still|very|too|than|before|after|today|yesterday|tomorrow|",
            r"words?|characters?|generated|stored|saved|shared|every|each|described|below|above)\b"
        ))
        .expect("valid description regex")
    });
    prose.is_match(value)
}

/// Read the complete word, so a path or an email cannot match by prefix.
/// Quotes, line breaks before the key and trailing punctuation stay readable.
fn introduced_api_keys(text: &str, out: &mut Vec<Range<usize>>) {
    static INTRO: OnceLock<Regex> = OnceLock::new();
    let intro = INTRO.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\bhere(?:[ \t]+is|['’]s)[ \t]+(?:(?:the|an|your|my|our|this)[ \t]+)?",
            r"api[ \t]+key[ \t]*:[ \t]*(?:\r?\n[ \t]*)?(\S+)"
        ))
        .expect("valid API key introduction regex")
    });
    for c in intro.captures_iter(text) {
        let word = c.get(1).expect("key");
        let literal = word.as_str().trim_end_matches(['.', ',', ';']);
        let range = unquote(text, word.start()..word.start() + literal.len());
        let value = &text[range.clone()];
        if value.len() >= weak::MIN_ID_SHAPED_TOKEN_CHARS
            && !value.starts_with('/')
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_+/=".contains(&b))
            && (weak::opaque_key(value) || weak::letter_key(value))
            && weak::can_be_secret("key", value)
        {
            out.push(range);
        }
    }
}

/// An instruction to paste a key, or the output of a credential generator.
/// Do not classify a hash or an arbitrary line of output on its own.
fn key_instructions(text: &str, out: &mut Vec<Range<usize>>) {
    static KEY: OnceLock<Regex> = OnceLock::new();
    let re = KEY.get_or_init(|| Regex::new(concat!(
        r"(?i)\b(?:",
        r"(?:paste|copy|enter)[ \t]+(?:(?:this|your|the)[ \t]+)?(?:api[ \t]+)?(?:key|token)(?:[ \t]+(?:here|into[ \t]+[\w.-]+))?",
        r"|(?:new|generated|temporary)[ \t]+(?:[\w.-]+[ \t]+)?(?:credentials?|key|token)",
        r"|(?P<service>credentials?[ \t]+for[ \t]+(?:(?:the|a)[ \t]+)?service[ -]account))",
        r"[ \t]*:[ \t]*(?:\r?\n[ \t]*)?(?P<key>[a-z0-9_+/=.-]+)"
    )).expect("valid key instruction regex"));
    for c in re.captures_iter(text) {
        let v = c.name("key").expect("key");
        let value = v.as_str().trim_end_matches('.');
        let plausible = if c.name("service").is_some() {
            // Require one opaque value on the line, not a prefix of a URL,
            // account email, or an instruction with more words after it.
            let tail = text[v.end()..].trim_start_matches([' ', '\t']);
            (tail.is_empty() || tail.starts_with(['\r', '\n']))
                && (weak::opaque_token(value) || weak::letter_key(value))
        } else {
            weak::opaque_key(value)
                || weak::long_key(value)
                || (weak::letter_key(value) && !text[v.end()..].starts_with('@'))
        };
        if plausible && weak::can_be_secret("key", value) {
            out.push(v.start()..v.start() + value.len());
        }
    }
}

/// Only extend a known credential, never an arbitrary pair of cache keys.
/// Keep the introduction and the second value in the same sentence.
pub(super) fn second_key(text: &str, first: &Range<usize>) -> Option<Range<usize>> {
    let tail = &text[first.end..];
    if !tail.starts_with([',', ' ', '\t']) {
        return None;
    }
    static SECOND: OnceLock<Regex> = OnceLock::new();
    let second = SECOND.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)^(?:,[ \t]*(?:and[ \t]+)?|[ \t]+and[ \t]+)",
            r"(?:(?:the[ \t]+)?second(?:[ \t]+key)?|key[ \t]+two)[ \t]+is[ \t]+(\S+)"
        ))
        .expect("valid second key regex")
    });
    let word = second.captures(tail)?.get(1)?;
    let value = word.as_str().trim_end_matches(['.', ',', ';']);
    if !weak::opaque_token(value) || !weak::can_be_secret("key", value) {
        return None;
    }
    static FIRST: OnceLock<Regex> = OnceLock::new();
    let label = FIRST.get_or_init(|| {
        Regex::new(r"(?i)\b(?:key[ \t]+one|first[ \t]+(?:api[ \t]+)?key)[ \t]+is[ \t]+\z")
            .expect("valid first key regex")
    });
    let start = first.end + word.start();
    label
        .is_match(&text[..first.start])
        .then_some(start..start + value.len())
}

/// Reuse only distinctive values explicitly disclosed in this string. Scan
/// once for exact words, without spreading a match to other events or IDs.
pub(super) fn repetitions<'a>(
    text: &str,
    disclosed: impl Iterator<Item = &'a str>,
) -> Vec<Range<usize>> {
    use std::collections::{HashMap, HashSet};
    // Group by the bare word, then match the longest known spelling including
    // any punctuation that belongs to the password itself.
    let punctuation = ['.', ',', ';'];
    let mut values: HashMap<&str, HashSet<&str>> = HashMap::new();
    for value in disclosed {
        if value.chars().nth(weak::MIN_SECRET_CHARS - 1).is_some()
            && (plausible_password(value) || weak::opaque_key(value))
        {
            values
                .entry(value.trim_end_matches(punctuation))
                .or_default()
                .insert(value);
        }
    }
    if values.is_empty() {
        return Vec::new();
    }
    static WORD: OnceLock<Regex> = OnceLock::new();
    WORD.get_or_init(|| Regex::new(r#"[^\s"'`]+"#).expect("valid word regex"))
        .find_iter(text)
        .filter_map(|m| {
            let word = m.as_str();
            values
                .get(word.trim_end_matches(punctuation))?
                .iter()
                .copied()
                .filter(|candidate| word.starts_with(*candidate))
                .map(str::len)
                .max()
                .map(|len| m.start()..m.start() + len)
        })
        .collect()
}

/// Numeric recovery codes can appear in a list. Stop at the first unrelated
/// word and preserve the separators between codes.
fn recovery_codes(text: &str, out: &mut Vec<Range<usize>>) {
    static LABEL: OnceLock<Regex> = OnceLock::new();
    static ITEM: OnceLock<Regex> = OnceLock::new();
    let label = LABEL.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:backup|recovery)[ _-]codes?(?:[ \t]+(?:are|is)[ \t]+|[ \t]*[:=][ \t]*)",
        )
        .expect("valid recovery label regex")
    });
    let item = ITEM.get_or_init(|| Regex::new(
        r"(?i)^(?P<v>[0-9]{4}-?[0-9]{4})\b(?P<sep>(?:,[ \t]*(?:and[ \t]+)?|[ \t]+(?:and|or)[ \t]+))?"
    ).expect("valid recovery code regex"));
    for h in label.find_iter(text) {
        let mut at = h.end();
        while let Some(c) = item.captures(&text[at..]) {
            let code = &c["v"];
            let end = at + code.len();
            if text[end..].starts_with('-') {
                break;
            }
            if weak::verification_code(&code.replace('-', "")) {
                out.push(at..end);
            }
            let Some(sep) = c.name("sep") else { break };
            at += sep.end();
        }
    }
}

/// Only use an immediately adjacent hardware marker. A separate GPIO section
/// elsewhere in a document must not suppress a login PIN.
pub(super) fn hardware_pin(text: &str, tag: Range<usize>) -> bool {
    let before = text[..tag.start].trim_end();
    let after = text[tag.end..].trim_start();
    ["<gpio>", "<hardware>"]
        .iter()
        .any(|open| before.ends_with(open))
        || ["<kind>hardware</kind>", "<type>gpio</type>"]
            .iter()
            .any(|marker| before.ends_with(marker) || after.starts_with(marker))
}
