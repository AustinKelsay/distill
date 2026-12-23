# DISTILL

How did you fix the last failed deploy? Follow a staging release from the original conversation to a reusable example in your own tools.

## 00:00  Introduction

Last week, your coding agent fixed a broken deploy. Today it failed again. What worked?

Distill brings your coding sessions together in one searchable archive on your computer.

## 00:12  Capture your sessions

Choose which tools to capture. Distill supports eleven, including Claude Code and Codex.

Working on a private project? Exclude its folder. Add client names you want covered.

Every hour, Distill can copy new sessions, scan them, and index the text.

If an agent later deletes its history, the copy you already captured stays in Distill.

Worked on a second machine? Your main computer can pull those sessions over SSH.

Overview shows what’s captured, what’s searchable, and which backups need attention.

## 00:48  Find a fix

Back to that failed deploy. Search for deploy, and you’ll even find matches inside tool output.

Jump straight to the matching event. There’s the command, followed by the successful result.

The session summary explains the fix. You rotated the staging token and deployed again.

Add your own tags. Filter by project, date, or machine to find the right session.

## 01:12  Organize with models

Word search works without a model. Add one to create summaries, suggest tags, and spot personal details.

Run those models locally, or choose a trusted remote provider for summaries and detail scans.

Forget the exact words? Local embeddings can match “publish the app” to a staging deployment.

## 01:32  Protect sensitive data

Now, where else did that token appear? Search Findings by secret type or fingerprint.

One fingerprint connects four sessions. Pick an event to see exactly where the token appeared.

Click a cover to see a detected secret or personal detail. The originals stay intact.

Run an exposure check to catch shared files or an archive inside a synced folder.

Choose which providers to trust. Unknown providers get nothing. Trusted ones see placeholders for detected secrets.

Personal details pass through by default. Review sensitive sessions, since detection can miss things.

## 02:10  Give agents context

Connect a trusted agent through MCP. Ask, “What fixed staging?” It can search and read the earlier session.

If the agent needs the actual token, you can deny it or approve one collection.

Search the read log to see who asked, what was approved, and what got collected.

## 02:30  Back up and recover

Back up to a drive, a server, or cloud storage. Distill encrypts the backup before it leaves your machine.

Keep the key separately. Verify the backup, then use that key to restore on a new machine.

## 02:44  Use your archive

Prefer the terminal? Search for deploy, then read just the two events that matter.

For analysis or training, stream structured records into your own tools. You can mask personal details and normalize paths.

For example, take successful fixes, review them, and turn them into tests for your next model.

## 03:04  Get started

Keep the work behind every fix. Get started with Distill on GitHub.
