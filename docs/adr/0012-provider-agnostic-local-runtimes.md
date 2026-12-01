# Provider-agnostic local runtimes and trust rules

DISTILL previously treated "local" and "Ollama" as synonyms across the trust model, the **Steward**, the **Semantic index**, the **Read log**, the **CLI**, the **MCP server**, and the **App**:

- `trust.rs` built in `ollama` as the sole `local` provider and ignored every other `kind = "local"` entry in `[[providers]]`.
- ADR 0008 allowed **Cards** and the personal-detail pass to use a remote HTTPS OpenAI-compatible provider (`[steward.generation]`), while leaving embeddings and local generation hardcoded to Ollama.
- ADR 0011 instructed local-only structured-read programs with no model to pass `--provider ollama` as a stand-in for "local".
- "What left this machine" counted only `ollama` (plus the **Owner** and DISTILL itself) as staying on this machine.

That forced an **Owner** who runs `llama-server`, LM Studio, `mlx-lm`, `vllm`, or another local OpenAI-compatible server to install Ollama just for embeddings or local generation, and forced local scripts to impersonate Ollama in the **Read log**.

This ADR amends ADRs 0003, 0008, and 0011 to decouple local execution and trust from Ollama, while preserving Ollama's zero-config default and its on-disk cloud-forwarding guard.

## Trust: built-in `local`, owner-declared local providers, and quiet Ollama

1. **Built-in `local` provider (amends ADR 0011):** DISTILL builds in a `local` provider (`kind = "local"`, always trusted on this machine). Local programs with no remote model—such as a script streaming `distill read --format jsonl`—name `--provider local` instead of pretending to be `ollama`. `local` cannot be untrusted or redefined as remote.
2. **Owner-declared local providers (amends ADR 0003's implementation):** `[[providers]]` may list additional `kind = "local"` providers (for example `lmstudio`, `llama-server`, `mlx-lm`, or `vllm`, added via `distill providers add <name> --local`). Consistent with ADR 0003 and `GLOSSARY.md`, every **Local provider** is trusted on this machine and cannot be marked untrusted while listed as local.
3. **Built-in `ollama` and `ollama-cloud` stay enforced, quiet when absent:** Ollama uniquely multiplexes local weights and cloud-forwarded models (`:cloud` tags and `remote_host` manifests) behind one localhost port. Whenever any **Reader** names `ollama`, DISTILL always checks `~/.ollama/models` (or `$OLLAMA_MODELS`) on disk and routes any model whose weights cannot be verified locally to `ollama-cloud` (remote, untrusted until the **Owner** marks it trusted). That enforcement never turns off, even when another local runtime is configured. However, `distill providers` and Setup in the **App** only display `ollama` and `ollama-cloud` when Ollama is installed on this machine, is active as the configured or default local runtime, or is explicitly listed in `config.toml`.

## Loopback OpenAI-compatible runtimes and security boundary

A non-Ollama local model server is reached through the OpenAI-compatible HTTP API (`/v1/models`, `/v1/chat/completions` in JSON mode, and `/v1/embeddings`):

- **Loopback only for plaintext HTTP:** Plaintext `http://` is accepted **only** for loopback addresses (`127.0.0.1`, `[::1]`, `localhost`) configured explicitly by the **Owner** in `config.toml`. Non-loopback `http://` URLs are rejected; remote providers still require `https://` with redirects disabled and explicit remote trust (ADR 0008).
- **No auto-discovery:** DISTILL never scans localhost ports. Unlike Ollama's model store, DISTILL cannot inspect weights on disk for an arbitrary OpenAI-compatible server (which could be a local proxy forwarding to a remote API), so pointing DISTILL at a loopback OpenAI-compatible server is an explicit **Owner** configuration decision.
- **Optional bearer credential:** `api_key_file` is optional for loopback OpenAI-compatible runtimes (omitted for servers that need no auth; read from the file's first line when set).
- **Embeddings stay on this machine (amends ADR 0008):** Both the **Semantic index** build and query-time semantic search run strictly against a local runtime—either Ollama or a configured loopback OpenAI-compatible server. Remote HTTPS providers in `[steward.generation]` still never handle embeddings, and search queries never leave this machine.

## Config shape (`config.toml`)

Two optional tables under `[steward]` configure local runtimes without breaking existing configs:

- **`[steward.local]`** sets the default local runtime for local generation (when `[steward.generation]` is unset) and for the **Semantic index** (when `[steward.embeddings]` is unset).
- **`[steward.embeddings]`** optionally overrides only the **Semantic index** runtime (both the tick step and query-time semantic search) when the **Owner** splits generation and embeddings across two local servers.

Each table has the shape:

- `provider`: name of a **Local provider**—built-in `"local"`, built-in `"ollama"`, or a `kind = "local"` entry in `[[providers]]`. Naming a remote or unlisted provider is rejected so a remote provider cannot be misclassified as local.
- `base_url` (optional for `ollama`, required for every other provider): loopback `http://` base URL including the version path (e.g. `http://127.0.0.1:1234/v1` or `http://127.0.0.1:8080/v1`).
- `api_key_file` (optional): path to a file whose first line is the bearer token.

When `[steward.local]` is omitted, DISTILL defaults to Ollama on this machine as before. When `[steward.generation]` is set, **Cards** and the personal-detail pass continue to use that trusted remote HTTPS provider while the **Semantic index** uses `[steward.embeddings]`, else `[steward.local]`, else Ollama.

## Read-log accounting

In `log/reads.jsonl` and `distill status` ("what left this machine"):

- Reads by the **Owner**, DISTILL itself, and any **Local provider** known to `Trust` (built-in `local`, built-in `ollama` when served from weights on this machine, and every owner-declared `kind = "local"` provider) count as staying on this machine.
- Reads by `ollama-cloud` (directly or via `via: "ollama-cloud"` / legacy fallback) and any remote provider count as leaving this machine.
- `readlog::append` continues recording `via` for `ollama` readers using Ollama's on-disk check even when the **Steward** uses another local runtime.

## Consequences

- Existing homes with Ollama need zero config changes.
- Owners using `llama-server`, LM Studio, `mlx-lm`, or `vllm` can run **Cards**, the personal-detail pass, and the **Semantic index** without installing Ollama, and Ollama stays out of `distill providers` and Setup when absent.
- Local structured-read scripts (ADR 0011) read as `--provider local` instead of masquerading as `ollama`.
- No new glossary term is introduced: **Provider**, **Local provider**, **Trusted provider**, and **Reader** in `GLOSSARY.md` cover this directly (to be reconciled with Cluster 4 of the glossary refinement if phrasing shifts).
- `AGENTS.md` and `docs/known-gaps.md` update as the implementation sub-issues (#232–#235) ship.
