//! The detector as text in, findings out. The secret cases come from the previous build's
//! redactor suite (commit `a6e4be0`, `redact.rs`): where it asserted what replaced a secret,
//! these assert the span and kind found in the original text, for secrets and personal details
//! alike. Its assertions that only checked the rewriting (JSON still valid, untouched bytes, key
//! collisions) are dropped.
//!
//! Every secret here is fake. Values shaped like real credentials are built from pieces at run
//! time, so that no secret scanner mistakes the source for a leak.

use serde_json::json;

use super::*;

/// What a detector that knows nothing about the owner finds.
fn detect(text: &str) -> Vec<Hit> {
    Detector::default().detect(text)
}

fn detect_value(v: &Value) -> Vec<ValueHit> {
    Detector::default().detect_value(v)
}

/// What `detect` finds: each hit's kind and the bytes of `text` it covers.
fn found(text: &str) -> Vec<(Kind, String)> {
    detect(text)
        .iter()
        .map(|h| (h.kind, text[h.range.clone()].to_string()))
        .collect()
}

fn hits(kind: Kind, spans: &[&str]) -> Vec<(Kind, String)> {
    spans.iter().map(|s| (kind, s.to_string())).collect()
}

/// Whether every occurrence of `needle` in `text` is inside something found.
fn covered(text: &str, needle: &str) -> bool {
    let hits = detect(text);
    text.match_indices(needle).all(|(at, _)| {
        hits.iter()
            .any(|h| h.range.start <= at && at + needle.len() <= h.range.end)
    })
}

/// The same JSON cut short, so it no longer parses and the text scanner reads it.
fn cut(json: &str) -> &str {
    &json[..json.len() - 1]
}

fn tinfoil() -> String {
    ["tk", "_", &"Ab1".repeat(16)].concat()
}

#[test]
fn catches_planted_secrets() {
    let ant = ["sk-", "ant-", "api03-", &"Zz9".repeat(9)].concat();
    let gh = ["gh", "p_", &"Ab1".repeat(12)].concat();
    let aws = ["AK", "IA", "EXAMPLEFAKEKEY00"].concat();
    let text = format!("key {ant} and {gh} {aws} password=hunter2hunter2 at /work/proj");
    assert_eq!(
        found(&text),
        [
            (Kind::AnthropicKey, ant),
            (Kind::GithubToken, gh),
            (Kind::AwsAccessKey, aws),
            (Kind::AssignedSecret, "hunter2hunter2".into()),
        ]
    );
}

#[test]
fn every_pattern_finds_its_kind() {
    let cases = [
        (
            Kind::OpenaiKey,
            ["sk-", "proj-", &"Fake0".repeat(5)].concat(),
        ),
        (
            Kind::GithubToken,
            ["github", "_pat_", &"Fake0".repeat(9)].concat(),
        ),
        (Kind::SlackToken, ["xo", "xb-", "fake-0000-fake"].concat()),
        (Kind::TinfoilKey, tinfoil()),
        (
            Kind::GoogleApiKey,
            ["AI", "za", &"Fake0".repeat(7)].concat(),
        ),
        (
            Kind::StripeKey,
            ["sk", "_test_", &"Fake0".repeat(5)].concat(),
        ),
        (
            Kind::Jwt,
            [
                "ey",
                "JhbGciOiJIUzI1",
                ".ey",
                "JzdWIiOiJ0ZXN0",
                ".c2lnbmF0dXJlX2Zha2U",
            ]
            .concat(),
        ),
        (Kind::NostrSecret, ["ns", "ec1", &"q".repeat(58)].concat()),
    ];
    for (kind, secret) in cases {
        assert_eq!(found(&format!("x {secret} y")), [(kind, secret.clone())]);
    }
    // The token after `Bearer`, not the word.
    assert_eq!(
        found("Authorization: Bearer fake0value0for0tests0only now"),
        hits(Kind::Bearer, &["fake0value0for0tests0only"])
    );
    // An Anthropic key is not also an OpenAI one: the earlier rule wins a tie.
    let ant = ["sk-", "ant-", &"Fake0".repeat(5)].concat();
    assert_eq!(found(&ant), [(Kind::AnthropicKey, ant.clone())]);
}

#[test]
fn catches_truncated_private_keys() {
    let begin = ["-----BEGIN EC ", "PRIVATE KEY-----"].concat();
    let text = format!("--- head ---\n{begin}\nMHcCAQEEIB3abc+/def=\nMore");
    assert_eq!(
        found(&text),
        [(
            Kind::PrivateKey,
            format!("{begin}\nMHcCAQEEIB3abc+/def=\nMore")
        )]
    );
}

#[test]
fn catches_credential_fields_and_quoted_json() {
    let v = json!({"input": {"user": "me", "password": "plaintext-pass-1"}});
    assert_eq!(
        detect_value(&v),
        [ValueHit {
            path: vec![0, 0],
            key: false,
            hit: Hit {
                kind: Kind::CredentialField,
                range: 0..16,
                value: "plaintext-pass-1".into(),
            },
        }]
    );
    let args = r#"{"password":"plaintext-pass-12345","token":"plaintext-token-12345","n":1}"#;
    assert_eq!(
        found(args),
        hits(
            Kind::CredentialField,
            &["plaintext-pass-12345", "plaintext-token-12345"]
        )
    );
}

/// Where `detect_value` finds something: each path, and whether it is a key.
fn places(v: &Value) -> Vec<(Vec<usize>, bool, Kind, String)> {
    let mut out: Vec<_> = detect_value(v)
        .into_iter()
        .map(|h| (h.path, h.key, h.hit.kind, h.hit.value))
        .collect();
    out.sort();
    out
}

#[test]
fn catches_prefixed_secret_names() {
    let text = "TINFOIL_API_KEY=plaintext-value-0001 DB_PASSWORD: plaintext-value-0002 \
                \"GH_TOKEN\": \"plaintext-value-0003\" SSH_PRIVATE_KEY=plaintext-value-0004 \
                MAX_TOKENS=4096 csrf_token=short {\\\"LLM_API_KEY\\\": \\\"plaintext-value-0005\\\"}";
    assert_eq!(
        found(text),
        hits(
            Kind::AssignedSecret,
            &[
                "plaintext-value-0001",
                "plaintext-value-0002",
                "plaintext-value-0003",
                "plaintext-value-0004",
                "plaintext-value-0005",
            ]
        )
    );

    let key = tinfoil();
    assert_eq!(
        found(&format!("bare {key} here")),
        [(Kind::TinfoilKey, key)]
    );

    let v = json!({"TINFOIL_API_KEY": "plaintext", "max_tokens": 10});
    assert_eq!(
        places(&v),
        [(vec![0], false, Kind::CredentialField, "plaintext".into())]
    );
}

#[test]
fn assignment_values_are_found_whole_in_json() {
    // Valid JSON is read field by field; the text scanner is the fallback for JSON that does not
    // parse (a cut-off snippet), so each case is read both ways. Spans are bytes of the text as
    // written, escapes included.
    let cases: [(&str, Kind, &str, &str); 17] = [
        // Escapes inside a quoted value do not end it.
        (
            r#"{"password":"abc\\plaintext-value-1234"}"#,
            Kind::CredentialField,
            r"abc\\plaintext-value-1234",
            "plaintext",
        ),
        (
            r#"{"password":"abcdefghij\\plaintext-tail"}"#,
            Kind::CredentialField,
            r"abcdefghij\\plaintext-tail",
            "plaintext",
        ),
        (
            r#"{"password":"ab\"c plaintext-value"}"#,
            Kind::CredentialField,
            r#"ab\"c plaintext-value"#,
            "plaintext",
        ),
        // A value ending in an escaped backslash still ends at its quote, at any depth.
        (
            r#"{"password":"abcdefgh\\","n":1}"#,
            Kind::CredentialField,
            r"abcdefgh\\",
            "abcdefgh",
        ),
        (
            r#"{"a":"{\"password\":\"abcdefgh\\\\\",\"n\":1}"}"#,
            Kind::CredentialField,
            r"abcdefgh\\\\",
            "abcdefgh",
        ),
        // A more deeply escaped quote is part of the value.
        (
            r#"{"a":"{\"password\":\"abc\\\"plaintext\"}"}"#,
            Kind::CredentialField,
            r#"abc\\\"plaintext"#,
            "plaintext",
        ),
        // A bare value that starts with an escape is found with it.
        (
            r#"{"command":"password=\u0070laintext-value-1234 next"}"#,
            Kind::AssignedSecret,
            r"\u0070laintext-value-1234",
            "ynthetic-value",
        ),
        // A bare JSON number under a quoted name.
        (
            r#"{"DB_PASSWORD":12345678901,"ok":true}"#,
            Kind::CredentialField,
            "12345678901",
            "12345678901",
        ),
        // JSON inside a string, with escaped whitespace around the colon.
        (
            r#"{"arguments":"{\"DB_PASSWORD\":\n\t \"plaintext-value-1234\", \"n\": \"x\\\\plain\"}"}"#,
            Kind::CredentialField,
            "plaintext-value-1234",
            "plaintext",
        ),
        (
            r#"{"a":"{\"DB_PASSWORD\":12345678901}"}"#,
            Kind::CredentialField,
            "12345678901",
            "12345678901",
        ),
        // Escaped whitespace two levels down.
        (
            r#"{"a":"{\"b\":\"{\\\"DB_PASSWORD\\\":\\n\\t\\\"plaintext-value\\\"}\"}"}"#,
            Kind::CredentialField,
            "plaintext-value",
            "plaintext",
        ),
        // A value ending in a literal backslash.
        (
            r#"{"password":"plaintext-value\\","ok":true}"#,
            Kind::CredentialField,
            r"plaintext-value\\",
            "plaintext",
        ),
        // A quoted secret spanning lines, in a shell inside JSON.
        (
            r#"{"command":"DB_PASSWORD=\"plaintext-first\nplaintext-second\" x"}"#,
            Kind::AssignedSecret,
            r"plaintext-first\nplaintext-second",
            "plaintext",
        ),
        // A single quote inside a nested JSON string stops at that string's closing quote.
        (
            r#"{"a":"{\"cmd\":\"DB_PASSWORD='plaintext-value\",\"ok\":true}"}"#,
            Kind::AssignedSecret,
            "plaintext-value",
            "plaintext",
        ),
        // A number in an array under a secret name; one elsewhere is not a secret. (Cut short,
        // the text scanner leaves a JSON array alone.)
        (
            r#"{"password":[44170000123],"ok":2}"#,
            Kind::CredentialField,
            "44170000123",
            "",
        ),
        // Every occurrence of a duplicate key.
        (
            r#"{"password":"plaintext-sesame","password":null}"#,
            Kind::CredentialField,
            "plaintext-sesame",
            "plaintext",
        ),
        // Classified by the key as written.
        (
            r#"{"tab0c0ffe-password":"plaintext-sesame"}"#,
            Kind::CredentialField,
            "plaintext-sesame",
            "plaintext",
        ),
    ];
    for (text, kind, span, needle) in cases {
        assert_eq!(found(text), [(kind, span.to_string())], "{text}");
        assert!(
            needle.is_empty() || covered(cut(text), needle),
            "cut: {text}"
        );
    }

    // The value is decoded, so the same secret has the same fingerprint wherever it was written.
    let text = r#"{"a":"{\"password\":\"abcdefgh\\\\\",\"n\":1}"}"#;
    assert_eq!(detect(text)[0].value, r"abcdefgh\");
    let text = r#"{"command":"password=\u0070laintext-value-1234 next"}"#;
    assert_eq!(detect(text)[0].value, "plaintext-value-1234");

    let long = json!({"private_key": format!("{}plaintext-tail", "a".repeat(9000))}).to_string();
    assert_eq!(found(&long).len(), 1);
    assert!(covered(&long, "plaintext-tail") && covered(cut(&long), "plaintext-tail"));

    // Escapes right before a match.
    let key = tinfoil();
    let text = format!(r#"{{"a":"x\n{key}\nnote\n@router.get(\"/s\")"}}"#);
    assert_eq!(found(&text), [(Kind::TinfoilKey, key.clone())]);
    // A single-quoted value stops at the double quote closing the string around it, so nothing
    // before the separator is found.
    assert_eq!(
        found(r#"{"command":"export T=$(grep '^BWS_ACCESS_TOKEN=' f)"}"#),
        []
    );
}

#[test]
fn assignment_values_are_found_whole_in_text() {
    let key = tinfoil();
    let cases: Vec<(String, Vec<(Kind, String)>)> = vec![
        (
            "export _DB_PASSWORD=plaintext-value-1".into(),
            hits(Kind::AssignedSecret, &["plaintext-value-1"]),
        ),
        (
            "APP__DB_PASSWORD=plaintext-value-2 x".into(),
            hits(Kind::AssignedSecret, &["plaintext-value-2"]),
        ),
        (
            "DB_PASSWORD='abc plaintext-value-3' x".into(),
            hits(Kind::AssignedSecret, &["abc plaintext-value-3"]),
        ),
        (
            "DB_PASSWORD: |\n  plaintext-value-4\n  more-plaintext\nnext: 1".into(),
            hits(
                Kind::AssignedSecret,
                &["plaintext-value-4\n  more-plaintext"],
            ),
        ),
        (
            "--api-key=plaintext-value-5".into(),
            hits(Kind::AssignedSecret, &["plaintext-value-5"]),
        ),
        // The old rule skipped a value an earlier rule had replaced. On the original text: an
        // assignment whose value is a key is that key's finding, not a second one.
        (
            format!("token = '{key}'"),
            vec![(Kind::TinfoilKey, key.clone())],
        ),
        // A value that only starts with another finding is the assignment's whole.
        (
            format!("DB_PASSWORD='{key}plaintext-sesame' x"),
            vec![(Kind::AssignedSecret, format!("{key}plaintext-sesame"))],
        ),
        (
            "DB_PASSWORD='alice@example.com plaintext-sesame' x".into(),
            hits(
                Kind::AssignedSecret,
                &["alice@example.com plaintext-sesame"],
            ),
        ),
        (
            "DB_PASSWORD='plaintext-first\nplaintext-second' x".into(),
            hits(Kind::AssignedSecret, &["plaintext-first\nplaintext-second"]),
        ),
        (
            "DB_PASSWORD: | # note\n  plaintext-sesame\nnext: 1".into(),
            hits(Kind::AssignedSecret, &["plaintext-sesame"]),
        ),
        (
            "DB_PASSWORD: |\n  plaintext-first\n\n  plaintext-second\nnext: 1".into(),
            hits(
                Kind::AssignedSecret,
                &["plaintext-first\n\n  plaintext-second"],
            ),
        ),
        (
            "DB_PASSWORD='abc\"plaintext-sesame-tail' x".into(),
            hits(Kind::AssignedSecret, &["abc\"plaintext-sesame-tail"]),
        ),
        (
            "config:\n  password: |\n    plaintext-sesame\n  user: alice".into(),
            hits(Kind::AssignedSecret, &["plaintext-sesame"]),
        ),
        (
            "DB_PASSWORD='abc\",plaintext-sesame-tail' x".into(),
            hits(Kind::AssignedSecret, &["abc\",plaintext-sesame-tail"]),
        ),
        ("password: |\nuser: alice".into(), vec![]),
        ("  password: |\n  user: alice".into(), vec![]),
        (
            "password: |2\n    more-indented\n  plaintext-sesame\nnext: 1".into(),
            hits(Kind::AssignedSecret, &["more-indented\n  plaintext-sesame"]),
        ),
        (
            "DB_PASSWORD='abc\\\",plaintext-sesame-tail' x".into(),
            hits(Kind::AssignedSecret, &["abc\\\",plaintext-sesame-tail"]),
        ),
        (
            "- password: |\n    plaintext-sesame\n  user: alice".into(),
            hits(Kind::AssignedSecret, &["plaintext-sesame"]),
        ),
        (
            "password = 'unclosed plaintext\nnext line".into(),
            hits(Kind::AssignedSecret, &["unclosed plaintext"]),
        ),
        // Brackets and braces are part of a bare value outside JSON. A value that ends in `]`
        // is code since #120 (R8), so this one opens with a bracket and ends elsewhere.
        (
            "DB_PASSWORD=[plaintext-value}x x".into(),
            hits(Kind::AssignedSecret, &["[plaintext-value}x"]),
        ),
        (
            "DB_PASSWORD=plaintext[value]z x".into(),
            hits(Kind::AssignedSecret, &["plaintext[value]z"]),
        ),
        (
            format!("DB_PASSWORD={key}-plaintext-tail x"),
            vec![(Kind::AssignedSecret, format!("{key}-plaintext-tail"))],
        ),
        (
            "DB_PASSWORD=abc}plaintext-sesame-tail x".into(),
            hits(Kind::AssignedSecret, &["abc}plaintext-sesame-tail"]),
        ),
        // Quotes inside one shell word keep the value together; a quote that ends a quoted
        // phrase in prose stays out.
        (
            "DB_PASSWORD=abc\"plaintext-sesame-tail\" x".into(),
            hits(Kind::AssignedSecret, &["abc\"plaintext-sesame-tail\""]),
        ),
        (
            "DB_PASSWORD=\"abc\"plaintext-sesame-tail x".into(),
            hits(Kind::AssignedSecret, &["\"abc\"plaintext-sesame-tail"]),
        ),
        (
            "DB_PASSWORD='abc'\"plaintext-tail\" x".into(),
            hits(Kind::AssignedSecret, &["'abc'\"plaintext-tail\""]),
        ),
        (
            "DB_PASSWORD=abc\"def\\\" plaintext-sesame-tail\" x".into(),
            hits(
                Kind::AssignedSecret,
                &["abc\"def\\\" plaintext-sesame-tail\""],
            ),
        ),
        (
            "say \"password=abcdefgh\" now".into(),
            hits(Kind::AssignedSecret, &["abcdefgh"]),
        ),
        (
            "say \"password=abcdefgh\". Then".into(),
            hits(Kind::AssignedSecret, &["abcdefgh"]),
        ),
        // YAML doubled apostrophes; a backslash before them is a plain character.
        (
            "DB_PASSWORD: 'abc''plaintext-sesame' x".into(),
            hits(Kind::AssignedSecret, &["abc''plaintext-sesame"]),
        ),
        (
            r"password: 'plaintext-head''plaintext-tail' x".into(),
            hits(Kind::AssignedSecret, &["plaintext-head''plaintext-tail"]),
        ),
        // After an escaped opening quote, doubled apostrophes go on; `\''` closes it, and the
        // next assignment is its own.
        (
            r"password=\'plaintext-head''plaintext-tail\' x".into(),
            hits(Kind::AssignedSecret, &["plaintext-head''plaintext-tail"]),
        ),
        (
            r"password=\'plaintext-first\'' token=\'plaintext-tail\' x".into(),
            hits(Kind::AssignedSecret, &["plaintext-first", "plaintext-tail"]),
        ),
        // An assignment inside a quoted value hides neither value.
        (
            "password='abc token=plaintext-sesame' x".into(),
            hits(Kind::AssignedSecret, &["abc token=plaintext-sesame"]),
        ),
        (
            "password='token=x plaintext-sesame' x".into(),
            hits(Kind::AssignedSecret, &["token=x plaintext-sesame"]),
        ),
        (
            "password=\"token=x plaintext-sesame\" x".into(),
            hits(Kind::AssignedSecret, &["token=x plaintext-sesame"]),
        ),
        (
            "password: | # token=x\n  plaintext-sesame\nnext: 1".into(),
            hits(Kind::AssignedSecret, &["plaintext-sesame"]),
        ),
        // (The second `token=`'s value, `password:`, is id-shaped and short: not a token.)
        (
            "token=token=\\npassword: plaintext-sesame".into(),
            hits(Kind::AssignedSecret, &["plaintext-sesame"]),
        ),
        // An escaped form feed ends a bare value, like `\n`, `\r` and `\t`.
        (
            r"cut a\fpassword=plaintext-value\fuser=alice".into(),
            hits(Kind::AssignedSecret, &["plaintext-value"]),
        ),
        // A placeholder from DISTILL's own output is not a secret.
        ("token = [secret: openai_key #0123abcd] x".into(), vec![]),
        ("token='[secret: openai_key #0123abcd]' x".into(), vec![]),
    ];
    for (text, want) in cases {
        assert_eq!(found(&text), want, "{text:?}");
    }
    let v = json!({"APP__DB_PASSWORD": "plaintext", "_token": "plaintext-x"});
    let p: Vec<_> = places(&v).into_iter().map(|p| p.0).collect();
    assert_eq!(p, [[0], [1]]);
}

#[test]
fn json_text_is_read_field_by_field_at_any_depth() {
    // A command three JSON levels deep.
    let mut s = json!({"cmd": "DB_PASSWORD=plaintext-value", "ok": true}).to_string();
    for _ in 0..2 {
        s = json!({ "a": s }).to_string();
    }
    let h = detect(&s);
    assert_eq!(h.len(), 1, "{h:?}");
    assert_eq!(
        (h[0].kind, h[0].value.as_str()),
        (Kind::AssignedSecret, "plaintext-value")
    );
    assert_eq!(&s[h[0].range.clone()], "plaintext-value");

    // YAML and escaped newlines inside a JSON string are read decoded.
    let yaml =
        r#"{"content":"DB_PASSWORD: | # note\n  plaintext-first\n\n  plaintext-second\nnext: 1"}"#;
    assert_eq!(
        found(yaml),
        hits(
            Kind::AssignedSecret,
            &[r"plaintext-first\n\n  plaintext-second"]
        )
    );
    assert_eq!(
        detect(yaml)[0].value,
        "plaintext-first\n\n  plaintext-second"
    );
    let line = r#"{"cmd":"echo x\npassword=plaintext-value"}"#;
    assert_eq!(
        found(line),
        hits(Kind::AssignedSecret, &["plaintext-value"])
    );
    // A name right after an escaped newline, in text that is not valid JSON.
    assert_eq!(
        found(r#"cut off: {"cmd":"echo x\npassword=plaintext-value"#),
        hits(Kind::AssignedSecret, &["plaintext-value"])
    );

    // Odd escape counts, multibyte text included, must not panic on either path.
    for s in [
        r#"{"cmd":"password=\\","z":1}"#,
        r#"{"cmd":"password=\\","z":"🙂🙂"}"#,
        r#"{"DB_PASSWORD\\":12345678901,"ok":true}"#,
    ] {
        detect(s);
        detect(cut(s));
    }

    // Plain JSON holds nothing; pretty JSON is read like compact.
    assert_eq!(found("{ \"b\": 1,  \"a\": [1, 2] }"), []);
    let pretty = "{\n  \"z\": 1,\n  \"token\": \"plaintext-value\"\n}";
    assert_eq!(
        found(pretty),
        hits(Kind::CredentialField, &["plaintext-value"])
    );
}

#[test]
fn json_is_read_token_by_token() {
    let nested = json!({"a": r#"{"password":"plaintext-sesame","password":null}"#}).to_string();
    assert!(covered(&nested, "plaintext"));
    // Numbers: any one of eight characters or more under a credential key is found, whatever
    // its notation; others not.
    assert_eq!(
        found(r#"{"password":1000000000000000000000}"#),
        hits(Kind::CredentialField, &["1000000000000000000000"])
    );
    assert_eq!(
        found(r#"{"pin_secret": 44170000, "count": 3, "api_key": [-2.5000001]}"#),
        hits(Kind::CredentialField, &["44170000", "-2.5000001"])
    );
    assert_eq!(
        places(&json!({"pin_secret": 44170000, "count": 3})),
        [(vec![1], false, Kind::CredentialField, "44170000".into())]
    );
    assert_eq!(
        found(
            r#"{ "password": "plaintext-sesame", "id": 18446744073709551617, "f": 1.0000000000000001 }"#
        ),
        hits(Kind::CredentialField, &["plaintext-sesame"])
    );
    // A top-level JSON string is decoded too.
    assert_eq!(
        found(r#""password='plaintext-sesame""#),
        hits(Kind::AssignedSecret, &["plaintext-sesame"])
    );
    assert_eq!(
        found(r#""DB_PASSWORD: |\n  plaintext-sesame""#),
        hits(Kind::AssignedSecret, &["plaintext-sesame"])
    );
    // Nesting deeper than serde_json's recursion limit; the key is decoded before it is read.
    let deep = format!(
        "{}{}{}",
        "[".repeat(1000),
        r#"{"p\u0061ssword":"plaintext-sesame"}"#,
        "]".repeat(1000)
    );
    assert_eq!(
        found(&deep),
        hits(Kind::CredentialField, &["plaintext-sesame"])
    );
    // Not JSON: left to the text scanner.
    for s in [r#"{"a":1,}"#, "[01]", r#"{"a":"\x"}"#, "nul"] {
        assert_eq!(found(s), [], "{s}");
    }
    // A lone surrogate elsewhere does not send the document to the text scanner.
    assert_eq!(
        found(r#"{"\u0070assword":"plaintext-sesame","x":"\ud800","t":"\/work"}"#),
        hits(Kind::CredentialField, &["plaintext-sesame"])
    );
    assert_eq!(
        found(r#"{"token":1.5e+210,"x":"\ud800"}"#),
        hits(Kind::CredentialField, &["1.5e+210"])
    );
    // Arrays under a credential key hold secrets too; objects are read as usual, so a tool
    // schema holds none.
    assert_eq!(
        found(r#"{"password":["plaintext-sesame",[12345678901]],"n":[1]}"#),
        hits(Kind::CredentialField, &["plaintext-sesame", "12345678901"])
    );
    assert_eq!(
        found(r#"{"password":{"type":"string","description":"Account password"}}"#),
        []
    );
    assert!(covered(
        r#"{"content":"DB_PASSWORD: 'abc''plaintext-sesame'"}"#,
        "plaintext"
    ));
    assert_eq!(
        found(r#"{"cmd":"DB_PASSWORD=abc},plaintext-sesame-tail"}"#),
        hits(Kind::AssignedSecret, &["abc},plaintext-sesame-tail"])
    );

    // A JSON value is read by the key as written, and long numbers in any form are found.
    let v = json!({"tab0c0ffe-password": "plaintext-sesame", "token": 1.5e210, "n": 12,
        "secret": ["plaintext-a"], "api_key": {"type": "string"}});
    assert_eq!(
        places(&v),
        [
            (
                vec![2, 0],
                false,
                Kind::CredentialField,
                "plaintext-a".into()
            ),
            (
                vec![3],
                false,
                Kind::CredentialField,
                "plaintext-sesame".into()
            ),
            (vec![4], false, Kind::CredentialField, "1.5e+210".into()),
        ]
    );
}

#[test]
fn json_values_are_found_by_position_in_strings_and_keys() {
    let key = tinfoil();
    let v = json!({"cmd": format!("run {key} now"), "a/b": [{"x~y": "password=plaintext-value"}],
        key.clone(): "ok"});
    let found = places(&v);
    assert_eq!(
        found,
        [
            (
                vec![0, 0, 0],
                false,
                Kind::AssignedSecret,
                "plaintext-value".into()
            ),
            (vec![1], false, Kind::TinfoilKey, key.clone()),
            (vec![2], true, Kind::TinfoilKey, key.clone()),
        ]
    );
    // The range counts bytes of the decoded string, or key.
    let hits = detect_value(&v);
    let cmd = hits.iter().find(|h| h.path == [1]).unwrap();
    assert_eq!(cmd.hit.range, 4..4 + key.len());
    let k = hits.iter().find(|h| h.key).unwrap();
    assert_eq!(k.hit.range, 0..key.len());
    // A place is positions only: what is under a secret key is placed without naming the key.
    let under = json!({ key.clone(): {"password": "plaintext-value"} });
    assert_eq!(
        places(&under),
        [
            (vec![0], true, Kind::TinfoilKey, key.clone()),
            (
                vec![0, 0],
                false,
                Kind::CredentialField,
                "plaintext-value".into()
            ),
        ]
    );
}

#[test]
fn text_that_looks_like_another_assignment_never_hides_a_secret() {
    for input in [
        "token=x,password='plaintext-sesame'",
        "token=x,password=\"plaintext-sesame\"",
        r"password=\'a\\\''' token='plaintext-sesame'",
        "password=abc\"x token=plaintext-sesame\" y",
        "password=token=token=plaintext",
        r#"DB_PASSWORD=abc"plaintext-sesame\n" x"#,
        "password=x\"a\\\"plaintext-sesame",
        "password=a\"token=x\"\",plaintext-sesame\"",
        "password='x token: |\n  a'\n  token=\nplaintext-sesame",
        "DB_PASSWORD=abc\"def\\\" plaintext-sesame-tail\" x",
        "password==plaintext-token=x",
        r"password=\nplaintext-token=x",
        "password: |\n  token='x\nplaintext-sesame'",
        "password='x token: |\n  a'\n  token='x\nplaintext-sesame'",
        // A name in a YAML block's header comment is still read.
        "x token=\n  |# token=plaintext-sesame p\n  body-line\nnext",
        // A value that starts like a name is still the value.
        "password=plaintext-token=x",
        "password=plaintext_api_key=y z",
        "password=\\'plaintext-head\nplaintext-tail\\'' x",
    ] {
        assert!(covered(input, "plaintext"), "{input}");
        let json = json!({ "cmd": input }).to_string();
        assert!(covered(&json, "plaintext"), "{json}");
    }
    for input in [
        r#"{"cmd":"password=plaintext-token=x"}"#,
        r#"{"cmd":"password='token=x plaintext-sesame'"}"#,
        r#"{"cmd":"token=x,password='plaintext-sesame'"}"#,
    ] {
        assert!(covered(input, "plaintext"), "{input}");
    }
    // In escaped text (`\"`, `\n`), a quoted piece of a value ends at the escaped line break: it
    // does not swallow the code after it.
    let text = r#"let api_key = abcdefgh"read key\"ok\n    let other = keep-this-text;"#;
    assert!(!detect(text).is_empty());
    assert!(!covered(text, "keep-this-text"), "{:?}", found(text));
    // A key right after any JSON whitespace-like escape, in text that is not JSON.
    let pat = ["github", "_pat_", &"Ab1".repeat(15)].concat();
    for esc in [r"\n", r"\t", r"\r", r"\b", r"\f"] {
        let text = format!("cut {{\"x\":\"a{esc}{pat} b");
        assert_eq!(found(&text), [(Kind::GithubToken, pat.clone())], "{esc}");
    }
    // Credential names after those escapes too, and around the separator.
    for text in [
        r#"cut {"x":"a\bpassword=plaintext-value b"#,
        r#"cut {"x":"a\fpassword=plaintext-value b"#,
        r"cut a\fpassword=\f plaintext-value",
    ] {
        assert!(covered(text, "plaintext"), "{text}");
    }
    assert!(!covered(
        r"cut a\fpassword=plaintext-value\fuser=alice",
        "alice"
    ));
    // A long header comment.
    let long = format!(
        "password: | #{}\n  plaintext-sesame\nnext: 1",
        "x".repeat(300)
    );
    assert!(covered(&long, "plaintext"));
}

#[test]
fn adversarial_text_is_found_whole_past_the_budget() {
    // Thousands of chained or nested candidates: past the scan budget the rest of the text is
    // one finding, so time stays linear and nothing is missed.
    let chain = format!("{}plaintext-sesame", "token=x,token\"=x,".repeat(20_000));
    let mut nested: String = (0..800).map(|i| " ".repeat(i) + "token: |\n").collect();
    nested += &(" ".repeat(800) + "plaintext-sesame\n");
    for text in [chain, nested] {
        assert!(covered(&text, "plaintext"));
    }
}

#[test]
fn leaves_ordinary_text_alone() {
    let text = "The password field is empty; set token in the settings page.";
    assert_eq!(found(text), []);
}

#[test]
fn a_hit_never_prints_its_value() {
    let h = &detect("password=plaintext-value")[0];
    assert!(!format!("{h:?}").contains("plaintext"), "{h:?}");
}

// Personal details (#77). The previous build's cases, with made-up addresses and tailnets.

/// What a detector told about an owner finds.
fn found_for(owner: &Owner, text: &str) -> Vec<(Kind, String)> {
    Detector::new(owner)
        .detect(text)
        .iter()
        .map(|h| (h.kind, text[h.range.clone()].to_string()))
        .collect()
}

#[test]
fn catches_personal_and_network_identifiers() {
    let text = "mail alice@proton.me, ssh box.tail1234.ts.net or 100.101.2.3, OTHER.tail1.TS.NET, noreply+bob@proton.me; \
                clone git@github.com:o/r.git, from noreply@anthropic.com, NO-REPLY@example.com, not 10.0.0.1";
    assert_eq!(
        found(text),
        [
            (Kind::Email, "alice@proton.me".into()),
            (Kind::TailnetHost, "box.tail1234.ts.net".into()),
            (Kind::TailnetAddress, "100.101.2.3".into()),
            (Kind::TailnetHost, "OTHER.tail1.TS.NET".into()),
            (Kind::Email, "noreply+bob@proton.me".into()),
        ]
    );
}

#[test]
fn catches_slugged_addresses_and_cut_off_tailnet_names() {
    let text = "contacts: jane-roe-gmail-com, user123-protonmail-com, J-Doe-OUTLOOK-com; \
                ssh -L 1:2 me@box-a1b2.tail0c0f\nshot-gateway-tail0c0ffe-ts-net.png; \
                on tailnet `tailbe9c07`, tailed and tailing stay; \
                keep 2026-01-01-help-me, alice-drink-me, sys-subsystem-net, detail-view, \
                git clone git@github.com:my-github-org/my-repo.git; gh api orgs/my-github-org/repos";
    assert_eq!(
        found(text),
        [
            (Kind::EmailSlug, "jane-roe-gmail-com".into()),
            (Kind::EmailSlug, "user123-protonmail-com".into()),
            (Kind::EmailSlug, "J-Doe-OUTLOOK-com".into()),
            (Kind::TailnetName, "box-a1b2.tail0c0f".into()),
            (Kind::TailnetName, "shot-gateway-tail0c0ffe-ts-net".into()),
            (Kind::TailnetName, "tailbe9c07".into()),
        ]
    );

    // Any domain, when an address follows: a contact list. The previous build found the address
    // already rewritten; on the original text the address is a finding of its own.
    assert_eq!(
        found("unknown: jdoe-example-org ['jdoe@example.org'] []\npm-sync-org stays"),
        [
            (Kind::EmailSlug, "jdoe-example-org".into()),
            (Kind::Email, "jdoe@example.org".into()),
        ]
    );
    // A service's address after a slug is no address of a person's.
    assert_eq!(found("my-github-org via git@github.com:x/y.git"), []);
    // Too far away, or on the next line.
    assert_eq!(
        found(&format!(
            "jdoe-example-org{}jdoe@example.org",
            " ".repeat(41)
        )),
        [(Kind::Email, "jdoe@example.org".into())]
    );
    assert_eq!(
        found("jdoe-example-org\njdoe@example.org"),
        [(Kind::Email, "jdoe@example.org".into())]
    );
}

#[test]
fn other_hostnames_addresses_and_phone_numbers_are_not_personal_details() {
    for text in [
        "ping 10.0.0.1, 192.168.1.20, 8.8.8.8, 100.63.255.255 and 100.128.0.1",
        "version 1.100.2 and 100.64.300.1",
        "open https://example.com/docs and api.github.com, box.local, localhost:3000",
        "call +1 (555) 010-0199 or 555-0100",
        "my-github-org, pm-sync-org, release-2026-01-01",
        "\\n@router.get(\"/s\")",
    ] {
        assert_eq!(found(text), [], "{text}");
    }
}

#[test]
fn tailnet_addresses_in_either_range_are_found() {
    assert_eq!(
        found(
            "100.64.0.1 100.127.255.254 fd7a:115c:a1e0:ab12:4843:cd96:6258:b240 FD7A:115C:A1E0::1"
        ),
        hits(
            Kind::TailnetAddress,
            &[
                "100.64.0.1",
                "100.127.255.254",
                "fd7a:115c:a1e0:ab12:4843:cd96:6258:b240",
                "FD7A:115C:A1E0::1"
            ]
        )
    );
}

#[test]
fn identifiers_are_found_in_json_keys_and_escaped_text() {
    let v =
        json!({"alice@proton.me": "active", "box.tail1234.ts.net": "100.101.2.3", "plain": "x"});
    assert_eq!(
        places(&v),
        [
            (vec![0], true, Kind::Email, "alice@proton.me".into()),
            (vec![1], false, Kind::TailnetAddress, "100.101.2.3".into()),
            (
                vec![1],
                true,
                Kind::TailnetHost,
                "box.tail1234.ts.net".into()
            ),
        ]
    );
    // JSON cut short is read as text: an escape before an address is not part of it.
    let text = r#"{"a":"x\nalice@example.com\tbob@example.org"#;
    assert_eq!(
        found(text),
        hits(Kind::Email, &["alice@example.com", "bob@example.org"])
    );
}

#[test]
fn a_secret_always_wins_over_a_personal_detail() {
    let key = tinfoil();
    // Same place: the secret.
    assert_eq!(
        found("password=alice@example.com"),
        hits(Kind::AssignedSecret, &["alice@example.com"])
    );
    // A personal detail around or across a secret is dropped, so the secret is masked whole.
    let ant = ["sk-", "ant-", "api03-", &"Zz9".repeat(9)].concat();
    assert_eq!(
        found(&format!("{ant}@example.com")),
        [(Kind::AnthropicKey, ant)]
    );
    assert_eq!(
        found_for(
            &Owner {
                username: None,
                terms: vec![format!("acme {key}")],
            },
            &format!("acme {key} here")
        ),
        [(Kind::TinfoilKey, key)]
    );
}

#[test]
fn the_owners_username_is_found_inside_paths() {
    let owner = Owner {
        username: Some("jdoe".into()),
        terms: Vec::new(),
    };
    let text =
        r#"cd /Users/jdoe/proj; ls /home/JDoe; C:\Users\jdoe\src and "C:\\Users\\jdoe\\x"; ~/x"#;
    assert_eq!(
        found_for(&owner, text),
        hits(Kind::Username, &["jdoe", "JDoe", "jdoe", "jdoe"])
    );
    // Only as the folder itself, and only after a home folder.
    assert_eq!(
        found_for(
            &owner,
            "/Users/jdoe2/x /Users/xjdoe /srv/jdoe/x; jdoe wrote it; /Users/jdoe.old"
        ),
        []
    );
    // A detector told nothing about the owner finds no username.
    assert_eq!(found("/Users/jdoe/proj"), []);
}

#[test]
fn personal_terms_match_whole_words_ignoring_case() {
    let owner = Owner {
        username: None,
        terms: vec![
            "Acme".into(),
            "  ".into(),
            "Acme Labs".into(),
            "Project Falcon".into(),
            "@zed".into(),
            "ACME".into(),
        ],
    };
    let text = "acme, ACME Labs; project  falcon at Acmes or acmecorp, ping @zed and x@zedd";
    assert_eq!(
        found_for(&owner, text),
        hits(
            Kind::PersonalTerm,
            &["acme", "ACME Labs", "project  falcon", "@zed"]
        )
    );
    // In JSON cut short, after an escape.
    assert_eq!(
        found_for(&owner, r#"{"a":"x\nAcme"#),
        hits(Kind::PersonalTerm, &["Acme"])
    );
}

#[test]
fn personal_details_are_not_secrets() {
    for kind in [
        Kind::Email,
        Kind::EmailSlug,
        Kind::TailnetHost,
        Kind::TailnetName,
        Kind::TailnetAddress,
        Kind::Username,
        Kind::PersonalTerm,
    ] {
        assert_eq!(kind.class(), Class::PersonalDetail, "{kind:?}");
    }
    assert_eq!(Kind::Jwt.class(), Class::Secret);
}

#[test]
fn every_kind_is_listed_once_and_its_name_reads_back() {
    let mut names: Vec<&str> = Kind::ALL.iter().map(|k| k.name()).collect();
    for k in Kind::ALL {
        let back: Kind = serde_json::from_value(serde_json::json!(k.name())).unwrap();
        assert_eq!(back, k);
        // A match with no wildcard: a new kind fails to compile here until it is listed.
        match k {
            Kind::PrivateKey
            | Kind::AnthropicKey
            | Kind::OpenaiKey
            | Kind::GithubToken
            | Kind::AwsAccessKey
            | Kind::SlackToken
            | Kind::TinfoilKey
            | Kind::GoogleApiKey
            | Kind::StripeKey
            | Kind::Jwt
            | Kind::NostrSecret
            | Kind::Bearer
            | Kind::AssignedSecret
            | Kind::CredentialField
            | Kind::Email
            | Kind::EmailSlug
            | Kind::TailnetHost
            | Kind::TailnetName
            | Kind::TailnetAddress
            | Kind::Username
            | Kind::PersonalTerm
            | Kind::PersonName
            | Kind::PostalAddress
            | Kind::PhoneNumber
            | Kind::Organization => {}
        }
    }
    names.sort();
    names.dedup();
    assert_eq!(names.len(), Kind::ALL.len());
}

#[test]
fn ids_counters_placeholders_and_fragments_are_not_secrets() {
    // Built from pieces, so no whole value sits in the source.
    let id = format!("e{}:{}", 12, "abc45");
    let id_token = format!("{}{}", "a1b2c3", "d4e5");
    let long_token = format!("{}{}", "a1b2c3d4e5", "f6g7h8i9");
    let mixed_token = format!("{}{}", "Ab3dE6", "gH9k");
    let stand_in = format!("{}{}", "x".repeat(8), "-key");
    let none: [String; 16] = [
        // An identifier name, under either rule.
        format!(r#"{{"element_token":"{id}","n":1}}"#),
        format!("element_token={id} next"),
        format!(r#"{{"a":"{{\"element_token\":\"{id}\"}}"}}"#),
        format!(r#"{{"eos_token":"<|end{}|>","bos_token":"<s>"}}"#, "oftext"),
        // Long enough to pass the length floor, so only the name skip refuses them.
        format!(r#"{{"bos_token":"<|begin_of_{}|>"}}"#, "text"),
        format!("eos_token=<|end{}|> x", "oftext"),
        format!("bos_token: <|begin_of_{}|> x", "text"),
        // Counters and short enum values under credential names.
        r#"{"pass": 3, "tests_pass": 1200, "user_authorization": "granted"}"#.into(),
        // A short id under a token name.
        format!("token={id_token} x"),
        format!("token: {id} x"),
        format!(r#"{{"token":"{id}"}}"#),
        // Placeholders.
        format!("API_KEY={}-api-key-here x", "your"),
        format!("DB_PASSWORD={}{} x", "change", "me123"),
        format!("token={stand_in} x"),
        // A JSON fragment after a bare separator.
        format!(r#"token: {{"a": "plaintext-{}"}}"#, "value"),
        format!(r#"cmd \"token\":[\"plaintext-{}\"]"#, "value"),
    ];
    for text in none {
        assert_eq!(found(&text), [], "{text}");
    }
    assert!(places(&json!({"element_token": id, "pass": 3, "eos_token": "</s>"})).is_empty());

    // A number is gated on one form in both paths, whatever its notation: as JSON text and as
    // a parsed value, the same number under the same key is found by neither or both.
    for (text, is_found) in [
        (r#"{"password":5.00000000}"#, false),
        (r#"{"password":44170000.0}"#, true),
        (r#"{"password":1000000000000000000000}"#, true),
        (r#"{"token":123456789}"#, false),
    ] {
        let v: Value = serde_json::from_str(text).unwrap();
        assert_eq!(!found(text).is_empty(), is_found, "{text}");
        assert_eq!(!places(&v).is_empty(), is_found, "{text} as a value");
    }

    // A number too large for serde is still found, as written.
    let huge = format!("9{}", "1".repeat(319));
    assert!(serde_json::from_str::<serde_json::Number>(&huge).is_err());
    assert_eq!(
        found(&format!(r#"{{"api_secret":{huge}}}"#)),
        hits(Kind::CredentialField, &[&huge])
    );
    assert_eq!(
        found(r#"{"api_secret":1e400}"#),
        [],
        "five characters as written"
    );

    // Real-shaped values under the same names are still found.
    assert_eq!(
        found(&format!("token={long_token} x")),
        hits(Kind::AssignedSecret, &[&long_token])
    );
    assert_eq!(
        found(&format!("token={mixed_token} x")),
        hits(Kind::AssignedSecret, &[&mixed_token])
    );
    assert_eq!(
        found(&format!(
            r#"{{"element_token":"{id}","api_key":"plaintext-{}"}}"#,
            "key-1"
        )),
        hits(Kind::CredentialField, &["plaintext-key-1"])
    );
    assert_eq!(
        places(&json!({"element_token": id, "password": format!("plaintext-{}", "pw")})),
        [(vec![1], false, Kind::CredentialField, "plaintext-pw".into())]
    );
}

// Issue #120: value shapes under credential names that are code, references, DISTILL's own text
// or stand-ins. Every value that looks like a secret is built from pieces at run time.

/// Whether `value` under `name` is a finding of the assignment rule in text, of the JSON
/// credential field read as JSON text, and of the same field in a parsed value. The shared rules
/// make these agree, so a disagreement fails here.
fn found_under(name: &str, value: &str) -> bool {
    let text = found(&format!("{name}={value} x"))
        .iter()
        .any(|(k, v)| *k == Kind::AssignedSecret && v == value);
    let obj = json!({ name: value });
    let json_text = found(&obj.to_string())
        .iter()
        .any(|(k, v)| *k == Kind::CredentialField && v == value);
    let parsed = places(&obj)
        .iter()
        .any(|(_, _, k, v)| *k == Kind::CredentialField && v == value);
    assert_eq!(
        text, json_text,
        "{name}={value}: text and JSON text disagree"
    );
    assert_eq!(
        json_text, parsed,
        "{name}={value}: JSON text and value disagree"
    );
    text
}

fn all_refused(values: &[String]) {
    for v in values {
        for name in ["api_key", "DB_PASSWORD", "token"] {
            assert!(!found_under(name, v), "{name}={v} should not be found");
        }
    }
}

fn all_found(values: &[String]) {
    for v in values {
        for name in ["api_key", "DB_PASSWORD", "token"] {
            assert!(found_under(name, v), "{name}={v} should be found");
        }
    }
}

fn s(parts: &[&str]) -> String {
    parts.concat()
}

#[test]
fn r1_to_r3_references_to_a_secret_are_not_secrets() {
    all_refused(&[
        s(&["$", "DB_PASS_VALUE"]),
        s(&["$", "db_pass_value"]),
        s(&["${", "API_TOKEN_X}"]),
        s(&["${", "API_TOKEN:-fallback}"]),
        s(&["${", "API_TOKEN-fallback}"]),
        // R2.
        s(&["$(", "vault-read-key)x"]),
        s(&["$(", "cat-the-file"]),
        // R3.
        s(&["process", ".env.", "API_TOKEN_X"]),
        s(&["os.", "environ", "[X_API_TOKEN"]),
        s(&["os.", "getenv(", "TOKEN_ENV)x"]),
        s(&["getenv(", "MYKEY)||dflt1"]),
        s(&["std::", "env::", "var(X)ab"]),
        s(&["dotenv", "_values_get_x"]),
    ]);
    // Quoted in the text, the quotes come off first.
    assert_eq!(found(&s(&["api_key=\"$", "DB_PASS_VALUE\" x"])), []);
    // Real-shaped neighbours: a password that starts with `$` or holds `$(`, and a mixed-case
    // name is not an environment variable's.
    all_found(&[
        s(&["$", "Xk9fQ2mL7pZaB3"]),
        s(&["Xk9", "$(", "fQ2mL7pZ"]),
        s(&["${", "A_B}Xk9fQ2mL7pZ"]),
        s(&["getenv", "Xk9fQ2mL7p"]),
        s(&["Xk9fQ2", "process.env.", "mL7p"]),
    ]);
    // A vendor key inside a refused value is still found, whichever way it is written.
    let ant = ["sk-", "ant-", "api03-", &"Zz9".repeat(9)].concat();
    let text = format!("api_key=getenv(X)||{ant} x");
    assert_eq!(found(&text), [(Kind::AnthropicKey, ant.clone())]);
    let obj = json!({ "api_key": format!("$(echo {ant})") });
    assert_eq!(
        places(&obj).iter().map(|p| p.2).collect::<Vec<_>>(),
        [Kind::AnthropicKey]
    );
}

#[test]
fn r4_distills_own_text_is_not_a_secret_on_either_path() {
    all_refused(&[
        s(&["plain-", "synthetic", "-key9"]),
        s(&["SYNTHETIC", "_value_Xk9"]),
        s(&["[secret:", "anthropic_key#a1b2c3d4]"]),
        "assigned_secret".to_string(),
        "credential_field".to_string(),
        s(&["[synthetic", "-value]"]),
    ]);
    // `synthetic` inside a word is a password's, not DISTILL's.
    all_found(&[s(&["mySynth", "eticHorse42!"]), s(&["Xk9synth", "etic7pZ"])]);
    // The placeholder as the whole value under a credential key, a space inside: the JSON path
    // had no placeholder exclusion before.
    let ph = placeholder(Kind::AnthropicKey, "a1b2c3d4");
    assert_eq!(found(&json!({"password": ph}).to_string()), []);
    assert!(places(&json!({"password": ph})).is_empty());
    assert_eq!(found(&format!("password={ph} x")), []);
    // A kind's name inside a longer value is not DISTILL's text.
    all_found(&[
        s(&["Credential_field_", "Xk9fQ2mL"]),
        s(&["Xk9assigned_secret", "Q2mL7p"]),
    ]);
}

#[test]
fn r5_a_masking_run_is_not_a_secret() {
    all_refused(&[
        "•".repeat(10),
        "*".repeat(12),
        "#".repeat(10),
        "x".repeat(10),
        "X".repeat(10),
    ]);
    all_found(&[
        s(&["#####", "Xk9fQ2m"]),
        s(&["•••", "Xk9fQ2mL7p"]),
        s(&["XXX", "k9fQ2mL7p"]),
    ]);
}

#[test]
fn r6_the_next_key_is_not_a_secret_but_base64_padding_is_kept() {
    all_refused(&[
        s(&["NEXT_API_", "KEY="]),
        s(&["OTHER_SETTING", "_X:"]),
        s(&["ABCDEFGH", "="]),
        s(&["DB_HOST", ":"]),
    ]);
    // A trailing `=` alone is padding, also uppercase-and-digit padding.
    all_found(&[
        s(&["AB12CD34", "EF="]),
        s(&["dGhpcyBpcyBhIHNlY3JldA", "=="]),
        s(&["Xk9fQ2mL7pZaB3", "="]),
        s(&["lowercase_name", "="]),
    ]);
}

#[test]
fn r7_regex_text_is_not_a_secret() {
    all_refused(&[
        s(&["a.*b|c", ".*dd"]),
        s(&["[^a-z0-9", "]+xyz"]),
        s(&["[a-z0-9_", "]+foo"]),
        s(&["[\\w", "]+@x"]),
    ]);
    all_found(&[
        s(&["ab.*", "cdefgh"]),
        s(&["a|b|c", "Xk9fQ2mL"]),
        s(&["[Xk9fQ2", "mL7pZ"]),
        s(&["[7", "Xk9fQ2mL"]),
    ]);
}

#[test]
fn r8_code_is_tested_by_its_ending_not_its_middle() {
    all_refused(&[
        "mykey123;".into(),
        "mykey123,".into(),
        "mykey123)".into(),
        "mykey123(".into(),
        "mykey123]".into(),
        "mykey123:".into(),
        "&mykey123".into(),
        s(&["self.", "api_key"]),
        s(&["config", ".db.", "password"]),
        s(&["Foo::", "bar_baz1"]),
        s(&["a=>", "bcdefgh"]),
    ]);
    // Real passwords: punctuation in the middle, dots between parts with digits.
    all_found(&[
        s(&["Xk9(", "fQ2)mL7pZ"]),
        s(&["Xk9[", "fQ2]mL7pZ"]),
        s(&["Xk9;", "fQ2,mL7pZ"]),
        s(&["Xk9fQ2mL7p", ".aB3cD4eF5g"]),
        s(&["Ab3dE6gH9k", ".Lm4nO7pQ2r", ".St5uV8wX1y"]),
        s(&["Xk9&", "fQ2mL7pZ"]),
        // A human password ends with `!` or `?` as often as not.
        s(&["Passw0", "rd2024!"]),
        s(&["Wh0Kn0w", "s4ure?"]),
        // Prose writes a password as a code span, then closes its own punctuation.
        s(&["`blue", "berry9`)"]),
        s(&["`blue", "berry9`,"]),
        s(&["`blue", "berry9`:"]),
    ]);
    // Code inside a code span is still code, and a span too short to be a secret is refused.
    all_refused(&[
        s(&["`self.", "api_key`)"]),
        s(&["`mykey", "123;`"]),
        s(&["`ab`", ")cdefgh"]),
    ]);
}

#[test]
fn a_password_written_as_a_code_span_in_prose_is_found() {
    let word = s(&["blue", "berry9"]);
    let text = format!("log in at the site (password: `{word}`) and then go on");
    let hits = found(&text);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].0, Kind::AssignedSecret);
    assert!(hits[0].1.contains(&word));
}

#[test]
fn r10_and_r11_placeholders_and_templates_are_not_secrets() {
    all_refused(&[
        s(&["<value_", "goes_here>"]),
        s(&["<<<", "value_goes_here>>>"]),
        s(&["sk-", "..."]),
        s(&["ghp_", "...xyz1"]),
        s(&["AKIA", "...."]),
        s(&["sk-ant-", "...abcd"]),
        // R11.
        s(&["{{", "secrets.NAME}}"]),
        s(&["${{", "secrets.NAME}}"]),
        s(&["{", "TOKEN_VALUE}"]),
    ]);
    all_found(&[
        s(&["<", "Xk9fQ2mL7pZ"]),
        s(&["Xk9fQ2mL", "...7pZaB3"]),
        s(&["{", "Xk9fQ2mL}7pZ"]),
        s(&["Xk9fQ2mL7pZ", "{x}"]),
        s(&["{{", "Xk9f}Q2mL7pZ"]),
    ]);
}

#[test]
fn r12_a_word_stand_in_is_narrow() {
    all_refused(&[
        s(&["prod", "-password"]),
        s(&["db_", "secret_token"]),
        s(&["my-api", "-token"]),
        "password".into(),
        "credentials".into(),
    ]);
    // No broad rule on short lowercase words: weak but real passwords stay found.
    all_found(&[
        s(&["correct-horse-", "battery-staple"]),
        s(&["prod", "-Password"]),
        s(&["prod", "-password9"]),
        s(&["Letmein", "letmein"]),
        s(&["Dragon", "monkey"]),
        s(&["sunshine", "-forever"]),
    ]);
}

#[test]
fn r13_test_markers_are_refused_but_a_vendor_key_is_still_found() {
    all_refused(&[
        s(&["my-te", "st-key-1234"]),
        s(&["fixt", "ure_key_value"]),
        s(&["fa", "ke-api-key-xyz"]),
        s(&["smo", "ke_run_ab12"]),
        s(&["key-", "1111119abc"]),
        s(&["Xk9f", "000000", "Q2mL"]),
    ]);
    all_found(&[
        s(&["latest-key-", "Xk9fQ2"]),
        s(&["contestant", "-Xk9fQ2"]),
        s(&["Xk9fQ2", "mtestL7pZ"]),
        s(&["Xk9f", "11111", "Q2mL7p"]),
        s(&["Xk9fQ2", "mL7pZ"]),
    ]);
    // A test-mode vendor key is a key; so is a vendor key under a variable named test.
    let stripe = ["sk", "_test_", &"Ab1".repeat(8)].concat();
    let ant = ["sk-", "ant-", "api03-", &"Zz9".repeat(9)].concat();
    for (name, key, kind) in [
        ("api_key", &stripe, Kind::StripeKey),
        ("TEST_API_KEY", &ant, Kind::AnthropicKey),
        ("fixture_token", &ant, Kind::AnthropicKey),
    ] {
        let text = format!("{name}={key} x");
        assert!(covered(&text, key), "{text}");
        let obj = json!({ name: key }).to_string();
        assert!(covered(&obj, key), "{obj}");
        // The test-mode key is refused as a credential, so its own pattern finds it.
        if kind == Kind::StripeKey {
            assert_eq!(found(&text), [(kind, key.clone())]);
            assert_eq!(found(&obj), [(kind, key.clone())]);
        }
    }
}

#[test]
fn r14_a_path_needs_a_path_shape_not_just_a_slash() {
    all_refused(&[
        s(&["~/", ".config/key"]),
        s(&["/Users/", "dev/.ssh/id_rsa"]),
        s(&["/home/", "dev/key"]),
        s(&["./", "secrets/key"]),
        s(&["../", "key"]),
        s(&["config/keys/", "id_rsa.pub"]),
        s(&["/etc/ssl/private/", "key.pem"]),
    ]);
    // Base64 holds slashes, and a 64-hex session secret holds none.
    all_found(&[
        s(&["Xk9f/Q2mL7pZ+aB3cD4eF5gH6iJ7kL8mN9oP0qR", "=="]),
        s(&["abc/def/", "ghi123xyz"]),
        s(&["Xk9fQ2/mL7pZaB3/cD4eF"]),
        "9f2c6a1be07d4538".repeat(4),
    ]);
}

#[test]
fn r15_a_number_is_not_a_secret_in_text_or_a_string_but_json_numbers_stay() {
    all_refused(&[
        "1234567890".into(),
        "3.14159265".into(),
        "20260101000".into(),
    ]);
    all_found(&[
        s(&["1234567", "Ab"]),
        s(&["1234.5678", ".9"]),
        s(&["12345:", "Xk9fQ2mL"]),
    ]);
    // A JSON number under a credential key is a deliberate typed value: found, in text, cut
    // text and a parsed value alike.
    for text in [r#"{"api_secret":12345678}"#, r#"{"api_secret":12345678.5}"#] {
        let v: Value = serde_json::from_str(text).unwrap();
        assert!(!found(text).is_empty(), "{text}");
        assert!(!found(cut(text)).is_empty(), "cut {text}");
        assert!(!places(&v).is_empty(), "{text} as a value");
    }
    // A string of digits is refused on every path, also cut short, where the quoted key alone
    // must not make it a JSON number.
    let text = r#"{"password":"12345678"}"#;
    let v: Value = serde_json::from_str(text).unwrap();
    assert_eq!(found(text), []);
    assert_eq!(found(cut(text)), [], "cut {text}");
    assert!(places(&v).is_empty());
}

#[test]
fn r16_a_generated_fixture_key_is_not_a_secret() {
    all_refused(&[
        s(&["abc-", "AB12-CD34-EF56"]),
        s(&["key-", "ABCD-EFGH"]),
        s(&["Tfk-", "A1B2C3-D4E5F6"]),
    ]);
    all_found(&[
        s(&["abc-", "Ab12-CD34-EF56"]),
        s(&["abc-", "AB12-CD34-EF56-ghij"]),
        s(&["abc-Xk9fQ2mL7pZ", "-AB12"]),
        s(&["abc-", "A-B-C-D-E-F-G"]),
    ]);
}

/// Whether the credential field finds the JSON, as text and as a parsed value alike.
fn field_found(obj: &Value) -> bool {
    let text = !found(&obj.to_string()).is_empty();
    assert_eq!(text, !places(obj).is_empty(), "{obj}");
    text
}

#[test]
fn c1_prose_under_a_credential_key_is_not_a_secret_but_multiline_keys_are() {
    for prose in [
        "please enter your key to continue",
        "the value is read from the user",
        "Bearer token or other string",
    ] {
        assert!(!field_found(&json!({ "authorization": prose })), "{prose}");
        assert!(!field_found(&json!({ "password": prose })), "{prose}");
    }
    // Two words, or three with a chunk of 64 characters or more (a key's lines), are kept.
    let line = "Ab1".repeat(21) + "A";
    let body = [line.as_str(); 3].join("\n");
    for v in [
        s(&["correct-horse ", "battery-staple9"]),
        body.clone(),
        format!("a b {line}"),
        s(&[
            "-----BEGIN ",
            "PRIVATE KEY-----\nQUJD\n-----END PRIVATE KEY-----",
        ]),
    ] {
        assert!(field_found(&json!({ "private_key": v })), "{v}");
    }
}

#[test]
fn c2_to_c4_pass_suffix_keys_pagination_keys_and_shell_commands() {
    let v = s(&["Xk9fQ2", "mL7pZaB3"]);
    for key in ["db_pass", "tests-pass", "user_pass", "ssh_pass"] {
        assert!(!field_found(&json!({ key: v })), "{key}");
    }
    // A bare `pass`, a leading separator, or a longer name that ends like a credential's.
    for key in [
        "pass",
        "_pass",
        "db_password",
        "pass_secret",
        "passphrase_token",
    ] {
        assert!(field_found(&json!({ key: v })), "{key}");
    }
    // C3: pagination keys are identifiers, in JSON and in text.
    for key in [
        "next_page_token",
        "nextPageToken",
        "page_token",
        "pageToken",
        "next_token",
    ] {
        assert!(!field_found(&json!({ key: v })), "{key}");
        assert_eq!(found(&format!("{key}={v} x")), [], "{key}");
    }
    assert!(field_found(&json!({ "page_token_secret": v })));
    // C4: a shell command.
    assert!(!field_found(
        &json!({ "password": s(&["!cat ", "~/.config/app/key"]) })
    ));
    assert!(field_found(
        &json!({ "password": s(&["Xk9fQ2!", "mL7pZaB3"]) })
    ));
    // A password that starts with `!` is kept.
    assert!(field_found(
        &json!({ "password": s(&["!Qaz2", "wsx9Plm"]) })
    ));
    assert!(field_found(
        &json!({ "password": s(&["!pass-show", "-key-9"]) })
    ));
}

#[test]
fn a_url_query_value_ends_at_the_next_parameter() {
    let tok = s(&["Xk9fQ2", "mL7pZaB3"]);
    let tok2 = s(&["Yy8gR3", "nM6qAb4C"]);
    assert_eq!(
        found(&format!(
            "GET https://x.test/cb?token={tok}&page=2&sig=a%2Fb HTTP"
        )),
        hits(Kind::AssignedSecret, &[&tok])
    );
    assert_eq!(
        found(&format!(
            "https://x.test/?api_key={tok}&password={tok2}&x=1"
        )),
        hits(Kind::AssignedSecret, &[&tok, &tok2])
    );
    // An `&` inside a password, not followed by `name=`, is part of it.
    let pw = s(&["Xk9f&", "Q2mL7pZ"]);
    assert_eq!(
        found(&format!("DB_PASSWORD={pw} x")),
        hits(Kind::AssignedSecret, &[&pw])
    );
}

#[test]
fn detail_placeholders_format_distinctly_and_are_not_redetected() {
    let secret_ph = placeholder(Kind::OpenaiKey, "01234567");
    let detail_ph = placeholder(Kind::Email, "89abcdef");
    assert_eq!(secret_ph, "[secret: openai_key #01234567]");
    assert_eq!(detail_ph, "[detail: email #89abcdef]");

    // Neither secret nor detail placeholders are re-detected as secrets or credential fields.
    let text = format!("token={detail_ph} email={detail_ph} key={secret_ph}");
    assert_eq!(found(&text), []);
    assert!(!field_found(&json!({ "password": detail_ph })));
}

#[test]
fn personal_detail_patterns_cover_tool_inputs_and_json_tool_results() {
    let owner = Owner {
        username: Some("alice".into()),
        terms: vec!["Acme Labs".into()],
    };
    let det = Detector::new(&owner);

    // ToolCall input (JSON value): git author email, home path username, tailnet host/IP, personal term.
    let input = json!({
        "command": "git commit --author='Alice <alice@example.com>' && ssh box.tail1234.ts.net 100.100.2.3",
        "path": "/Users/alice/Acme Labs/repo/src/main.rs"
    });
    let value_kinds: Vec<(Kind, String)> = det
        .detect_value(&input)
        .into_iter()
        .map(|v| (v.hit.kind, v.hit.value))
        .collect();
    assert_eq!(
        value_kinds,
        [
            (Kind::Email, "alice@example.com".into()),
            (Kind::TailnetHost, "box.tail1234.ts.net".into()),
            (Kind::TailnetAddress, "100.100.2.3".into()),
            (Kind::Username, "alice".into()),
            (Kind::PersonalTerm, "Acme Labs".into()),
        ]
    );

    // ToolResult text (JSON-encoded tool output): decoded and mapped back to byte ranges.
    let result_json = json!({
        "author": "Author: Alice <alice@example.com>",
        "home": "/home/alice/work",
        "host": "node.tailbeef.ts.net"
    })
    .to_string();
    let result_kinds: Vec<(Kind, String)> = det
        .detect(&result_json)
        .into_iter()
        .map(|h| (h.kind, h.value))
        .collect();
    assert_eq!(
        result_kinds,
        [
            (Kind::Email, "alice@example.com".into()),
            (Kind::Username, "alice".into()),
            (Kind::TailnetHost, "node.tailbeef.ts.net".into()),
        ]
    );
}

#[test]
fn detect_personal_recovers_details_overlapping_secrets_in_text_and_nested_json() {
    let secret = s(&["sk-proj-", "999988887777666655554444"]);
    let email = format!("riley.person+{secret}@example.org");
    let det = Detector::new(&Owner {
        username: Some("alice".into()),
        terms: vec![],
    });

    // Plain text: `detect()` drops the email because a secret overlaps it, while
    // `detect_personal()` recovers the full email span for read-time partial-overlap masking.
    let plain_hits = det.detect_personal(&format!("Contact {email}"));
    assert_eq!(plain_hits.len(), 1);
    assert_eq!(plain_hits[0].kind, Kind::Email);
    assert_eq!(plain_hits[0].value, email);

    // JSON with escapes before the hit, nested JSON, and a credential-named key.
    let inner = json!({ "password": format!("line1\n{email}") }).to_string();
    let outer = json!({ "payload": inner }).to_string();
    let json_hits = det.detect_personal(&outer);
    assert_eq!(json_hits.len(), 1);
    assert_eq!(json_hits[0].kind, Kind::Email);
    assert_eq!(json_hits[0].value, email);
    assert!(outer[json_hits[0].range.clone()].contains("riley.person"));
}

#[test]
fn credentials_in_context_leave_the_surrounding_text_intact() {
    let pw = s(&["Cove!", "7:Glass"]);
    let sig = s(&["r7Fn9", "%2BLa8q", "/4=="]);
    for (line, value) in [
        (
            format!("🔑 postgresql://report:{pw}@db.example.invalid:5432/stats?sslmode=require"),
            &pw,
        ),
        (format!("redis://:{pw}@[::1]:6379/2"), &pw),
        (format!("sync --password {pw} --dry-run"), &pw),
        (format!("Use `--password {pw}` here."), &pw),
        (format!("Run `sync --password {pw}`."), &pw),
        (format!("Retry (`sync --password={pw}`)."), &pw),
        (format!("Run **``sync --password {pw}``**."), &pw),
        (
            format!("curl -u 'reader:{pw}' https://example.invalid"),
            &pw,
        ),
        (format!("curl --user=reader:{pw} -I"), &pw),
        (format!("Set-Cookie: auth_token={sig};Path=/"), &sig),
        (format!("Cookie: __Host-session={sig};other=public"), &sig),
        (format!("Cookie: lang=en; session={sig}; theme=dark"), &sig),
        (format!("Set-Cookie: sid={sig};Path=/; HttpOnly"), &sig),
        (format!("GET /report?sig={sig}&page=4 HTTP/1.1"), &sig),
        (
            format!("https://files.invalid/a?signature={sig}&part=2"),
            &sig,
        ),
        (format!("mongodb+srv://reader:{pw}@db.invalid/app"), &pw),
        (
            format!("https://files.invalid/a?part=2&X-Amz-Signature={sig}#tab"),
            &sig,
        ),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[value]), "{line}");
    }
    assert_eq!(
        found(&format!("Cookie: auth_token={sig};sid={pw};lang=en")),
        hits(Kind::AssignedSecret, &[&sig, &pw])
    );
    let spaced = s(&["Orchid", " meadow", " 19!"]);
    assert_eq!(
        found(&format!(r#"curl -u reader:"{spaced}" -I"#)),
        hits(Kind::AssignedSecret, &[&spaced])
    );
    assert_eq!(
        found(&format!("sync --password '{spaced}' --dry-run")),
        hits(Kind::AssignedSecret, &[&spaced])
    );
}

#[test]
fn context_survives_json_decoding_and_is_local_to_one_field_or_argument() {
    let pw = s(&["Quay!", "é72", "Fern"]);
    let sid = s(&["v2_8Lm", "Qj54", "nW+y=="]);
    let input = json!({
        "args": ["--password", pw, "public-label", "-u", format!("reader:{pw}")],
        "headers": {"cOoKiE": format!("theme=dark; sessionid={sid}; lang=en")},
        "other": format!("sessionid={sid}"),
        "unrelated": ["--password", null, "public-label", "--password", ["public-label"]]
    });
    let encoded = input.to_string().replace('é', r"\u00e9");
    let expected = [&pw, &pw, &sid];
    let parsed = detect_value(&input);
    let raw = detect(&encoded);
    assert_eq!(parsed.len(), expected.len());
    assert_eq!(raw.len(), expected.len());
    for ((p, h), want) in parsed.iter().zip(&raw).zip(expected) {
        assert_eq!(p.hit.kind.class(), Class::Secret);
        assert_eq!((&p.hit.value, &h.value), (want, want));
        assert_eq!(encoded[h.range.clone()].replace(r"\u00e9", "é"), *want);
    }
    assert_eq!(parsed[1].hit.range.start, "reader:".len());
    assert_eq!(parsed[2].hit.range.start, "theme=dark; sessionid=".len());

    // A literal command argument can itself look like a JSON string.
    let literal = json!(pw).to_string();
    let args = json!(["--password", literal]);
    assert_eq!(places(&args)[0].3, literal);
    assert_eq!(detect(&args.to_string())[0].value, literal);

    // A file operand can look like a flag. A wrapper can also forward real flags.
    let paths = json!([
        "cp",
        "--",
        "--password",
        "release-notes.md",
        "./--password=release-notes.md",
        "incoming/--password=release-notes.md",
        "--password=release-notes.md"
    ]);
    assert!(places(&paths).is_empty());
    assert!(found(&paths.to_string()).is_empty());
    let forwarded = json!(["exec", "--", "tool", "--password", pw]);
    assert_eq!(places(&forwarded)[0].3, pw);
    assert_eq!(detect(&forwarded.to_string())[0].value, pw);
}

#[test]
fn credential_lookalikes_are_left_alone() {
    for line in [
        "postgres://localhost:5432/db",
        "postgres://reader:${DB_PASSWORD}@localhost:5432/db",
        "GET /report?sig=a%2Fb&signature=${URL_SIGNATURE} HTTP/1.1",
        "signature=release-candidate",
        "Cookie: locale=en; theme=midnight-blue; sid=deleted",
        "Set-Cookie: auth_token=${SESSION_TOKEN};Path=/",
        "session=build-worker-42 sid=public-identifier",
        "sync --password-stdin < /tmp/input",
        "sync --password --dry-run",
        "sync --password \"$DB_PASSWORD\"",
        "curl --user \"$USER:$PASSWORD\" https://example.invalid",
        "tool -u https://example.invalid/public",
        "The password is case-sensitive.",
        "The initial password is auto-generated.",
    ] {
        assert!(
            detect(line).iter().all(|h| h.kind.class() != Class::Secret),
            "{line}"
        );
    }
}

#[test]
fn explicit_password_disclosures_keep_their_sentence_boundaries() {
    let pw = s(&["Pear!", "4Lily"]);
    let phrase = s(&["plum green", " floor bay"]);
    let token = s(&["b9012ae8", "67170f12", "a028c1ee"]);
    for (line, expected) in [
        (format!("🔑 My database password is {pw}. Continue."), &pw),
        (format!("The old password was {pw}, please rotate it."), &pw),
        (
            format!("Log in with the password !{pw} now."),
            &format!("!{pw}"),
        ),
        (format!("The passphrase is \"{phrase}\". Save it."), &phrase),
        (format!("The API key is `{token}`."), &token),
        (format!("My access token is {token}."), &token),
    ] {
        assert_eq!(
            found(&line),
            hits(Kind::AssignedSecret, &[expected]),
            "{line}"
        );
    }
    let line = format!("The password is {pw}. The passphrase is '{phrase}'.");
    assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&pw, &phrase]));
    assert_eq!(places(&json!({"text": line})).len(), 2);
}

#[test]
fn explicit_password_fields_and_login_literals() {
    let pw = s(&["Tea", "#9"]);
    let longer = s(&["Dawn7", "Willow"]);
    for line in [
        format!("The password is {pw}."),
        format!("run --password {pw} --verbose"),
        format!("ALTER USER reader WITH PASSWORD '{pw}';"),
        format!("mail.login(\"reader\", \"{pw}\")"),
        format!("client.login(user, '{pw}')"),
        format!("<password>{pw}</password><port>8080</port>"),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&pw]), "{line}");
    }
    assert!(found_under("password", &pw));
    assert!(found_under("X-Access-Key", &longer));
    assert!(found_under("passphrase", &longer));
    let phrase = s(&["leaf glass", " kiln sparrow"]);
    assert!(field_found(&json!({"passphrase": phrase})));
    assert!(!found_under("element_token", &pw));
    assert!(!found_under("token", &pw));
}

#[test]
fn explicitly_labelled_one_time_codes_preserve_leading_zeroes() {
    let digits = s(&["058", "326"]);
    for line in [
        format!("Your verification code is {digits}."),
        format!("OTP: {digits} expires soon"),
        format!(r#"log fragment: "otp": "{digits}""#),
        format!("verification_code='{digits}'"),
        format!("Use {digits} as the one-time login code."),
        format!("One-time access code: {digits}"),
    ] {
        assert_eq!(
            found(&line),
            hits(Kind::AssignedSecret, &[&digits]),
            "{line}"
        );
    }
    let n = 580_000 + 376;
    let arg = json!({"body":{"otp": digits, "verification_code": n}, "code":n});
    let encoded = arg.to_string();
    assert_eq!(
        found(&encoded),
        hits(Kind::CredentialField, &[&digits, &n.to_string()])
    );
    assert_eq!(places(&arg).len(), 2);
}

#[test]
fn discussions_and_documentation_are_not_password_disclosures() {
    for line in [
        "The password is case-sensitive.",
        "The password is auto-generated.",
        "The password is user-defined.",
        "Your password is encrypted with AES-256.",
        "The password is SHA-256 hashed.",
        "The password is 12-characters long.",
        "The API key is optional.",
        "The API key is base64-encoded.",
        "The access token is 15-minutes old.",
        "The password is 12+characters long.",
        "The passphrase is \"not configured\".",
        "X-Access-Key: required",
        "The password is in 1Password.",
        "The password is \"not configured\".",
        "The password is `$DB_PASSWORD`.",
        "Your access token is ${API_TOKEN}.",
        "Enter the password when prompted.",
        "Password reset expires in 15 minutes.",
        "The password is ********.",
        "OTP: 6 digits. Error code: 483721.",
        "Verification code is 2026-12-01.",
        "Status code is 200. Ticket 483721 is closed.",
        "The session ID is 49acd390012456ae01437ee5.",
        "client.login(user, getpass.getpass())",
        "client.login('user', '${SERVICE_PASSWORD}')",
        "<password>changeme</password>",
        "X-Trace-ID: 17ae326b9ab01470",
    ] {
        assert_eq!(found(line), [], "{line}");
    }
    assert!(!field_found(&json!({"passphrase": "not configured"})));
    for key in ["sessionId", "pin", "code", "otp_length", "next_page_token"] {
        assert!(!field_found(&json!({key:"058376"})));
    }
}

#[test]
fn password_instructions_require_both_context_and_a_plausible_value() {
    let pw = s(&["Juniper!", "8Sun"]);
    let short = s(&["Q3", "#r"]);
    let phrase = s(&["Cedar", "9! ", "Quay", "7?"]);
    for (line, expected) in [
        (format!("Use {pw} to sign in."), &pw),
        (format!("Use {pw} to get into your account."), &pw),
        (format!("Type '{pw}' as your password."), &pw),
        (format!("Type `{phrase}` as your password."), &phrase),
        (format!(r#"Enter "{phrase}" as the password."#), &phrase),
        (format!("Set your password to '{phrase}'."), &phrase),
        (
            format!("Enter {short} when prompted for the password."),
            &short,
        ),
        (
            format!("Enter {short} when the app asks for a password."),
            &short,
        ),
        (format!("For the office Wi-Fi, use {pw}."), &pw),
        (format!("For guest WLAN use {pw}, then connect."), &pw),
        (format!("La contraseña de la cuenta es {pw}."), &pw),
        (format!("Contraseña:{pw}"), &pw),
        (format!("Contraseña del router: `{pw}`."), &pw),
        (format!("La clave para abrir el documento es {pw}."), &pw),
    ] {
        assert_eq!(
            found(&line),
            hits(Kind::AssignedSecret, &[expected]),
            "{line}"
        );
        assert_eq!(places(&json!({"note":line})).len(), 1);
    }
}

#[test]
fn labelled_pin_and_recovery_codes_preserve_the_rest_of_the_line() {
    let pin = s(&["048", "371"]);
    for line in [
        format!("Your login PIN is {pin}."),
        format!("Temporary PIN for the device: {pin}."),
        format!("The temporary PIN for your laptop is {pin} and expires soon."),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&pin]), "{line}");
    }
    let a = s(&["8371-", "4082"]);
    let b = s(&["0159-", "3942"]);
    let c = s(&["3421", "8670"]);
    for line in [
        format!("Recovery codes are {a} and {b}, {c}. Ticket 2578-1639 stays."),
        format!("Backup codes: {a}, {b}, and {c}."),
    ] {
        assert_eq!(
            found(&line),
            hits(Kind::AssignedSecret, &[&a, &b, &c]),
            "{line}"
        );
    }
    assert_eq!(
        found(&format!("Recovery code: {a}.")),
        hits(Kind::AssignedSecret, &[&a])
    );
}

#[test]
fn password_instructions_leave_settings_and_examples_readable() {
    let email = "support+2@example.invalid";
    assert_eq!(
        found(&format!("Use {email} to sign in.")),
        hits(Kind::Email, &[email])
    );
    for line in [
        "Use SSO to log in.",
        "Use @reader45 to log in.",
        "Use build@host42 to sign in.",
        "Use Ctrl+F2 to log in.",
        "Use `Ctrl+F2 shortcut` to log in.",
        "Type 'at least 12 characters' as your password.",
        r#"Enter "12 characters, no spaces!" as the password hint."#,
        "Use `12 characters, no spaces!` when prompted for a password hint.",
        "Use OAuth2+PKCE to authenticate.",
        "For the office Wi-Fi, use WPA2+AES.",
        "For guest WLAN use 5GHz+6GHz.",
        "Use OAuth2 to sign in.",
        "Use https://docs.invalid/login?next=2 to sign in.",
        "Use ${LOGIN_KEY2} to get into the console.",
        "For the office Wi-Fi, use WPA2-Enterprise.",
        "For guest WLAN use 5GHz.",
        "Enter 12+characters as your password.",
        "Enter your email when the form asks for a password.",
        "La contraseña del servicio es opcional.",
        "La clave para abrir el archivo es ${KEY2}.",
        "La clave de caché es abc+123456.",
        "GPIO pin for the display is 4831.",
        "Temporary PIN is 6 digits.",
        "Login PIN is 2026-10-08.",
        "The recovery codes are 8 digits long.",
        "Backup codes: 2026-12-01, 2026-12-02.",
        "Recovery codes: 1234-5678-9012, 20261212T18:00.",
        "Parcel numbers are 1357-8642 and 9241-7503.",
    ] {
        assert_eq!(found(line), [], "{line}");
    }
}

#[test]
fn a_repeated_password_is_only_matched_as_a_whole_word_in_the_same_text() {
    let pw = s(&["Lake!", "9Aster"]);
    let line =
        format!("{pw} again. The password is {pw}. Repeat: '{pw}'. Leave prefix{pw} intact.");
    assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&pw, &pw, &pw]));
    let url = format!("postgresql://reader:{pw}@db.invalid/app. Again: {pw}.");
    assert_eq!(found(&url), hits(Kind::AssignedSecret, &[&pw, &pw]));
    let dotted = format!("{pw}.");
    let url = format!("postgresql://reader:{dotted}@db.invalid/app. Again: '{dotted}'.");
    assert_eq!(found(&url), hits(Kind::AssignedSecret, &[&dotted, &dotted]));
    assert_eq!(found(&pw), []);
    let pin = s(&["318", "042"]);
    assert_eq!(
        found(&format!("OTP: {pin}. Issue {pin}.")),
        hits(Kind::AssignedSecret, &[&pin])
    );
}

#[test]
fn token_lists_cover_each_opaque_string_in_both_json_paths() {
    let a = s(&["ae71b3cd", "1e910df4", "981ac57b"]);
    let b = s(&["Pine_2X7", "tR90nF3L", "wC9x8S20"]);
    let value = json!({"outer":{"tokens":[a,"ordinary",b]}});
    assert_eq!(
        places(&value),
        [
            (vec![0, 0, 0], false, Kind::CredentialField, a.clone()),
            (vec![0, 0, 2], false, Kind::CredentialField, b.clone()),
        ]
    );
    let expected = hits(Kind::CredentialField, &[&a, &b]);
    assert_eq!(found(&value.to_string()), expected);
    assert_eq!(
        found(&json!({"data":value.to_string()}).to_string()),
        expected
    );
    let encoded = value
        .to_string()
        .replace("tokens", r"to\u006bens")
        .replace(&a, &a.replacen('a', r"\u0061", 1));
    let found = detect(&encoded);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].value, a);
    assert_eq!(
        &encoded[found[0].range.clone()],
        a.replacen('a', r"\u0061", 1)
    );
}

#[test]
fn token_lists_leave_counts_words_references_and_other_fields_alone() {
    let id = s(&["41cbe8d2", "a27d0319", "95af14be"]);
    let value = json!({
        "tokens": [123456789, "123456789012345678", "identifier", "internationalization",
            "ordinary words with 3141592653589793", "short4id", "<|endoftext|>",
            "WIDGET_LABEL_V2", "${LONG_TOKEN_REFERENCE2}", "user2@example.invalid",
            {"name":id}, null, false],
        "max_tokens": [id], "input_tokens": 123456789,
        "metadata": {"tokens": id}, "other": [id]
    });
    assert!(
        detect_value(&value)
            .iter()
            .all(|h| h.hit.kind.class() != Class::Secret)
    );
    assert!(
        detect(&value.to_string())
            .iter()
            .all(|h| h.kind.class() != Class::Secret)
    );
    let pw = s(&["Birch!", "9a"]);
    let args = json!({"tokens":["--password",pw]});
    assert_eq!(found(&args.to_string()), hits(Kind::AssignedSecret, &[&pw]));
    assert_eq!(places(&args).len(), 1);
}

#[test]
fn xml_pin_masks_only_the_digits_in_text_and_tool_input() {
    let pin = s(&["058", "321"]);
    let other = s(&["48", "27"]);
    let xml = format!("<pin>{pin}</pin><port>8080</port><PIN>\n {other} </PIN>");
    let expected = hits(Kind::AssignedSecret, &[&pin, &other]);
    assert_eq!(found(&xml), expected);
    let input = json!({"body":xml});
    assert_eq!(found(&input.to_string()), expected);
    assert_eq!(
        places(&input),
        [
            (vec![0], false, Kind::AssignedSecret, pin),
            (vec![0], false, Kind::AssignedSecret, other),
        ]
    );
    for line in [
        "<pin>7</pin>",
        "<pin>000000</pin>",
        "<pin>NONE</pin>",
        "<pin>2026-12-19</pin>",
        "<pin>12 34</pin>",
        "<pincode>123456</pincode>",
        "<pin>123456</port>",
        "<gpio_pin>123456</gpio_pin>",
    ] {
        assert_eq!(found(line), [], "{line}");
    }
}

#[test]
fn credential_formats_in_commands_headers_and_nested_fields() {
    let token = s(&["17c9451a", "b693cd1e", "70c538de"]);
    for line in [
        format!("push --token {token} --retry"),
        format!("fetch --access-token '{token}'"),
        format!("CLOUD_SECRET_ACCESS_KEY={token}"),
        format!("Cookie: csrftoken={token}; theme=red"),
        format!("Set-Cookie: login_ticket={token}; Secure"),
        format!("<auth><token>{token}</token></auth>"),
        format!("Authorization: Basic {token}\nX-Role: read"),
        format!("https://host.invalid/reset?code={token}&lang=de"),
        format!("Generated client credentials:\n{token}\nDone"),
        format!("Paste your API key here: {token}"),
        format!("\u{60}client_secret=\"{token}\"\u{60}"),
    ] {
        assert_eq!(
            found(&line),
            hits(Kind::AssignedSecret, &[&token]),
            "{line}"
        );
    }
    for arg in [
        json!({"args":["publish","--auth-token",token]}),
        json!({"args":["upload","--api-key",token]}),
        json!({"webhookSecret":token}),
        json!({"secretKey":token}),
        json!({"secret_key":token}),
    ] {
        let text = arg.to_string();
        let hits = detect(&text);
        assert_eq!(hits.len(), 1, "{text}");
        assert_eq!(hits[0].value, token);
        let parsed = places(&arg);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].3, token);
        assert_eq!(parsed[0].2, hits[0].kind);
    }
    let repeated = format!("export CLIENT_TOKEN={token}\nvalue was {token}.");
    assert_eq!(
        found(&repeated),
        hits(Kind::AssignedSecret, &[&token, &token])
    );
}

#[test]
fn labelled_password_changes_and_authentication_codes() {
    let code = s(&["029", "681"]);
    for line in [
        format!("My PIN is {code}."),
        format!("MFA code for build-tools: {code}"),
        format!("Your two-factor code is {code}"),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&code]), "{line}");
    }
    for pw in [
        s(&["Sand8", "AndOak"]),
        s(&["alder39", "_forest"]),
        s(&["golden", "-moon-72"]),
    ] {
        for line in [
            format!("New password for editor: {pw}."),
            format!("I changed the password to {pw} yesterday."),
            format!("Try {pw} as your password."),
            format!("Le mot de passe est {pw}."),
            format!("Das Passwort für denver lautet {pw}."),
            format!("The password is {pw}."),
        ] {
            assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&pw]), "{line}");
        }
    }
}

#[test]
fn status_descriptions_and_help_are_not_credentials() {
    for line in [
        "API_KEY=REPLACE_WITH_API_KEY",
        "token=NOT_CONFIGURED",
        "Unexpected token: Identifier at position 34",
        "Usage: fetch --password PASSWORD --token TOKEN",
        "The passphrase is \"stored in a vault\".",
        "The passphrase is \"not available right now\".",
        "GET /reference?signature=publicFunctionName",
        "https://host.invalid/docs?sig=some-handler",
        "https://host.invalid/help?code=404",
        "The password is 12-characters long.",
        "The password is SHA-256 hashed.",
        "The password is base64-encoded.",
        "The password is Windows10-compatible.",
        "The password is generated by 1Password.",
        "The password for the account is optional.",
        "Try OAuth2 as the password manager.",
        "Login PIN is 2026-10-08.",
    ] {
        assert_eq!(found(line), [], "{line}");
    }
    let input = json!({"secret":"not configured", "authorization":"optional",
        "nested":{"authorization":"Bearer ${SERVICE_KEY}"},"credential":"staging-profile"});
    assert!(places(&input).is_empty());
    assert!(found(&input.to_string()).is_empty());
    let pw = s(&["disabled", "-Root9!"]);
    assert!(found_under("password", &pw));
    assert!(found_under("password", &s(&["dis", "abled"])));
}

#[test]
fn environment_pairs_and_login_pins_are_local_to_their_container() {
    let t = s(&["nS8qXKd2", "b39a5YZm", "t170hu84"]);
    let pin = s(&["018", "735"]);
    let input = json!({
        "env":[{"name":"BUILD_TOKEN","value":t},{"name":"BUILD_ID","value":t}],
        "login":{"pin":pin,"other":{"pin":pin}},
        "pin":pin,
        "map":{"name":"BUILD_TOKEN","value":t}
    });
    assert_eq!(places(&input).len(), 2);
    assert_eq!(
        found(&input.to_string()),
        hits(Kind::CredentialField, &[&t, &pin])
    );
    let raw = format!(
        r#"{{"environment":[{{"value":"{t}","name":"API_KEY"}},{{"value":"{t}"}},{{"name":"API_KEY"}}]}}"#
    );
    assert_eq!(found(&raw), hits(Kind::CredentialField, &[&t]));
    assert_eq!(places(&serde_json::from_str(&raw).unwrap()).len(), 1);
    assert_eq!(
        found(&format!("unexpected token: {t}")),
        hits(Kind::AssignedSecret, &[&t])
    );
}

#[test]
fn auth_schemes_and_escaped_whitespace_are_outside_the_secret() {
    let token = s(&["3529f018", "87ab914a", "1405ef63"]);
    for scheme in ["Basic", "Bearer"] {
        let v = json!({"Authorization":format!("{scheme}\t {token}")});
        let found_value = detect_value(&v);
        assert_eq!(found_value.len(), 1);
        assert_eq!(found_value[0].hit.range.start, scheme.len() + 2);
        assert_eq!(found_value[0].hit.value, token);
        assert_eq!(
            found(&v.to_string()),
            hits(Kind::CredentialField, &[&token])
        );
        let fallback = format!("${{AUTH:-{token}}}");
        let header = json!({"Authorization": format!("{scheme} {fallback}")});
        assert_eq!(places(&header)[0].3, fallback);
        assert_eq!(
            found(&header.to_string()),
            hits(Kind::CredentialField, &[&fallback])
        );
    }
}

#[test]
fn hardware_markers_only_exempt_the_adjacent_pin() {
    let pin = s(&["129", "874"]);
    let xml = format!("<gpio><pin>4913</pin></gpio><auth><pin>{pin}</pin></auth>");
    assert_eq!(found(&xml), hits(Kind::AssignedSecret, &[&pin]));
    assert!(found("<pin>1234</pin> <kind>hardware</kind>").is_empty());
}

#[test]
fn status_reports_and_storage_descriptions_keep_their_context() {
    assert!(found("node: password: disabled").is_empty());
    assert_eq!(found("password: disabled").len(), 1);
    assert_eq!(
        found("node: password: \"disabled\""),
        hits(Kind::AssignedSecret, &["disabled"])
    );
    let profile = json!({"credential":"west7-profile","passphrase":"kept in the vault"});
    assert!(places(&profile).is_empty());
    assert!(found(&profile.to_string()).is_empty());
    let phrase = s(&["stored olive", " leaf chestnut"]);
    assert!(field_found(&json!({"passphrase":phrase})));
    let t = s(&["tbX7Q2d0", "W8Xk3vP3", "6HcracCm"]);
    let p = s(&["clover7", "-palm"]);
    for line in [
        format!("New key: {t}."),
        format!("Visit https://auth.invalid/password/reset?code={t}."),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&t]));
    }
    assert_eq!(
        found(&format!("The password is {p}.")),
        hits(Kind::AssignedSecret, &[&p])
    );
}

#[test]
fn qualified_password_changes_keep_the_rest_of_the_instruction() {
    let pw = s(&["Raven", "19!Cedar"]);
    for line in [
        format!("Set the staging password to {pw} before deploying."),
        format!("I changed my work-vpn password to '{pw}'."),
        format!("Reset your database password to {pw}, then retry."),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&pw]), "{line}");
    }
}

#[test]
fn vault_phrases_have_an_explicit_choice_and_sentence_boundary() {
    let phrase = s(&["harbor cedar", " comet olive"]);
    for line in [
        format!("The vault phrase I chose was {phrase}. Then save."),
        format!("Vault phrase we selected is {phrase}"),
        format!("The vault passphrase I picked was \"{phrase}\"."),
    ] {
        assert_eq!(
            found(&line),
            hits(Kind::AssignedSecret, &[&phrase]),
            "{line}"
        );
    }
}

#[test]
fn login_codes_require_an_authenticator_source() {
    let code = s(&["018", "723"]);
    for line in [
        format!("Login requires {code} from the authenticator."),
        format!("Sign-in needs {code} from your authenticator app."),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&code]), "{line}");
    }
}

#[test]
fn personal_access_token_fields_match_in_text_and_tool_arguments() {
    let token = s(&["tC57pQ9SF", "wf48ZK4b", "SqS78u"]);
    let arg = json!({"payload":{"personalAccessToken":token}});
    assert_eq!(
        places(&arg),
        [(vec![0, 0], false, Kind::CredentialField, token.clone())]
    );
    let raw = arg.to_string();
    assert_eq!(found(&raw), hits(Kind::CredentialField, &[&token]));
    assert_eq!(found(cut(&raw)), hits(Kind::AssignedSecret, &[&token]));
    assert_eq!(
        found(&format!("personalAccessToken={token}")),
        hits(Kind::AssignedSecret, &[&token])
    );
}

#[test]
fn service_account_credential_on_the_following_line_is_one_value() {
    let token = s(&["8VgfrsA0", "my6b3WE9", "2fQ5d7"]);
    for line in [
        format!("Credential for service account:\n{token}\nUse once."),
        format!("Credentials for the service account:\r\n  {token}\r\nrole: admin"),
    ] {
        assert_eq!(
            found(&line),
            hits(Kind::AssignedSecret, &[&token]),
            "{line}"
        );
        assert_eq!(places(&json!({"output":line}))[0].3, token);
    }
}

#[test]
fn credential_discussions_and_labels_are_left_alone() {
    for line in [
        "Set the staging password to a unique value.",
        "Change your admin password to 12-characters or more.",
        "Set the local password to ${DATABASE_PASSWORD}.",
        "The vault phrase I chose was stored in my keychain.",
        "The vault phrase we selected is easy to remember now.",
        "The vault phrase I chose was four random lowercase words.",
        "The vault phrase I chose was never shared with anyone.",
        "The vault phrase I chose was randomly generated yesterday.",
        "The vault phrase I selected was intentionally left blank today.",
        "The vault phrase I picked is much longer than before.",
        "The vault phrase I chose was rejected twice last night.",
        "The vault passphrase I selected was one of several options.",
        "A vault phrase can include several ordinary words.",
        "Login requires 6 digits from the authenticator.",
        "Login requires 000000 from the authenticator.",
        "Login requires 523871 from the ticket queue.",
        "The build requires 523871 from the authenticator.",
        "Credential for service account:\n${SERVICE_KEY}",
        "Credential for service account:\n<not configured>",
        "Credential for service account:\nhttps://docs.invalid/login",
        "Credential for service account:\n2026-12-01",
        "Credential for service account:\nexample5.invalid is the host",
        "Credential for service account:\nuser2791000@service.invalid",
        "Credential for service account:\nRead the documentation.",
        "personalAccessToken=REPLACE_WITH_TOKEN",
    ] {
        assert!(
            !detect(line).iter().any(|h| h.kind.class() == Class::Secret),
            "{line}"
        );
    }
    for v in [
        "optional",
        "disabled",
        "not configured",
        "read-only",
        "<redacted>",
        "${USER_TOKEN}",
        "********",
    ] {
        let arg = json!({"personalAccessToken":v,"ci_personalAccessToken":v,"personalAccessTokenId":"ticket67348002019"});
        assert!(places(&arg).is_empty(), "{arg}");
        assert!(found(&arg.to_string()).is_empty(), "{arg}");
    }
}

#[test]
fn explicit_passphrases_end_at_the_clause_boundary() {
    let phrase = s(&["mint barrel", " apricot crow"]);
    for text in [
        format!("Unlock the backup with the passphrase {phrase}. Next step."),
        format!("I picked a passphrase for west-1. It’s {phrase}."),
        format!("We selected a passphrase for testing. It is {phrase}!"),
    ] {
        assert_eq!(
            found(&text),
            hits(Kind::AssignedSecret, &[&phrase]),
            "{text}"
        );
    }
    for text in [
        "Unlock the backup with the passphrase you saved last week.",
        "Unlock staging with the passphrase stored in your keychain.",
        "Unlock a user with the passphrase reset procedure described below.",
        "I picked a passphrase for billing. It is different every single time.",
        "I chose a passphrase for beta. It is no longer valid today.",
        "We picked a passphrase for staging. It is easy to remember.",
        "I chose a passphrase. Then we talked. It is bright shiny blue paint.",
    ] {
        assert!(found(text).is_empty(), "{text}");
    }
}

#[test]
fn simpler_passwords_still_need_an_explicit_context() {
    let pw = s(&["Twilight", "brook", "26"]);
    for line in [
        format!("The password is {pw}."),
        format!("Le mot de passe est {pw}."),
        format!("ALTER USER app WITH PASSWORD '{pw}';"),
        format!("Use {pw} to log in to the staging site."),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&pw]), "{line}");
    }
    assert_eq!(
        found(&format!("The password was {pw}. Again: {pw}.")),
        hits(Kind::AssignedSecret, &[&pw, &pw])
    );
    for value in [
        s(&["copper", "35_mint"]),
        s(&["forest-", "night-21"]),
        s(&["meadow", "@forest23"]),
    ] {
        assert_eq!(
            found(&format!("Use {value} to log in to the admin portal.")),
            hits(Kind::AssignedSecret, &[&value])
        );
    }
    for text in [
        &format!("Updated {pw} yesterday."),
        "Use customer_success42 to log in to the staging site.",
        "Use dev-team79 to sign in to the support portal.",
        "Use admin@host24 to log in to the release server.",
        "Use release-team-01 to sign in to the Linux machine.",
        "Use 1Password to log in to the staging site.",
        "Use build@host42 to log in.",
        "Use operator@host24.invalid to log in to the admin portal.",
        "Use account-32 to log in to staging.",
        "The password is Windows11 compatible.",
        "Use Control+F12 to sign in.",
        "Use john_smith to sign in.",
    ] {
        assert!(
            !detect(text).iter().any(|h| h.kind.class() == Class::Secret),
            "{text}"
        );
    }
}

#[test]
fn phone_codes_require_a_login_purpose() {
    let code = s(&["091", "864"]);
    for line in [
        format!("North sent {code} to my phone to confirm the login."),
        format!("They texted {code} to your mobile to verify your sign-in."),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&code]));
    }
    for line in [
        "They sent 421371 to my phone to confirm the order.",
        "They sent 000000 to your phone to confirm the login.",
        "The courier sent 421371 to my phone.",
        "They sent 521289 to my printer to confirm the login.",
    ] {
        assert!(found(line).is_empty());
    }
}

#[test]
fn only_extend_a_recognized_key_to_an_explicit_second_key() {
    let first = s(&["gh", "p_", &"u7P1".repeat(9)]);
    let next = s(&["gSy8Zm11", "8Hwcvr47", "TJ787sbP"]);
    let generic = s(&["D8pyT5uB", "hU672uy3", "RcG9y4yt"]);
    assert_eq!(
        found(&format!(
            "The first API key is {generic}, the second key is {next}."
        )),
        hits(Kind::AssignedSecret, &[&generic, &next])
    );
    for line in [
        format!("Key one is {first}, and the second is {next}."),
        format!("The first API key is {first}, the second key is {next}."),
    ] {
        assert_eq!(
            found(&line),
            vec![
                (Kind::GithubToken, first.clone()),
                (Kind::AssignedSecret, next.clone())
            ]
        );
    }
    assert!(found(&format!("Key one is display, and the second is {next}.")).is_empty());
    for line in [
        format!("The request used {first}, and the second is {next}."),
        format!("Key one is {first}, and the second is pending."),
        format!("Key one is {first}, and the second is {next}@team.invalid."),
    ] {
        assert_eq!(
            detect(&line)
                .iter()
                .filter(|h| h.kind.class() == Class::Secret)
                .count(),
            1
        );
    }
}

#[test]
fn session_ids_are_credentials_only_in_authentication_responses() {
    let value = s(&["cd73048d", "cb7608f4", "05aff9cc"]);
    let body = json!({"sessionId":value,"ttl":3600});
    let escaped = value.replacen('c', r"\u0063", 1);
    let line = format!(
        "POST /auth -> {}",
        body.to_string().replace(&value, &escaped)
    );
    assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&escaped]));
    assert_eq!(detect(&line)[0].value, value);
    let pair = format!("{line} latency_ms=19 | POST /login 200 {body} latency_ms=20");
    assert_eq!(
        found(&pair),
        hits(Kind::AssignedSecret, &[&escaped, &value])
    );
    for line in [
        format!("INFO POST /auth -> {body}"),
        format!("INFO POST /auth -> {body} latency_ms=19"),
        format!("POST /login 200 {{\"expires\":60,\"session_id\":\"{value}\"}}\nDone"),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&value]));
        assert_eq!(places(&json!({"output":line}))[0].3, value);
    }
    for line in [
        format!("POST /events -> {body}"),
        format!("POST /auth/telemetry -> {body}"),
        format!("POST /auth -> {{\"debug\":{body}}}"),
        format!("POST /auth -> {{}}\n{body}"),
        format!("POST /login 401 {body}"),
        format!("GET /auth -> {body}"),
        body.to_string(),
        value.clone(),
    ] {
        assert!(found(&line).is_empty(), "{line}");
    }
}

#[test]
fn raw_hash_in_url_passwords_keeps_the_host_and_fragment() {
    let pw = s(&["Crane", "#84", "Prairie"]);
    let encoded = pw.replace('#', "%23");
    for (scheme, user, value) in [
        ("https", "editor", &pw),
        ("mysql", "reader", &pw),
        ("postgresql", "db", &pw),
        ("redis", "", &pw),
        ("https", "editor", &encoded),
    ] {
        let line = format!("{scheme}://{user}:{value}@host.invalid:8000/db#readme");
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[value]));
        let arg = json!({"args":{"url":line}});
        assert_eq!(
            places(&arg),
            [(vec![0, 0], false, Kind::AssignedSecret, value.clone())]
        );
        assert_eq!(
            found(&arg.to_string()),
            hits(Kind::AssignedSecret, &[value])
        );
    }
}

#[test]
fn introduced_api_keys_preserve_delimiters() {
    let key = s(&["Md3G8fK4", "fdX4rQn2", "b6o52pA"]);
    for text in [
        format!("Here is the API key: {key}. Keep this private."),
        format!("Here’s your API key: '{key}', then run the job."),
        format!("Here is my API key:\r\n  {key}\nEnd"),
        format!("Here is an API key: \"{key}\"."),
    ] {
        assert_eq!(found(&text), hits(Kind::AssignedSecret, &[&key]), "{text}");
        assert_eq!(places(&json!({"output":text}))[0].3, key);
    }
}

#[test]
fn letter_only_keys_require_strong_context_and_mixed_case() {
    let key = s(&["HhNyAUjT", "aZZbWqbd", "sUScexg"]);
    for text in [
        format!("Copy the token here: {key}"),
        format!("Generated key: {key}\nCreated for test"),
        format!("Credential for service account:\n{key}\nend"),
        format!("Here is the API key: {key}."),
        format!("Open https://host.invalid/reset?code={key}&mode=local"),
    ] {
        assert_eq!(found(&text), hits(Kind::AssignedSecret, &[&key]), "{text}");
    }
    for text in [
        key.clone(),
        format!("Reference: {key}."),
        format!("https://host.invalid/help?code={key}"),
        format!("Here is the API key: {key}@host.invalid"),
        format!("Generated key: {key}@host.invalid"),
        format!("https://host.invalid/reset?code={key}@host.invalid"),
        format!("Here is the API key: https://host.invalid/{key}"),
        format!("Here is the cache key: {key}"),
    ] {
        assert!(
            !detect(&text)
                .iter()
                .any(|h| h.kind.class() == Class::Secret),
            "{text}"
        );
    }
}

#[test]
fn token_instructions_keep_internal_dots_in_the_same_finding() {
    let key = s(&["Q8v4EXF1", "FwSa9XkA.", "XmP6q1kF", "tQ8vVxRo"]);
    let line = format!("Copy the token here: {key}.");
    assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&key]));
}

#[test]
fn api_documentation_and_port_fragments_are_not_credentials() {
    for text in [
        "Here is the API key: ApplicationConfigurationManager",
        "Here is the API key: APIKeyManagementService",
        "Paste your token here: OAuthClientIDProvider",
        "Generated key: MyAPIKeyConfiguration",
        "Here is your API key: /settings/dev12345/credentials",
        "Here is your API key: $APPLICATION_API_KEY",
        "Here is your API key: REPLACE_WITH_API_KEY",
        "Here is the API key: /var/apps/worker41/config",
        "Here is an API key: readonly",
        "Here is the API key: contact_team123456@company.invalid",
        "Generated key: PasswordResetInstructions",
        "Credential for service account:\nGatewayAuthenticationManager",
        "https://host.invalid/verify?code=AccountVerificationInstructions",
        "https://host.invalid:8080#support@office.invalid",
        "http://localhost:3000#v2-release@team.invalid",
        "https://host.invalid/docs#helpdesk@office.invalid",
        "https://host.invalid:8443/?key=guide#group@team.invalid",
    ] {
        assert!(
            !detect(text).iter().any(|h| h.kind.class() == Class::Secret),
            "{text}"
        );
    }
}

#[test]
fn a_sentence_period_after_a_flag_reference_is_not_part_of_a_token() {
    for line in [
        "Run with --access-token $INPUT_TOKEN.",
        r#"Run with --access-token "$INPUT_TOKEN"."#,
        r#"Run `tool --token "$INPUT_TOKEN"`."#,
        r#"Run with --api-key="$PROJECT_KEY"."#,
        r#"For this project use --token "$api_key". Then continue."#,
        "The manual shows --token $service_token. Continue.",
        "You can use --api-key=$API_KEY.",
        "For the CLI, pass --auth-token $AUTH_TOKEN_2.",
        "Use --client-secret ${DEPLOY_TOKEN}.",
        "Try --password $DB_PASSWORD.",
    ] {
        assert!(found(line).is_empty(), "{line}");
        assert!(places(&json!({"command":line})).is_empty());
    }
    let dotted = s(&["kL4aBvP", "S5C8mYct", "."]);
    let mixed = s(&["$", "Qn8hW3", "xRaYvf."]);
    for value in [&dotted, &mixed] {
        assert_eq!(
            found(&format!("tool --token {value}")),
            hits(Kind::AssignedSecret, &[value])
        );
        assert_eq!(
            found(&format!("tool --token='{value}'")),
            hits(Kind::AssignedSecret, &[value])
        );
    }
    // Literal arguments and data fields have no sentence punctuation.
    let literal = s(&["$", "UPPER_CASE", "."]);
    assert_eq!(places(&json!({"args":["--token",literal]}))[0].3, literal);
    let args = json!({"args":["tool",format!("--token={literal}")]});
    assert_eq!(places(&args)[0].3, literal);
    assert_eq!(detect(&args.to_string())[0].value, literal);
    assert_eq!(
        found(&format!("tool --token '{literal}'")),
        hits(Kind::AssignedSecret, &[&literal])
    );
}

#[test]
fn an_empty_option_in_inline_code_cannot_consume_the_next_command() {
    let token = s(&["7q93Cve", "BR90zH3", "nG7S3rY"]);
    for option in ["--password", "--password="] {
        let text = format!("Use `{option}` (`--token {token}` also works).");
        assert_eq!(found(&text), hits(Kind::AssignedSecret, &[&token]));
        let adjacent = format!("Use `{option}` `--token {token}` instead.");
        assert_eq!(found(&adjacent), hits(Kind::AssignedSecret, &[&token]));
        assert!(found(&format!("Pass `{option}` interactively.")).is_empty());
    }
}

#[test]
fn a_flag_can_take_an_adjacent_inline_literal() {
    let value = s(&["Cedar", "!9", "Lawn"]);
    for line in [
        format!("Run `deploy` with `--password` `{value}`."),
        format!("Run ``deploy --password`` `'{value}'`."),
        format!("Use ``deploy`` with `--password` `{value}`."),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&value]));
    }
    for phrase in [format!("{value} Quay7?"), s(&["Cedar", " Lake", "7!"])] {
        let line = format!("Pass `--password` `{phrase}` to deploy.");
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&phrase]));
    }
    let mixed = format!("{value}``Quay7?``Lawn8!");
    assert_eq!(
        found(&format!("Use `deploy --password` `{mixed}`.")),
        hits(Kind::AssignedSecret, &[&mixed])
    );
    assert!(found("Use `--password` `$INPUT_PASSWORD`.").is_empty());
}

#[test]
fn quoting_prose_does_not_hide_inline_commands() {
    let value = s(&["Cedar", "9!", "Lawn?7"]);
    for line in [
        format!(r#"The instruction says: "Run `deploy` with `--password` `{value}`.""#),
        format!(r#"The instruction says: "Run (`deploy --password {value}`).""#),
        format!("Here's how: run `deploy --password` `'{value}'` and it's done."),
        format!("deploy --message 'Use `--password` `{value}`.'"),
    ] {
        assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&value]));
    }
}

#[test]
fn adjacent_inline_commands_are_not_flag_values() {
    for line in [
        "Use `deploy --password` `deploy --help` for syntax.",
        "Document `--password` `deploy --version` and `--help`.",
        "Try `--password` `'deploy' '--help'`.",
        "Try `--password` `deploy --label release9!`.",
        "Try `--password` `echo build9!`.",
    ] {
        assert!(found(line).is_empty(), "{line}");
    }
}

#[test]
fn earlier_literal_backticks_do_not_hide_inline_passwords() {
    let value = s(&["Cedar", "9!", "Lawn?7"]);
    let prefix = "Run printf '%s' prefix'show a ` marker 'suffix first.";
    let mention = prefix.replace("marker ", "marker --user ");
    let punctuated = format!("!{value}!");
    let literal = format!("{value}!`Quay1");
    for (line, expected) in [
        (
            format!("{prefix} Run `./deploy --user deployer --password` ``{value}``."),
            &value,
        ),
        (
            format!("{prefix} Run ``deploy --password`` `{punctuated}`. See --user (`name`)."),
            &punctuated,
        ),
        (
            format!("Run ` deploy --password ` ``{value}``. See --user in `name`."),
            &value,
        ),
        (
            format!("Run ``deploy --password {literal}``. See --user (`name`)."),
            &literal,
        ),
        (
            format!("{mention} Run ``deploy --password {literal}``."),
            &literal,
        ),
        (
            format!("Show ``` --label`. Run ``deploy --password`` ``{literal}``."),
            &literal,
        ),
    ] {
        assert_eq!(
            found(&line),
            hits(Kind::AssignedSecret, &[expected]),
            "{line}"
        );
    }
    let line = format!(
        "Run NOTE='show a ` marker --dry-run' deploy, then pass ``deploy --password`` `{value}`."
    );
    assert_eq!(found(&line), hits(Kind::AssignedSecret, &[&value]));
    for prefix in [
        "Show ``a ` character``.",
        r#"Run NOTE='show "status" and a ` character' deploy."#,
    ] {
        let line = format!("{prefix} Run ``deploy --user deployer --password`` `{value}`.");
        assert_eq!(
            found(&line),
            hits(Kind::AssignedSecret, &[&value]),
            "{line}"
        );
    }
    for label in ["'copy the ` mark'", r"'copy the \` mark'", r"copy\`mark"] {
        let line = format!("Run deploy --label {label} with `--password` `{value}`.");
        assert_eq!(
            found(&line),
            hits(Kind::AssignedSecret, &[&value]),
            "{line}"
        );
        assert_eq!(places(&json!({"command":line}))[0].3, value);
    }
}

#[test]
fn a_literal_backtick_run_does_not_replace_the_command_delimiter() {
    let value = s(&["Cedar", "9!", "Lawn?7"]);
    for (ticks, literal) in [
        ("`", "use a `` mark"),
        ("``", "use a ` mark"),
        ("`", "use a ` mark"),
        ("``", "show `--password` usage"),
        ("`", "update ` marker --dry-run"),
    ] {
        let label = format!("--label '{literal}'");
        for prefix in [
            format!("Pass {ticks}deploy {label} --password{ticks}"),
            format!("Run deploy {label} with {ticks}--password{ticks}"),
        ] {
            let line = format!("{prefix} `{value}` to deploy.");
            assert_eq!(
                found(&line),
                hits(Kind::AssignedSecret, &[&value]),
                "{line}"
            );
            assert_eq!(places(&json!({"command":line}))[0].3, value);
        }
    }
    let example = s(&["Field", "7!", "Quay8?"]);
    let line = format!(
        r#"She wrote "Pass ``deploy --label 'use `--password` `{example}`' --password`` `{value}`.""#
    );
    assert_eq!(
        found(&line),
        hits(Kind::AssignedSecret, &[&example, &value])
    );
}

#[test]
fn earlier_quotes_do_not_truncate_a_joined_password() {
    let tail = s(&[" Lawn", "7?", "Field9!"]);
    for prefix in [
        r"deploy --label 'C:\stage\' --env",
        "For the café's service, run",
        "After the `'` marker, run",
        r#"NOTE=abc" def!""#,
        r#"deploy --label abc" x "def"#,
    ] {
        for quote in ['\'', '"'] {
            let value = format!("xy{quote}{tail}{quote}");
            let line = format!("{prefix} APP_PASSWORD={value} deploy.");
            assert_eq!(
                found(&line),
                hits(Kind::AssignedSecret, &[&value]),
                "{line}"
            );
            assert_eq!(places(&json!({"command":line}))[0].3, value);
        }
    }
}

#[test]
fn a_quoted_assignment_ends_before_the_next_command() {
    let value = s(&["Cedar", "9!", "Lawn?7"]);
    for (q, inner) in [('"', "'"), ('\'', "\"")] {
        for v in [value.clone(), format!("{inner}{value}{inner}")] {
            for command in ["export", "/usr/bin/env", "./env"] {
                let line =
                    format!("Run {q}{command} APP_PASSWORD={v}{q}, then {q}deploy --dry-run{q}.");
                assert_eq!(
                    found(&line),
                    hits(Kind::AssignedSecret, &[&value]),
                    "{line}"
                );
            }
        }
    }
}

#[test]
fn joined_shell_fragments_stay_one_credential() {
    let value = s(&["Cedar", "9!", "Lawn?7"]);
    let prefixed = format!("{value}' `--token` Quay7?'");
    let joined = format!(r#"'{value}'"'"' `--token` Quay7?'"#);
    for (command, expected) in [
        (format!("APP_PASSWORD={prefixed} deploy"), prefixed.as_str()),
        (format!("deploy --password {prefixed}"), prefixed.as_str()),
        (
            format!("deploy --password {joined}"),
            &joined[1..joined.len() - 1],
        ),
    ] {
        assert_eq!(found(&command), hits(Kind::AssignedSecret, &[expected]));
        let input = json!({"command":command});
        assert_eq!(places(&input)[0].3, expected);
        assert_eq!(detect(&input.to_string())[0].value, expected);
    }
}

#[test]
fn backticks_inside_a_quoted_password_are_literal() {
    let value = s(&["Cedar", "9! ", "`--token` ", "Quay", "7?"]);
    for command in [
        format!("APP_PASSWORD='{value}' deploy --dry-run"),
        format!("deploy --password \"{value}\" --dry-run"),
    ] {
        assert_eq!(found(&command), hits(Kind::AssignedSecret, &[&value]));
        let input = json!({"command":command});
        assert_eq!(places(&input)[0].3, value);
        assert_eq!(detect(&input.to_string())[0].value, value);
    }
}

#[test]
fn letter_keys_in_token_arrays_and_named_fields_have_the_same_json_spans() {
    let token = s(&["kWwKDvML", "btrqFxzH", "CaPTrp"]);
    for field in ["personalAccessToken", "X-Access-Key", "tokens"] {
        let value = if field == "tokens" {
            json!({field:["words",token,70]})
        } else {
            json!({field:token})
        };
        assert_eq!(
            found(&value.to_string()),
            hits(Kind::CredentialField, &[&token]),
            "{field}"
        );
        let placed = places(&value);
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].3, token);
    }
    assert_eq!(
        found(&format!("X-Access-Key: {token}\nX-Region: west")),
        hits(Kind::AssignedSecret, &[&token])
    );
    assert!(found(&token).is_empty());
}

#[test]
fn groups_of_capitals_can_identify_a_letter_key_in_context() {
    for token in [
        s(&["QSLW", "ndcrtalxfntqb", "PNZ", "bksr"]),
        s(&["vghmttdy", "LVowX", "jrifkgsh", "Rppcd"]),
        s(&["PQRN", "cplb", "YN", "qgky", "XA", "gnycvzkd"]),
    ] {
        for line in [
            format!("https://test.invalid/reset?code={token}&scope=limited"),
            format!("Here is the API key: {token}."),
            format!("Generated key: {token}"),
        ] {
            assert_eq!(
                found(&line),
                hits(Kind::AssignedSecret, &[&token]),
                "{line}"
            );
        }
    }
}

#[test]
fn letter_key_fields_leave_common_program_names_alone() {
    for word in [
        "AuthenticationConfiguration",
        "getCurrentAccessToken",
        "DefaultHTTPClientProvider",
        "getUserIDFromRequest",
        "MyOAuthTokenRepository",
        "KubernetesAPIClientConfiguration",
        "APIKeyManagementService",
        "HTTPClientAPIKeyManager",
        "OAuthClientIDProvider",
        "JSONResponseBodyParser",
        "API_KEY_NOT_CONFIGURED",
        "notconfiguredatthismoment",
        "UPPERCASEPLACEHOLDER",
    ] {
        let arg = json!({"tokens":[word],"personalAccessToken":word,"X-Access-Key":word});
        assert!(places(&arg).is_empty(), "{arg}");
        assert!(found(&arg.to_string()).is_empty(), "{arg}");
        assert!(found(&format!("X-Access-Key: {word}")).is_empty(), "{word}");
    }
}
