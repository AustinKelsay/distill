# DISTILL

A private, searchable local **Archive** of **Sessions** from the **Owner**'s **Harnesses** across one or more **Machines**. It exists so that distilling, training, and analysis can start later from a search, without any **Session** being lost or leaked first.

## Language

### Core

**Owner**:
The person whose **Sessions** these are, and the only one who approves anything.
_Avoid_: User, human, admin

**Home**:
The local folder on a **Machine** holding DISTILL's configuration, keys, logs, **Raw archive**, and derived data.
_Avoid_: Data dir, root, vault

**Archive**:
The complete, searchable collection of captured **Sessions** and everything DISTILL derives from them.
_Avoid_: Store, database, history

**Raw archive**:
The append-only store of exact **Captures** from which everything else in the **Archive** can be rebuilt.
_Avoid_: Raw, store, vault

**App**:
The desktop application where the **Owner** sets up DISTILL, searches and reads **Sessions**, inspects **Findings**, and approves **Reveals**.
_Avoid_: Window, GUI, UI

### Capture & Parsing

**Harness**:
An agent program that records **Sessions**, such as Claude Code or Codex.
_Avoid_: Source, tool, agent app

**Sweep**:
Copying new and changed **Harness** files and database sessions into the **Raw archive**.
_Avoid_: Ingest, collect, sync

**Capture**:
An exact copy of one **Harness** file at one moment, or one **Session** extracted from a **Harness**'s database.
_Avoid_: Snapshot, blob, backup

**Capture hash**:
The content hash identifying a **Capture** in the **Raw archive**.
_Avoid_: Fingerprint, checksum

**Parse**:
Turning **Captures** in the **Raw archive** into **Events** and **Session facts**.
_Avoid_: Normalize, import

**Session**:
One recorded stretch of work between the **Owner** and an agent in a **Harness**.
_Avoid_: Conversation, thread, chat, transcript

**Session key**:
The unique address of a **Session** in the **Archive**: its **Harness** and harness ID, prefixed with its **Machine** for a **Linked machine**.
_Avoid_: Session ID

**Session facts**:
Structured properties extracted for a **Session** outside its **Events**: **Harness**, **Machine**, models, **Project**, branch, times, tree links, and counts.
_Avoid_: Metadata, meta

**Event**:
One step of a **Session** in DISTILL's common shape: a system instruction, a message, reasoning, a tool call, or a tool result.
_Avoid_: Record, turn, entry

**Turn**:
One message sent by the **Owner** in a **Session**.
_Avoid_: Event, round

**Project**:
The folder a **Session** worked in.
_Avoid_: Repo, workspace, cwd

**Mirror**:
A **Session** that repeats another **Session** already in the **Archive** because one **Harness** ran another.
_Avoid_: Duplicate, copy

**Top-level session**:
A **Session** started directly by the **Owner**, with no parent **Session** in the **Archive**.
_Avoid_: Root session

**Child session**:
A **Session** started by another **Session**, such as a subagent or delegated task.
_Avoid_: Subagent session, sub-session

**Started from**:
The **Top-level session** at the top of a **Child session**'s parent chain.
_Avoid_: Root, thread, origin

**Format mismatch**:
A **Harness** changing how it records **Sessions** so its **Captures** or some of their records no longer parse into **Events**.
_Avoid_: Format drift, schema drift, parser error

### Organization

**Card**:
A short model-written description of a **Session**: title, summary, **Tags**, and **Outcome**.
_Avoid_: Summary, digest, annotation

**Outcome**:
How a **Session** ended according to its **Card**: done, partly done, failed, or unknown.
_Avoid_: Status, result

**Tag**:
A short topic attached to a **Session**, combining the topics on its **Card** with **Tag aliases** and any tags the **Owner** added or hid.
_Avoid_: Label, keyword, category

**Tag alias**:
A rule that maps one **Tag** spelling to another so matching topics show and filter as one.
_Avoid_: Synonym, redirect

**Invalidated card**:
A **Card** whose **Session** has changed since it was written; it is hidden until rewritten.
_Avoid_: Outdated card, expired card

**Stale card**:
A **Card** written with an older prompt or model while its **Session** is unchanged; it is still shown and rewritten when no **Session** is waiting for a **Card**.
_Avoid_: Old card, outdated card

**Index**:
The rebuildable search layer over **Events** and **Cards**, made of the **Word index** and the **Semantic index**.
_Avoid_: Database, cache

**Word index**:
The exact keyword search index built over **Events** and **Cards** without calling a model.
_Avoid_: Keyword index, full-text index

**Semantic index**:
The meaning-based search index built from local embeddings of what the **Owner** wrote and each **Card** summary.
_Avoid_: Vectors, vector index

**Steward**:
The scheduled background work that tends the **Archive** without being asked.
_Avoid_: Agent, daemon, worker

**Tick**:
One full pass of the **Steward**'s steps, from **Sweep** through the last model step.
_Avoid_: Job, cycle

**Run log**:
The record of every **Tick** and standalone step run, including what it skipped or failed.
_Avoid_: Activity, history

**Schedule**:
The OS-managed periodic trigger that runs a **Tick** on a fixed interval.
_Avoid_: Timer, cron

### Privacy

**Provider**:
Whoever runs a model: a local runtime on this **Machine** or a remote hosted service.
_Avoid_: Vendor, backend, harness, AI service

**Local provider**:
A **Provider** that runs on this **Machine** — a local model runtime or a local program reading the **Archive**.

**Trusted provider**:
A **Provider** whose models or local programs may read **Session** text. **Local providers** always are; a remote **Provider** is once the **Owner** marks it trusted.
_Avoid_: Private provider, allowed provider, designated provider, trusted AI

**Caller**:
Whoever asks DISTILL for **Session** text: the **Owner**, a model or local program at a named **Provider**, or DISTILL itself for work that uses no model.
_Avoid_: Reader, client, consumer

**Read path**:
The single enforced path through which **Session** text reaches a **Caller**; it checks trust, applies **Placeholders**, and writes the **Read log**.
_Avoid_: API, accessor, gate

**Read log**:
The hash-chained record of every read, refusal, and **Reveal** step, showing which **Caller** asked for which **Sessions** and when.
_Avoid_: Audit trail, audit log, activity

**Structured read**:
A read on the **Read path** returning versioned, machine-readable JSONL records of **Session facts**, **Cards**, and **Events** for downstream analysis or training.
_Avoid_: Export, dump, dataset

**Detector**:
The rule-based engine that examines text and locates sensitive values without modifying stored **Sessions**.
_Avoid_: Redactor, scrubber

**Scan**:
Inspecting **Sessions** to record **Findings**: a required **Pattern scan** using the **Detector**, and an optional **Detail scan** using a model for nuanced **Personal details**.
_Avoid_: Scrub, redact

**Finding**:
A recorded location of sensitive text in a **Session** or **Card**: where it is, what kind it is, and its **Fingerprint**, never the value itself.
_Avoid_: Mark, redaction, hit, detection

**Secret**:
A **Finding** that is a credential: a key, token, or password.
_Avoid_: Credential, key

**Personal detail**:
A **Finding** that identifies a person or their systems: a name, email address, phone number, postal address, hostname, organization, or custom personal term.
_Avoid_: PII, personal info

**Fingerprint**:
A short, keyed one-way identifier for a **Finding**'s value that matches everywhere that value appears without revealing it.
_Avoid_: Hash, ID, token

**Placeholder**:
The stand-in token a **Caller** receives on the **Read path** in place of a **Secret** — or also a **Personal detail**, depending on **Placeholder mode** — carrying the **Finding**'s kind and **Fingerprint**.
_Avoid_: Mask, redaction

**Placeholder mode**:
Whether the **Read path** replaces only **Secrets** or both **Secrets** and **Personal details** with **Placeholders**.
_Avoid_: Placeholder level, redaction level

**Path normalization**:
An optional **Read path** transform on **Structured reads** that rewrites a **Session**'s **Project** root and the **Owner**'s OS home prefix to portable tokens without changing stored files.
_Avoid_: Path scrubbing, path masking

**Blur**:
Visually obscuring a **Finding** on screen in the **App** until the **Owner** clicks it.
_Avoid_: Mask, cover, redact

**Reveal**:
Releasing a **Secret**'s real value to a trusted model **Caller**, once, after the **Owner** approves that request in the **App**; clicking a **Blur** is not a **Reveal**.
_Avoid_: Unmask, unredact

**Exposed secrets**:
The **Secrets** found across the **Archive**, grouped by **Fingerprint**, so the **Owner** knows which credentials to rotate.
_Avoid_: Rotation list, secret list

**Exposure check**:
The check verifying that a **Home** is no more exposed than the **Harness** folders it copies from: owner-only files and keys, outside synced folders, and no network listener.
_Avoid_: Security audit, health check

### Backups

**Backup**:
An encrypted copy of the **Backup set** at a **Backup target**, encrypted locally with the **Backup key**; not a read, and no **Caller** gets text from it.
_Avoid_: Snapshot, export, sync

**Backup set**:
Everything in a **Home** that a **Backup** carries: all irreplaceable data, plus optionally **Cards** and the **Semantic index**.

**Backup target**:
One configured destination holding a **Backup** as ciphertext under keyed object names, such as a folder, another machine, or an object store.
_Avoid_: Store, remote, destination, backup folder

**Backup adapter**:
An external helper that moves opaque encrypted objects to and from one kind of **Backup target** without ever seeing the **Backup key**.
_Avoid_: Plug-in, driver, backend

**Backup key**:
The secret key that encrypts and names a **Home**'s **Backups**, kept separate from the fingerprint key and never seen by any **Backup target**.
_Avoid_: Recovery key, recovery phrase, password

**Backup log**:
The record of each **Backup** run per **Backup target**: when it ran, what was sent, and what failed.
_Avoid_: Backup history

**Restore**:
Rebuilding a **Home** from a **Backup** using its **Backup key**, into an empty **Home** only.
_Avoid_: Recover, import

### Machines

**Machine**:
One computer where the **Owner** runs **Harnesses**, given a permanent short name by the **Owner**.
_Avoid_: Host, device, node

**Primary machine**:
The **Machine** that holds the full **Archive**, **Index**, **Cards**, and **Read path**, and pulls **Captures** from any **Linked machines**.
_Avoid_: Hub, server, primary, master

**Linked machine**:
A capture-only **Machine** that sweeps its **Harnesses** into its own **Raw archive** for the **Primary machine** to **Pull** over SSH; it runs no models and serves no **Callers**.
_Avoid_: Spoke, client, agent, satellite

**Pull**:
The **Primary machine** fetching a **Linked machine**'s new **Captures** over SSH into that **Machine**'s **Raw archive** on the **Primary machine**.
_Avoid_: Sync, push

**Capture export**:
A **Linked machine**'s half of a **Pull**: its raw **Captures** sent as-is over SSH to its **Primary machine**; not a read, and no **Caller** gets text from it.
_Avoid_: Sync, push, dataset export

**Export log**:
The record on a **Linked machine** of every **Capture export** sent to its **Primary machine**.
_Avoid_: Transfer log
