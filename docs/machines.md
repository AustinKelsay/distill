# Several machines: one primary machine, its linked machines

A **primary machine** holds the full archive, the index, the cards and the read path. A **linked machine** only captures, and the primary machine pulls its new captures over SSH (ADR 0010). Neither side opens a listener, and the linked machine never holds a credential for the primary machine.

## A linked machine

On each other machine that runs agents:

```sh
scripts/install.sh --linked         # `distill` alone: no app, no MCP server (`--spoke` also accepted)
distill init --linked nas           # this machine's name: lowercase letters, digits and -, not primary/hub
distill schedule install            # its schedule only sweeps
```

The linked machine's sessions are keyed `nas:<harness>/<id>` on the primary machine. A machine keeps its name.

## The primary machine

In the primary machine's `config.toml`, one table per linked machine:

```toml
[[machines]]
name = "nas"            # the name in the linked machine's [linked] table
host = "me@nas"         # what `ssh` reaches it by: a host, user@host, or a Host in ~/.ssh/config
# command = "/home/me/.cargo/bin/distill"   # when `distill` isn't on the PATH SSH gives it
```

Or add it in the app, under Setup's Machines step, with its name and SSH host. There, Check connects as a pull starts and reads only the capture export's header: it says whether the linked machine answers as that name and has captures to pull, and takes nothing. It hangs up on the capture export, which the linked machine logs, usually as cut short. Then it asks the linked machine to run `printf distill-unlimited`: a key limited to the capture export (below) is refused, and Check says its key runs only the capture export; a key that runs it can run any command on the linked machine, and Check fails until it is limited.

Each tick then runs `ssh <host> distill export --since <bytes>` for each machine, after the sweep, and the parse step turns what came into sessions. `<bytes>` is the length of the primary machine's copy of that linked machine's manifest, so the copy is its own cursor: a restored or rebuilt primary machine goes on from where its copy ends. `distill pull` (or `distill pull nas`) runs it at once. The primary machine refuses a machine that names itself otherwise, or whose archive is not the one it has a copy of.

SSH runs with `BatchMode`, so it never asks for a password: the primary machine's key must be in the linked machine's `authorized_keys`, and the linked machine in the primary machine's `known_hosts` (connect once by hand).

## Limiting the primary machine's key to the capture export

On the linked machine, the primary machine's key can run nothing but the capture export. Prefix its line in `~/.ssh/authorized_keys`:

```text
command="distill export --ssh",restrict ssh-ed25519 AAAA… primary
```

Give the primary machine a key kept for this (`ssh-keygen -t ed25519 -f ~/.ssh/distill`), and name it in the primary machine's `~/.ssh/config` for the linked machine's host, so a pull can't log in with a key that has more access. With `IdentitiesOnly`, SSH offers only the keys named for that host, so name no other one for it, such as in a `Host *` block:

```text
Host nas
  IdentityFile ~/.ssh/distill
  IdentitiesOnly yes
  StrictHostKeyChecking yes
```

`restrict` turns off a terminal, forwarding and `~/.ssh/rc`, whose output would break the capture export. With `--ssh`, the capture export takes where to start from what the primary machine asked to run (`SSH_ORIGINAL_COMMAND`), which must end `export --since <bytes>`; whatever else it asks for, only the capture export runs. Use the full path to `distill` if it isn't on SSH's `PATH`.

## What leaves the linked machine

A capture export is the linked machine's raw captures, as they are, sent to the owner's primary machine: not a read, and no caller gets it. It is protected on the wire by SSH alone. The linked machine logs each capture export in its export log (`log/exports.jsonl`): when, from where to where in its manifest, and how many captures and bytes went. The primary machine records each pull in its run log: when it ended, the span of the manifest, the captures and bytes it stored, and why it failed, if it did (`distill --json runs`; `distill status` shows each linked machine's last).

Trust stays one tier, checked on the primary machine's read path. A linked machine's read path serves no caller, the owner included, and its tick runs no model; it logs each refused call there, with who asked and for which session when one was named, never text (a home that was a primary machine also keeps its earlier lines). `distill exposure` on a linked machine checks its modes, that no DISTILL process listens on a port, and whether the disk holding its home is encrypted, as on the primary machine (`docs/known-gaps.md` says where that check falls short); a linked machine never makes a fingerprint key, since the primary machine fingerprints what it pulls. The primary machine's private key stays in its `~/.ssh`, where SSH refuses a key file other accounts can read.

## Checking on them

`distill list`, `distill search`, `distill tags` and `distill findings` take `--machine <name>` to keep to one linked machine's sessions, or `--machine primary` (`hub` is also accepted) for the primary machine's own, which is why a linked machine can't be named `primary` or `hub`; the MCP tools take `machine` the same way.

On the primary machine, `distill status` has a line for each linked machine: its health, its sessions and when a pull last took from it, then its harnesses as the primary machine's own are shown. A linked machine whose newest pull failed says why. When a linked machine in `[[machines]]` hasn't been pulled from for twice the schedule's interval, status warns. On a linked machine, the capture exports count among what left it, as `the primary machine, over ssh`.
