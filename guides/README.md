# DISTILL · Find the session. Keep it private.

Follow a deployment from its first match to the read log, using a synthetic desktop archive.

[Visual guide](index.html) · [Complete film](video/out/distill.mp4) · [PDF](distill.pdf) · [Archive rehearsal](start.html) · [Eval report](../evals/report.md)

Start in Setup on a disposable test profile. These screens use synthetic desktop fixtures. To rehearse a sweep, redaction check, and refusal without touching your live archive, open Archive rehearsal and run the isolated CLI commands. Leave scheduling off.

01 [Choose what to archive](setup.html)

02 [Recover a deployment](search.html)

03 [Trace a repeated finding](findings.html)

04 [Set the reading rules](trust.html)

05 [Decide on a reveal](requests.html)

06 [Audit the read log](audit.html)

## 01 · Choose what to archive

Start in Setup with a disposable profile. Decide which sources belong in your archive before scheduling a sweep.

[Watch this task](video/out/setup.mp4)

### 1. Pick a source

In Setup, open Harnesses. Compare each tool’s name with its detected files. A missing source may have a different storage location. Leave it off until you recognize it.

![Enable only the tools you want to archive.](assets/step-setup-1.png)

### 2. Check the home

Open Home folder. Read the location above the folder list. Keep the archive in a private local directory. If you need another location, exit before importing and set DISTILL_HOME.

![Find the folder that holds your archive.](assets/step-setup-2.png)

### 3. Review the first sweep

On Overview, read Sessions, Raw archive and Harnesses together. This example shows 5,529 sessions across six harnesses. Refresh to check the latest sweep time. An unexpected count is a reason to revisit Harnesses.

![Compare the session count with your sources.](assets/step-setup-3.png)

**Which folder should you check before importing anything?** Home folder. The Home folder contains the archive and its configuration. Keep it out of shared folders.

## 02 · Recover a deployment

You remember shipping to staging, but you cannot remember which chat contained the command.

[Watch this task](video/out/search.mp4)

### 1. Start with one word

Use the search field above the session list. If a filter from a previous search is active, Clear all appears beside More filters. A broad first term is useful when you remember the action better than the title.

![Open Sessions and search for deploy.](assets/step-search-1.png)

### 2. Read the match

In the matching row, read Matched in a tool result. The masked host and email stay hidden while you check the staging tag and completion message. Select Jump to event 4.

![Look for the words around the highlight.](assets/step-search-2.png)

### 3. Check the outcome

Follow the highlighted event into the thread. Look below the Bash command for its output. The command is a request; the tool result confirms the deploy finished. Use Back to Sessions at the top to return.

![Read the tool result below the command.](assets/step-search-3.png)

**Where did this search term appear?** In a tool result. Jump to event 4 takes you into the conversation where the tool result was recorded.

## 03 · Trace a repeated finding

A single exposed value can turn up across several sessions. Find its footprint without revealing the value.

[Watch this task](video/out/findings.mp4)

### 1. Open Findings

Check the category before reading the count. This sample shows four distinct fingerprints. The numbers beside each row count affected sessions. The notice below the table flags sessions still waiting to be scanned.

![Choose Exposed secrets to see fingerprints.](assets/step-findings-1.png)

### 2. Narrow the list

Use the type or fingerprint search box. If there are too many results, restrict the harness or machine. Use Clear search and filters before looking for a different type of finding.

![Search for token and inspect the matches.](assets/step-findings-2.png)

### 3. Follow one fingerprint

Choose the Anthropic key row in the unfiltered example. The details panel lists the four affected sessions. Use Open event 0 to inspect the context while keeping its value hidden.

![Select a row to see where it appeared.](assets/step-findings-3.png)

**What should you compare across sessions?** The fingerprint. The same fingerprint groups occurrences even when conversation titles differ.

## 04 · Set the reading rules

Decide which programs may read your sessions and what the app will hide when you open one.

[Watch this task](video/out/trust.mp4)

### 1. Check the reader

In Setup, inspect which providers are trusted. Local programs are listed separately. Trust applies to programs using the provider. Leave an unfamiliar provider untrusted until you know where its data goes.

![Open Trusted providers before allowing access.](assets/step-trust-1.png)

### 2. Review model choices

In Models, compare the text and embedding selections. Cards and detail scans depend on the selected text model. Local word search still finds exact terms without an embedding model.

![Check which runtime handles each job.](assets/step-trust-2.png)

### 3. Separate two rules

Open Privacy. Secret detection is always on. Personal details can remain visible to trusted callers even when the desktop masks them. Request placeholders for all findings when that distinction matters.

![Check secrets and personal details separately.](assets/step-trust-3.png)

**Does hiding personal details in the app change every trusted read?** No. A trusted caller can receive personal details unless it requests placeholders for all findings.

## 05 · Decide on a reveal

A caller has asked to see a protected value. Check who asked, what they need and when the request expires.

[Watch this task](video/out/requests.mp4)

### 1. Find pending requests

On Overview, choose Review requests. The badge next to Reveals in the sidebar also shows the queue length. You can inspect every pending request before deciding whether to release anything.

![Look under Review for waiting requests.](assets/step-requests-1.png)

### 2. Identify the caller

In Reveals, read the provider and model at the top of the request card. Match the fingerprint to the value you expect and check the remaining time. Stop if the request belongs to another session.

![Compare the caller, session and expiry.](assets/step-requests-2.png)

### 3. Read the reason

Read Reason from the model and the expiry time above the action buttons. A plausible explanation alone is insufficient. If you cannot independently confirm the need, choose Deny. This walkthrough grants no access.

![Deny a request you cannot account for.](assets/step-requests-3.png)

**What is the safe choice for an unfamiliar request?** Deny. Deny keeps this request from collecting the requested value.

## 06 · Audit the read log

Trace the difference between an ordinary read, an attempted access and an approved reveal.

[Watch this task](video/out/audit.mp4)

### 1. Choose an interval

Filter by caller or session and set the time window with Caller & dates. Check the UTC label above the table and compare nearby rows in the same interval before drawing a conclusion.

![Open Read log and use Caller & dates.](assets/step-audit-1.png)

### 2. Inspect a refusal

This sample shows unknown-cloud/x being refused on codex/rollout-0042. Check the provider spelling and caller before changing trust settings. A refusal proves an attempted read was blocked.

![Find Refused and read across to Activity.](assets/step-audit-2.png)

### 3. Trace the decision

Read chronologically across the approval and collection rows. Match request 77c0e1d2a3b4c5d6 between Approved and Collected to confirm retrieval after permission. Compare with Requested entries above before clearing filters.

![Match Approved and Collected by request ID.](assets/step-audit-3.png)

**Which row shows retrieval after approval?** Collected. An approval records permission. Collected records the subsequent retrieval.

[Practice with the sample](START.md) · [Sources and reproduction](video/production.md)
