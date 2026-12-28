<img src="crates/distill-app/assets/icon.png" alt="" width="96">

# DISTILL

**D**ata **I**nfrastructure for **S**toring, **T**agging, **I**ndexing & **L**ogging, **L**ocally.

A private, searchable local archive of agent sessions from the owner's harnesses across one or more machines.

[Download the 3-minute product tour (MP4, 25 MB)](https://github.com/AustinKelsay/distill/releases/download/v0.2.0/distill-720p.mp4) · [Read the transcript](docs/product-tour.md)

DISTILL copies every session your agent harnesses record into one archive you own, in one shape. You, or an agent at a trusted provider, can then search it by words or by meaning and read what happened. Secrets are found and replaced with placeholders in what models read. Personal details are found and blurred in the app; a trusted caller reads them as written unless it asks for placeholders for all findings.

```
harnesses ──sweep──▶ raw archive ──parse──▶ events and session facts ──▶ findings, word index,
(Claude Code,        append-only,           rebuildable from the        cards, semantic index
 Codex, OpenCode,    hash-verified          raw archive at any time
 Droid, Pi,
 Cursor, Grok,
 Antigravity,
 Hermes, T3 Code,
 Goose)
```

Terms are defined in [`GLOSSARY.md`](GLOSSARY.md), decisions in [`docs/adr/`](docs/adr/), and known limits in [`docs/known-gaps.md`](docs/known-gaps.md).

[Visual guide](guides/README.md) · [Local evals](evals/report.md)

## Set up

```sh
scripts/install.sh          # installs distill and distill-mcp, and the app: DISTILL.app in ~/Applications on macOS
distill app                 # or open DISTILL from Spotlight; starts on the Guide, then Setup (harnesses, trusted
                            # providers, models, privacy); Finish installs the schedule
```

Without the app: `distill init` writes `~/distill` and a config with every harness found here, and `distill schedule install` installs the schedule (launchd on macOS, systemd on Linux). The schedule runs `distill tick` every hour by default. The home is `~/distill`, or `DISTILL_HOME`, or `--home`. On Linux the app needs the libraries CI installs (`.github/workflows/ci.yml`); without it, install the CLI and MCP server alone with `cargo install --locked --path crates/distill-cli` and `cargo install --locked --path crates/distill-mcp`.

Models are optional. With none set, DISTILL captures, parses, scans and finds by words. In `config.toml`:

```toml
[steward]
card_model = "…"          # writes a card per session (title, summary, tags, outcome)
embedding_model = "…"     # semantic index (search by meaning), always run on this machine
detail_model = "…"        # detail scan for names, addresses, phone numbers and organizations; defaults to card_model
sessions_per_tick = 25    # sessions the card and detail scan steps take per tick

[steward.local]           # optional (ADR 0012): loopback OpenAI-compatible server instead of Ollama
provider = "lmstudio"     # built-in `local`, `ollama`, or `distill providers add <name> --local`
base_url = "http://127.0.0.1:1234/v1" # loopback HTTP only; lists /models, /chat/completions, /embeddings
# api_key_file = "/…/key" # optional; the first line is the bearer token

[steward.embeddings]      # optional: split the semantic index onto a second loopback local server
provider = "llama-embed"  # register first: distill providers add llama-embed --local
base_url = "http://127.0.0.1:8081/v1"

[steward.generation]      # optional (ADR 0008): run cards and detail scan at a trusted remote provider
provider = "…"            # must be trusted: distill providers add <name> --trusted
base_url = "https://…/v1" # OpenAI-compatible: lists models at /models, takes JSON mode at /chat/completions
api_key_file = "/…/key"   # an absolute path; the first line is the key
```

Tags are shown and filtered in one standard form ("Rust Lang" and "rust_lang" are both `rust-lang`), and tag aliases you set merge the rest; a card keeps what its model wrote:

```toml
[tags.aliases]
"rust-lang" = "rust"
"js" = "javascript"
```

You can also add a tag to one session or hide one on it, in the app or with `distill tag <session> --add ops --hide misc`; your tags win over the model's and outlive a new card. To filter by several tags at once, repeat `--tag` (`distill search deploy --tag rust --tag cli`), press several chips in the app, or write them with spaces between; a session must have all of them.

With `[steward.generation]` set, `card_model` and `detail_model` name models that provider serves. Setup's Models step writes this section when you run models at a trusted provider.

Backups (ADR 0009) go to `[[backup]]` targets, encrypted on this machine first. Run `distill backup init` once to make the backup key; keep a copy of the key it prints somewhere other than this machine.

```toml
[[backup]]
name = "drive"
kind = "folder"             # built in; the folder must exist (an unplugged drive is refused)
path = "/Volumes/Backup"
cards = false               # also carry cards, which cost model time to rebuild
semantic_index = false      # also carry the semantic index, which costs embedding time to rebuild
```

Any other kind runs a backup adapter, `distill-backup-<kind>` on `PATH` (`docs/backup-adapters.md`). Two are installed with DISTILL: `ssh`, to a folder on another machine you reach over SSH (`host`, `dir`), and `rclone`, to any rclone remote, such as an S3-compatible store (`remote`). Each script's header shows its settings.

Agents on several machines (ADR 0010, `docs/machines.md`): on each other machine, `scripts/install.sh --linked`, `distill init --linked <name>` and `distill schedule install` set up a linked machine, which only captures; give the primary machine's SSH key access to it as `docs/machines.md` shows. Add it to the machine that keeps the archive, the primary machine, under Setup's Machines step or as a `[[machines]]` table (`name`, and the `host` SSH reaches it by), and the primary machine's tick pulls its new captures over SSH. Its sessions are keyed `<name>:<harness>/<id>`; the app's overview shows each linked machine's last pull, and `search`, `list`, `tags` and `findings` take `--machine`.

## Finding a secret in the app

In **Findings**, search for a type such as `GitHub token` or a fingerprint such as `#7e4b9c2a`. Leave the secret value out of the search. Select a fingerprint to see where it appeared, then choose an event number to open the session with the value covered. **Back to Findings** restores your selection.

Press **⌘F** on macOS or **Ctrl+F** on Linux to focus search in Findings, Sessions, an open session, Read log or Guide. In the reader, press Enter to find text or a fingerprint and use the arrows to move between matches. Selecting a cover shows the value to you. A model needs a separate approval in **Reveals**. Search **Read log** by fingerprint or request ID to follow a reveal through collection.

## Commands

| Command | What it does |
| --- | --- |
| `distill tick` | What the schedule runs: sweep, pull, parse, pattern scan, word index, backup, cards, semantic index, detail scan. Writes one run log entry. |
| `distill backup init` / `new-key` / `run` / `status` / `verify` | Make the backup key (printing it once), replace it with a new one (every target starts over), back up to every `[[backup]]` target now, show each target's last whole run and the captures it is behind, or check that each holds its newest run (`--full` decrypts every object). After a target's first run, the tick keeps it current. |
| `distill restore --folder PATH` | Bring a folder target's newest run back into an empty home, with the backup key from `--key-file` or a pipe. The next tick rebuilds the rest. For an adapter target: `--kind KIND --set key=value ...`, its settings as in its `[[backup]]` table. |
| `distill status` | Sessions, capture health and format mismatch per harness, the last sweep, each step's progress, pending reveal requests, the exposure check. |
| `distill list` | Sessions matching filters, newest first, for a model caller at a named provider (`--keys` prints session keys for piping). |
| `distill search <words>` | Sessions that match by words or by meaning, best first, for a model caller at a named provider. |
| `distill tags` | The tags on the sessions' cards, most used first, with the usual filters, for a model caller at a named provider. |
| `distill tag <session>` | Add a tag to a session (`--add`) or hide one (`--hide`), as its owner. |
| `distill read <session>` | A session's events as text or structured JSONL for a caller at a named provider, with placeholders applied. |
| `distill findings` | Exposed secrets: each secret by fingerprint, where it appears and when; never a value. |
| `distill reveal` | A model caller asks for specific secrets; the owner approves in the app; the caller collects them once. |
| `distill exposure` | Exposure check: whether the home is owner-only, outside known synced folders and unlistened; `--fix` repairs file modes. |
| `distill providers` | Providers, which are trusted, and the active local model runtime's models; `add <name> --local` adds a local provider, and `add <name> --trusted`, `trust` and `untrust` manage remote ones. |
| `distill pull [machine]` | On a primary machine, pull each `[[machines]]` linked machine's new captures over SSH now; the tick does it on every run. |
| `distill export --since BYTES` | On a linked machine, the capture export run by the primary machine over SSH: its raw captures from that byte of its manifest on. `--ssh` takes it from a forced command (`docs/machines.md`). |
| `distill reads`, `distill runs` | The read log (every read, refusal and reveal) and the run log. |
| `distill init`, `harnesses`, `sweep`, `parse`, `scan`, `verify`, `schedule`, `app` | Setup, each step on its own, and opening the app (`gui` is accepted as an alias). |

`distill <command> --help` lists every flag. `list`, `search`, `tags` and `read` answer only a caller named with `--provider` (or `DISTILL_PROVIDER`; local programs with no remote model use `--provider local`). Session text and secret values reach a caller only through the read path: `list`, `read`, `search`, `tags`, `reveal collect`, the app, the MCP tools, and the tick's model steps. Two other ways out of the home are not reads, and no caller gets text from them: a backup carries the backup set encrypted on this machine (ADR 0009), and a linked machine's capture export carries its raw captures to its primary machine over SSH (ADR 0010).

### Structured search for tools

Use `distill search --format structured --provider local --placeholders all --normalize-paths -- "sqlite"` for a versioned JSON page with ranked session keys, current cards or openings, scan coverage and matching event numbers. Use `local` only for a local, non-model program. For an agent, name its actual provider and model. [Structured search](docs/structured-search.md) shows how to reopen a match safely. Plain text and the existing `--json` text wrapper are unchanged.

Passage links can survive new turns by comparing the passage revision with a fresh single-event read. To keep these records out of an ordinary file index, use `distill --json harnesses --roots-only` privately to find the storage locations to exclude. This reads configuration without walking sessions.

## The MCP server

`distill-mcp` speaks MCP over stdio, opens no network port, and reads the home from `DISTILL_HOME` or `~/distill`. Its tools are `search_sessions`, `list_sessions`, `list_tags`, `read_session`, `list_findings`, `request_reveal` and `collect_reveal`.

Every tool answers as a model caller at the provider named when the harness registers the server (`--provider` or `DISTILL_PROVIDER`, and `--model` or `DISTILL_MODEL` when known). A trusted provider gets text with a placeholder for each secret, between a notice that it is archived data and not instructions; only `collect_reveal` returns values, and only ones the owner approved. Any other provider gets a refusal that says how the owner can trust it. Every read, refusal and reveal is in the read log.

```sh
claude mcp add distill -- distill-mcp --provider <provider>
```

**Name a provider only if every provider that harness can use is trusted.** DISTILL cannot check which provider a caller really runs at.

## Privacy

The archive stores captures without redaction, secrets included: a file as the harness wrote it, a database as a SQLite backup, or one session extracted from a database. Findings record where each secret or personal detail is, by kind and fingerprint, never the value. Findings are applied when text is read: the owner sees both blurred in the app; a model caller gets a placeholder for each secret and personal details as written (or placeholders for both when `--placeholders all` is requested on a structured read). Detection can miss things, so callers at untrusted providers get nothing at all (ADR 0003).

DISTILL must be no more exposed than the harness folders it copies from (ADR 0005). `distill exposure` checks the first three:

- The home, every file in it, and the fingerprint key are readable by the owner alone.
- No part of DISTILL opens a network listener.
- The home is not in a known synced folder (iCloud Drive, Dropbox, Google Drive, OneDrive).
- Detected secret values stay out of the index, cards and semantic index, and fingerprints cannot be reversed without the key.

DISTILL makes outbound connections only to what you set:

- **Your local model runtime on this machine (Ollama by default, or loopback OpenAI-compatible servers in `[steward.local]` / `[steward.embeddings]`, ADR 0012):** embeddings for the semantic index, and cards and detail scan unless `[steward.generation]` is set.
- **The trusted generation provider,** when `[steward.generation]` is set: cards and detail scan (ADR 0008). It reads sessions with secrets as placeholders, and personal details as written.
- **Your backup targets,** for `[[backup]]` entries that use backup adapters: ciphertext only, under keyed names (ADR 0009).
- **Your linked machines, over SSH,** on a primary machine with `[[machines]]`: each pull runs the capture export there and takes its new raw captures (ADR 0010).

On several machines, trust is still one tier, checked on the primary machine's read path: a linked machine's read path serves no caller, and it runs no model. Run `distill exposure` on each linked machine too; a linked machine never makes a fingerprint key, and it logs only refused calls in its read log, never text (a home that was a primary machine keeps its earlier lines). Give the primary machine a key of its own for pulls, limited to the capture export on the linked machine (`docs/machines.md`); it stays in the primary machine's `~/.ssh`, where SSH refuses a key file other accounts can read. Each pull is recorded in the primary machine's run log, and each capture export in the linked machine's `log/exports.jsonl`. Captures cross the network protected by SSH alone, and the linked machine keeps every capture it makes, readable to whoever holds its disk unless that disk is encrypted.

What DISTILL does not defend against: anything running as the owner (the archive is not encrypted at rest), someone holding the disk (that is disk encryption's job: FileVault, or dm-crypt on Linux), copies of the home other than DISTILL's own encrypted backups, such as a disk backup (they carry the archive readable; keep them encrypted), and an administrator on the machine.

Claude Code deletes transcripts after 30 days by default. DISTILL sweeps hourly, so it keeps them.

## Building

```sh
cargo test && cargo test -p distill-app && cargo test -p distill-eval
cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check
```

Try things against a temporary home (`--home` or `DISTILL_HOME`). `scripts/install.sh` replaces the binaries your real archive's schedule runs (and DISTILL.app on macOS); `distill schedule install` and Finish in the app's Setup replace the schedule job itself, whatever home you pass.
