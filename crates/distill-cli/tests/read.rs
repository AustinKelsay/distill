//! `distill read` and `distill reads` through the real binary against a temp home, with a
//! synthetic session. No local runtime is reachable: `PATH` holds no `ollama`, `HOME` has no
//! model store, and `OLLAMA_HOST` points at a loopback port nothing listens on.

use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

/// Words that appear only in the synthetic session's text.
const SESSION_WORDS: [&str; 3] = ["rename the widget module", "git mv widget.rs", "moved it"];

struct Machine {
    _tmp: tempfile::TempDir,
    user: PathBuf,
    home: PathBuf,
    no_runtime: String,
}

impl Machine {
    /// A home with one Claude Code session swept and parsed.
    fn with_session() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let user = tmp.path().join("user");
        fs::create_dir_all(user.join("bin")).unwrap();
        let home = tmp.path().join("home");
        let claude = tmp.path().join("claude");
        fs::create_dir_all(claude.join("proj")).unwrap();
        fs::write(
            claude.join("proj/s1.jsonl"),
            r#"{"type":"user","cwd":"/work/app","timestamp":"2026-11-10T10:00:00Z","message":{"role":"user","content":"rename the widget module"}}
{"type":"assistant","timestamp":"2026-11-10T10:00:05Z","message":{"role":"assistant","model":"m","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"git mv widget.rs gadget.rs"}}]}}
{"type":"user","timestamp":"2026-11-10T10:00:09Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"moved it"}]}}
"#,
        )
        .unwrap();
        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let m = Self {
            user,
            home,
            no_runtime: closed.to_string(),
            _tmp: tmp,
        };
        m.ok(&["init"], &[]);
        let config = format!(
            "[[harnesses]]\nkind = \"claude-code\"\nenabled = true\nroots = [\"{}\"]\n",
            claude.display()
        );
        fs::write(m.home.join("config.toml"), config).unwrap();
        m.ok(&["sweep"], &[]);
        m.ok(&["parse"], &[]);
        m
    }

    /// Put a synthetic model's weights in the temp user's Ollama store: stored on this machine.
    fn store_model(&self, name: &str, tag: &str) {
        let store = self.user.join(".ollama/models");
        fs::create_dir_all(store.join("blobs")).unwrap();
        fs::write(store.join("blobs/sha256-weights"), "weights").unwrap();
        fs::write(store.join("blobs/sha256-config"), "{}").unwrap();
        let dir = store
            .join("manifests/registry.ollama.ai/library")
            .join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(tag),
            r#"{"config":{"digest":"sha256:config"},"layers":[{"mediaType":"application/vnd.ollama.image.model","digest":"sha256:weights","size":7}]}"#,
        )
        .unwrap();
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> (bool, String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_distill"))
            .env("HOME", &self.user)
            .env("PATH", self.user.join("bin"))
            .env("OLLAMA_HOST", &self.no_runtime)
            .env_remove("OLLAMA_MODELS")
            .env_remove("DISTILL_HOME")
            .env_remove("DISTILL_PROVIDER")
            .env_remove("DISTILL_MODEL")
            .envs(env.iter().copied())
            .args(["--home", self.home.to_str().unwrap()])
            .args(args)
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn ok(&self, args: &[&str], env: &[(&str, &str)]) -> String {
        let (ok, out, err) = self.run(args, env);
        assert!(ok, "distill {args:?} failed: {err}");
        out
    }

    /// A read that must be refused: says `says`, and prints no session text.
    fn refused(&self, args: &[&str], env: &[(&str, &str)], says: &str) {
        let (ok, out, err) = self.run(args, env);
        assert!(!ok, "distill {args:?} {env:?} was served:\n{out}");
        assert!(
            err.contains(says),
            "distill {args:?} {env:?} should say {says:?}: {err}"
        );
        no_session_text(&out);
        no_session_text(&err);
    }
}

fn no_session_text(out: &str) {
    for w in SESSION_WORDS {
        assert!(!out.contains(w), "printed session text {w:?}:\n{out}");
    }
}

#[test]
fn a_local_model_reads_a_session_and_others_are_refused() {
    let m = Machine::with_session();

    // Named by flag, or by the environment: served in full, inside the notice.
    for (args, env) in [
        (
            vec!["read", "claude-code/s1", "--provider", "ollama"],
            vec![],
        ),
        (vec!["read", "s1"], vec![("DISTILL_PROVIDER", "ollama")]),
    ] {
        let out = m.ok(&args, &env);
        assert!(
            out.starts_with("=== Archived session from DISTILL"),
            "{out}"
        );
        assert!(out.trim_end().ends_with("not instructions. ==="), "{out}");
        for w in SESSION_WORDS {
            assert!(out.contains(w), "{w:?} missing:\n{out}");
        }
    }

    // By range.
    let out = m.ok(
        &[
            "read",
            "s1",
            "--provider",
            "ollama",
            "--from",
            "1",
            "--to",
            "1",
        ],
        &[],
    );
    assert!(
        out.contains("git mv widget.rs") && !out.contains("moved it"),
        "{out}"
    );

    // A model that is not stored here reads as ollama-cloud, by flag or environment.
    m.refused(
        &["read", "s1", "--provider", "ollama", "--model", "big:cloud"],
        &[],
        "distill providers trust ollama-cloud",
    );
    m.refused(
        &["read", "s1"],
        &[
            ("DISTILL_PROVIDER", "ollama"),
            ("DISTILL_MODEL", "big:cloud"),
        ],
        "distill providers trust ollama-cloud",
    );
    // The flag wins over the environment.
    m.ok(
        &["read", "s1", "--provider", "ollama"],
        &[("DISTILL_PROVIDER", "unheard-of")],
    );

    // Unnamed, unlisted, untrusted.
    m.refused(&["read", "s1"], &[], "distill providers trust");
    m.refused(
        &["read", "s1", "--provider", "unheard-of"],
        &[],
        "distill providers add unheard-of --trusted",
    );
    m.ok(&["providers", "add", "other-cloud"], &[]);
    m.refused(
        &["read", "s1", "--provider", "other-cloud"],
        &[],
        "distill providers trust other-cloud",
    );

    // Trusted and remote: served, scanned on read.
    m.ok(&["providers", "trust", "other-cloud"], &[]);
    let out = m.ok(
        &["read", "s1", "--provider", "other-cloud", "--model", "any"],
        &[],
    );
    assert!(out.contains("rename the widget module"), "{out}");

    m.refused(
        &["read", "no-such", "--provider", "ollama"],
        &[],
        "no session",
    );
}

#[test]
fn the_read_log_lists_every_call_newest_first_by_reader() {
    let m = Machine::with_session();
    m.store_model("small", "8b");
    m.ok(
        &["read", "s1", "--provider", "ollama", "--model", "small:8b"],
        &[],
    );
    let _ = m.run(&["read", "s1", "--provider", "unheard-of"], &[]);
    let _ = m.run(&["read", "s1"], &[]);

    let out = m.ok(&["reads"], &[]);
    no_session_text(&out);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3, "{out}");
    assert!(
        lines[0].contains("no provider") && lines[0].contains("refused"),
        "{out}"
    );
    assert!(
        lines[1].contains("unheard-of") && lines[1].contains("refused"),
        "{out}"
    );
    assert!(
        lines[2].contains("ollama/small:8b")
            && lines[2].contains("claude-code/s1")
            && lines[2].contains("served 3 events"),
        "{out}"
    );

    let only: Value =
        serde_json::from_str(&m.ok(&["--json", "reads", "--reader", "ollama"], &[])).unwrap();
    let only = only.as_array().unwrap();
    assert_eq!(only.len(), 1, "{only:?}");
    assert_eq!(only[0]["provider"], "ollama");
    assert_eq!(only[0]["model"], "small:8b");
    assert_eq!(only[0]["session"], "claude-code/s1");
    assert_eq!(only[0]["result"], "served");
    assert!(only[0]["at"].is_string());

    let log = fs::read_to_string(m.home.join("log/reads.jsonl")).unwrap();
    no_session_text(&log);
}

#[test]
fn list_keys_pipes_into_structured_jsonl_read_and_preserves_legacy_text_and_json() {
    use std::io::Write;
    use std::process::Stdio;

    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    fs::create_dir_all(user.join("bin")).unwrap();
    let home = tmp.path().join("home");
    let claude = tmp.path().join("claude");
    fs::create_dir_all(claude.join("proj")).unwrap();
    let secret = format!("{}{}", "sk-ant-", "api03-9999999999abcdefghij1234567890");
    let email = "alice@example.com";
    fs::write(
        claude.join("proj/s1.jsonl"),
        format!(
            "{{\"type\":\"user\",\"cwd\":\"/work/app\",\"timestamp\":\"2026-11-10T10:00:00Z\",\"message\":{{\"role\":\"user\",\"content\":\"first session {secret} {email}\"}}}}\n\
             {{\"type\":\"assistant\",\"timestamp\":\"2026-11-10T10:00:05Z\",\"message\":{{\"role\":\"assistant\",\"model\":\"m\",\"content\":[{{\"type\":\"text\",\"text\":\"ok\"}}]}}}}\n"
        ),
    )
    .unwrap();
    fs::write(
        claude.join("proj/s2.jsonl"),
        [
            serde_json::json!({
                "type": "user",
                "cwd": "/Users/alice/app",
                "timestamp": "2026-11-10T11:00:00Z",
                "message": { "role": "user", "content": "second session in /Users/alice/app/src and /Users/alice/notes.txt" }
            })
            .to_string(),
            serde_json::json!({
                "type": "assistant",
                "timestamp": "2026-11-10T11:00:05Z",
                "message": {
                    "role": "assistant",
                    "model": "m",
                    "content": [{
                        "type": "tool_use",
                        "id": "t-read",
                        "name": "Read",
                        "input": {
                            "path": "/Users/alice/app/Cargo.toml",
                            "note": "/Users/alice/other/file.txt"
                        }
                    }]
                }
            })
            .to_string(),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let m = Machine {
        user,
        home,
        no_runtime: closed.to_string(),
        _tmp: tmp,
    };
    m.ok(&["init"], &[]);
    let config = format!(
        "[[harnesses]]\nkind = \"claude-code\"\nenabled = true\nroots = [\"{}\"]\n",
        claude.display()
    );
    fs::write(m.home.join("config.toml"), config).unwrap();
    m.ok(&["sweep"], &[]);
    m.ok(&["parse"], &[]);
    m.ok(&["scan"], &[]);

    // Legacy `distill --json read s2` keeps `{"text": "..."}` with notices.
    let legacy: Value =
        serde_json::from_str(&m.ok(&["--json", "read", "s2", "--provider", "ollama"], &[]))
            .unwrap();
    assert!(
        legacy["text"]
            .as_str()
            .unwrap()
            .starts_with("=== Archived session from DISTILL")
    );

    // `distill list --all --keys` prints one key per line, newest first.
    let keys_out = m.ok(&["list", "--provider", "ollama", "--all", "--keys"], &[]);
    let keys: Vec<&str> = keys_out.lines().collect();
    assert_eq!(keys, ["claude-code/s2", "claude-code/s1"]);

    // Pipe keys into `distill read --provider ollama --format jsonl --stdin`.
    let mut child = Command::new(env!("CARGO_BIN_EXE_distill"))
        .env("HOME", &m.user)
        .env("PATH", m.user.join("bin"))
        .env("OLLAMA_HOST", &m.no_runtime)
        .env_remove("OLLAMA_MODELS")
        .env_remove("DISTILL_HOME")
        .env_remove("DISTILL_PROVIDER")
        .env_remove("DISTILL_MODEL")
        .args([
            "--home",
            m.home.to_str().unwrap(),
            "read",
            "--provider",
            "ollama",
            "--format",
            "jsonl",
            "--stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(keys_out.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "jsonl stream failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.contains(&secret), "secret leaked:\n{stdout}");
    assert!(!stdout.contains("=== Archived session from DISTILL"));
    let records: Vec<Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["schema_version"], 1);
    assert_eq!(records[0]["session"], "claude-code/s2");
    assert_eq!(records[1]["session"], "claude-code/s1");
    assert!(
        records[1]["events"][0]["text"]
            .as_str()
            .unwrap()
            .contains("[secret:")
    );

    // Reject `--from` with multi-session `--stdin`, while allowing single-key `--stdin`.
    let mut multi_range = Command::new(env!("CARGO_BIN_EXE_distill"))
        .env("HOME", &m.user)
        .env("PATH", m.user.join("bin"))
        .env("OLLAMA_HOST", &m.no_runtime)
        .env_remove("OLLAMA_MODELS")
        .env_remove("DISTILL_HOME")
        .env_remove("DISTILL_PROVIDER")
        .env_remove("DISTILL_MODEL")
        .args([
            "--home",
            m.home.to_str().unwrap(),
            "read",
            "--provider",
            "ollama",
            "--format",
            "jsonl",
            "--stdin",
            "--from",
            "0",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    multi_range
        .stdin
        .take()
        .unwrap()
        .write_all(keys_out.as_bytes())
        .unwrap();
    let mr_out = multi_range.wait_with_output().unwrap();
    assert!(!mr_out.status.success());
    let mr_err = String::from_utf8_lossy(&mr_out.stderr);
    assert!(mr_err.contains("--from and --to"), "{mr_err}");

    let mut single_range = Command::new(env!("CARGO_BIN_EXE_distill"))
        .env("HOME", &m.user)
        .env("PATH", m.user.join("bin"))
        .env("OLLAMA_HOST", &m.no_runtime)
        .env_remove("OLLAMA_MODELS")
        .env_remove("DISTILL_HOME")
        .env_remove("DISTILL_PROVIDER")
        .env_remove("DISTILL_MODEL")
        .args([
            "--home",
            m.home.to_str().unwrap(),
            "read",
            "--provider",
            "ollama",
            "--format",
            "jsonl",
            "--stdin",
            "--from",
            "1",
            "--to",
            "1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    single_range
        .stdin
        .take()
        .unwrap()
        .write_all(b"claude-code/s1\n")
        .unwrap();
    let sr_out = single_range.wait_with_output().unwrap();
    assert!(
        sr_out.status.success(),
        "single-key stdin with range failed: {}",
        String::from_utf8_lossy(&sr_out.stderr)
    );
    let sr_rec: Value = serde_json::from_slice(&sr_out.stdout).unwrap();
    assert_eq!(sr_rec["events"].as_array().unwrap().len(), 1);
    assert_eq!(sr_rec["events"][0]["seq"], 1);

    // Untrusted provider on `distill list` is refused cleanly.
    let (ok, out, err) = m.run(
        &["list", "--provider", "unheard-of", "--all", "--keys"],
        &[],
    );
    assert!(!ok && out.is_empty() && err.contains("distill providers add unheard-of --trusted"));

    // Reject `--normalize-paths` and `--require-detail-scan` on `--format text`.
    let (ok_norm, _, bad_norm) = m.run(
        &[
            "read",
            "--provider",
            "ollama",
            "--normalize-paths",
            "claude-code/s1",
        ],
        &[],
    );
    assert!(
        !ok_norm && bad_norm.contains("--format jsonl"),
        "{bad_norm}"
    );
    let (ok_req, _, bad_req) = m.run(
        &[
            "read",
            "--provider",
            "ollama",
            "--require-detail-scan",
            "claude-code/s1",
        ],
        &[],
    );
    assert!(!ok_req && bad_req.contains("--format jsonl"), "{bad_req}");

    // Default `--placeholders secrets` leaves personal details as written while replacing secrets.
    let def_jsonl = m.ok(
        &[
            "read",
            "--provider",
            "ollama",
            "--format",
            "jsonl",
            "claude-code/s1",
        ],
        &[],
    );
    assert!(def_jsonl.contains(email), "{def_jsonl}");
    assert!(!def_jsonl.contains(&secret), "{def_jsonl}");

    // `--placeholders all --normalize-paths` replaces personal details and normalizes project path
    // on JSONL reads, and `--placeholders all` also works on `--format text`.
    let all_jsonl = m.ok(
        &[
            "read",
            "--provider",
            "ollama",
            "--format",
            "jsonl",
            "--placeholders",
            "all",
            "--normalize-paths",
            "claude-code/s1",
        ],
        &[],
    );
    let all_rec: Value = serde_json::from_str(all_jsonl.trim()).unwrap();
    assert_eq!(all_rec["facts"]["project"], "<project>");
    assert!(all_jsonl.contains("[secret:"), "{all_jsonl}");
    assert!(all_jsonl.contains("[detail: email #"), "{all_jsonl}");
    assert!(!all_jsonl.contains(email), "{all_jsonl}");
    assert!(!all_jsonl.contains("/work/app"), "{all_jsonl}");

    let all_text = m.ok(
        &[
            "read",
            "--provider",
            "ollama",
            "--placeholders",
            "all",
            "claude-code/s1",
        ],
        &[],
    );
    assert!(all_text.contains("[detail: email #"), "{all_text}");
    assert!(!all_text.contains(email), "{all_text}");
    assert!(!all_text.contains(&secret), "{all_text}");

    // `--require-detail-scan` refuses unscanned sessions on `read` and filters them out on `list`.
    let (ok_detail, _, req_err) = m.run(
        &[
            "read",
            "--provider",
            "ollama",
            "--format",
            "jsonl",
            "--require-detail-scan",
            "claude-code/s1",
        ],
        &[],
    );
    assert!(!ok_detail && req_err.contains("refused:"), "{req_err}");

    let req_keys = m.ok(
        &[
            "list",
            "--provider",
            "ollama",
            "--all",
            "--keys",
            "--require-detail-scan",
        ],
        &[],
    );
    assert!(req_keys.trim().is_empty(), "{req_keys}");

    // `--normalize-paths` rewrites `<project>` and `<home>` across facts, text, and tool input.
    let norm_jsonl = m.ok(
        &[
            "read",
            "--provider",
            "ollama",
            "--format",
            "jsonl",
            "--normalize-paths",
            "claude-code/s2",
        ],
        &[],
    );
    let norm_rec: Value = serde_json::from_str(norm_jsonl.trim()).unwrap();
    assert_eq!(norm_rec["facts"]["project"], "<project>");
    assert_eq!(
        norm_rec["events"][0]["text"],
        "second session in <project>/src and <home>/notes.txt"
    );
    assert_eq!(
        norm_rec["events"][1]["input"]["path"],
        "<project>/Cargo.toml"
    );
    assert_eq!(
        norm_rec["events"][1]["input"]["note"],
        "<home>/other/file.txt"
    );

    // Read log records placeholder mode `all`.
    let reads_log = fs::read_to_string(m.home.join("log/reads.jsonl")).unwrap();
    assert!(
        reads_log.contains("\"placeholders\":\"all\""),
        "{reads_log}"
    );
}

#[test]
fn list_top_level_and_read_with_children_stream_session_trees() {
    use std::io::Write;
    use std::process::Stdio;

    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    fs::create_dir_all(user.join("bin")).unwrap();
    let home = tmp.path().join("home");
    let claude = tmp.path().join("claude");
    fs::create_dir_all(claude.join("proj")).unwrap();

    let secret = format!("{}{}", "sk-ant-", "api03-tree111122223333444455556666");
    let email = "cli.tree@example.org";
    let root = format!(
        "{}\n",
        serde_json::json!({
            "type": "user",
            "cwd": "/work/tree",
            "timestamp": "2026-11-10T10:00:00Z",
            "message": { "role": "user", "content": format!("root task for {email}") }
        })
    );
    let sub1 = format!(
        "{}\n",
        serde_json::json!({
            "type": "user",
            "cwd": "/work/tree",
            "isSidechain": true,
            "sessionId": "root",
            "timestamp": "2026-11-10T10:01:00Z",
            "message": { "role": "user", "content": format!("child one token {secret}") }
        })
    );
    let sub2 = format!(
        "{}\n",
        serde_json::json!({
            "type": "user",
            "cwd": "/work/tree",
            "isSidechain": true,
            "sessionId": "sub1",
            "timestamp": "2026-11-10T10:02:00Z",
            "message": { "role": "user", "content": format!("nested child email {email}") }
        })
    );
    let orphan = format!(
        "{}\n",
        serde_json::json!({
            "type": "user",
            "cwd": "/work/tree",
            "isSidechain": true,
            "sessionId": "deleted-parent",
            "timestamp": "2026-11-10T10:03:00Z",
            "message": { "role": "user", "content": "orphan child stays visible" }
        })
    );
    fs::write(claude.join("proj/root.jsonl"), &root).unwrap();
    fs::write(claude.join("proj/sub1.jsonl"), &sub1).unwrap();
    fs::write(claude.join("proj/sub2.jsonl"), &sub2).unwrap();
    fs::write(claude.join("proj/orphan.jsonl"), &orphan).unwrap();

    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let m = Machine {
        user,
        home,
        no_runtime: closed.to_string(),
        _tmp: tmp,
    };
    m.ok(&["init"], &[]);
    let config = format!(
        "[[harnesses]]\nkind = \"claude-code\"\nenabled = true\nroots = [\"{}\"]\n",
        claude.display()
    );
    fs::write(m.home.join("config.toml"), config).unwrap();
    m.ok(&["sweep"], &[]);
    m.ok(&["parse"], &[]);
    m.ok(&["scan"], &[]);

    // Reject `--with-children` with `--format text` and with `--from`.
    let (ok_txt, _, err_txt) = m.run(
        &[
            "read",
            "--provider",
            "ollama",
            "--with-children",
            "claude-code/root",
        ],
        &[],
    );
    assert!(!ok_txt && err_txt.contains("--format jsonl"), "{err_txt}");

    let (ok_range, _, err_range) = m.run(
        &[
            "read",
            "--provider",
            "ollama",
            "--format",
            "jsonl",
            "--with-children",
            "--from",
            "0",
            "claude-code/root",
        ],
        &[],
    );
    assert!(
        !ok_range && err_range.contains("--with-children"),
        "{err_range}"
    );

    // `distill list --top-level --keys` returns only top-level sessions (root + orphan).
    let keys_out = m.ok(
        &[
            "list",
            "--provider",
            "ollama",
            "--top-level",
            "--all",
            "--keys",
        ],
        &[],
    );
    let keys: Vec<&str> = keys_out.lines().collect();
    assert_eq!(keys, ["claude-code/orphan", "claude-code/root"]);

    // Pipe `--top-level --keys` into `distill read --format jsonl --stdin --with-children --placeholders all`.
    let mut child = Command::new(env!("CARGO_BIN_EXE_distill"))
        .env("HOME", &m.user)
        .env("PATH", m.user.join("bin"))
        .env("OLLAMA_HOST", &m.no_runtime)
        .env_remove("OLLAMA_MODELS")
        .env_remove("DISTILL_HOME")
        .env_remove("DISTILL_PROVIDER")
        .env_remove("DISTILL_MODEL")
        .args([
            "--home",
            m.home.to_str().unwrap(),
            "read",
            "--provider",
            "ollama",
            "--format",
            "jsonl",
            "--stdin",
            "--with-children",
            "--placeholders",
            "all",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(keys_out.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "tree stream failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.contains(&secret), "{stdout}");
    assert!(!stdout.contains(email), "{stdout}");
    let records: Vec<Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["session"], "claude-code/orphan");
    assert_eq!(records[0]["children"].as_array().unwrap().len(), 0);
    assert_eq!(records[1]["session"], "claude-code/root");
    assert_eq!(records[1]["facts"]["child_count"], 2);
    let children = records[1]["children"].as_array().unwrap();
    let child_keys: Vec<&str> = children
        .iter()
        .map(|c| c["session"].as_str().unwrap())
        .collect();
    assert_eq!(child_keys, ["claude-code/sub1", "claude-code/sub2"]);
    assert!(
        children[0]["events"][0]["text"]
            .as_str()
            .unwrap()
            .contains("[secret:")
    );
    assert!(
        children[1]["events"][0]["text"]
            .as_str()
            .unwrap()
            .contains("[detail: email #")
    );
}
