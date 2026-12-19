# Linux native attachment remediation

## Baseline save investigation

Run `cords-e2e-20261212-171100-b1d867` used the original
`c5637d53cdde0cc6dc7ffc49f51141c4e3db7c01` packages. The native client archive
SHA-256 was `4c601acf34ae624c980b1c0e9af3b10f48d430caa4ddc66c736f02c1ce5d4381`.
Three independent synthetic accounts were admitted in the packaged GUI.
The owner sent a public attachment and a second vault opened the fallback
Save dialog. These checks preceded changes to the application's save path.

| Input | Expected | Observed |
|---|---|---|
| Browse into `/home/testuser/Cordstest` and enter `baseline-save.txt` | Publish exactly at that path | Qt and the Rust worker both accessed the requested absolute path. The worker opened an anonymous staging file, copied verified bytes to a 0600 file and used `renameat2(RENAME_NOREPLACE)` successfully. The selected file existed and its 630,000 bytes matched the source SHA-256 `dbafbd4a9180caaccfdae3f761df991999d41a0d6707e89d4a62b25846d3361b`. |
| Enter `/home/testuser/Cordstest/baseline-absolute.txt` in Filename while browsing Cordstest | Use that absolute path or reject it without publishing | The Qt fallback prefixed its current folder to the typed absolute string. The worker received the same combined path. The request failed without publication at the requested destination. |

The fallback path concatenation explains the reproduced filesystem error.
The earlier success notice had no verified dialog result or syscall trace,
so its actual destination cannot be reconstructed. A successful notification
with a missing file at a verified destination did not reproduce. The native
procedure now verifies the folder and basename before acceptance, tracks the
expected absolute destination, and checks both file size and SHA-256.
Typed absolute paths in the fallback Filename field remain unsupported.

The original failures and the traced continuation are preserved under
`/opt/agent/artifacts/cords/cords-e2e-20261212-171100-b1d867/`.
The trace includes synthetic paths only. It records the filesystem
boundary shared by Qt and Rust without adding persistent application logs.

## Remediation

- Upload and download network work now uses a bounded background task with
  an originating account and server scope. The serial account lane still
  owns the durable outbox and MLS state. Upload handoff gets its own composer
  receipt, so an unrelated text send cannot clear the attachment draft.
- The download task verifies every chunk and the full object, and prepares
  the private publication file. The account lane checks account state and
  cancellation before the no-clobber rename. A lock or account close aborts
  and drains the task before releasing the vault.
- Definitive rejection and stage deletion share one SQLite transaction.
  Staging ownership is checked against the sealed descriptor and original
  route. An older vault reclaims known rejected stages when reopened.
  Pending and uncertain stages remain owned by their existing outgoing
  record. The failed transcript remains visible.
- The native harness adds isolated input and output directories, file-size
  receipts, exact-path checks, and synthetic syscall tracing. It uses the
  private display and existing process and focus checks for credential input.

The [attachment milestone](../plans/attachment-milestone.md#local-draft-ownership)
describes cancellation, retry, rejection, and abandonment.

## Candidate and reproduction

Both archives were built from `949210aebf82e7173f283143e36ee99a03276d02`
using Rust 1.97.1 and Qt 6.10.3. The first native and authenticated runs used
suite `e81f0cf15c362c320d198b9d542b40a46093ce40`. The extended filesystem
runs identify their suite snapshots below. Subsequent changes were limited
to tests and documentation.

| Archive | SHA-256 |
|---|---|
| `cords-client-linux-x86_64-0.1.0.tar.gz` | `54596f2f86e6b7ff0f73a7fa1920c373068e4fe3dfe438cdff76db79839ef91f` |
| `cords-server-linux-x86_64-0.1.0.tar.gz` | `cd46bac063a889bf8925381691187aa3cd3f718636f3caed6e129d92c1d826d0` |

On the dedicated host, build the two archives with the repository's
Linux package scripts and retain the checked source archive. From the
test suite snapshot, run the packaged procedure with the disposable
deployment and optional bounded transfer delay.

```bash
bash tests/e2e/run-packaged-attachment.sh "$candidate_dir" "$source_revision" "$suite_revision" --attachment-delay
python3 tests/e2e/functional_server.py "$verified_test_source"
```

The harness admits three independent vaults in one private Ubuntu X11
guest, checks the installed executable, and collects test results before
discarding the guest. The TLS proxy delay applies only to the synthetic
deployment. Artifacts identify Qt fallback dialog evidence separately
from any platform-provided dialog.

## Native execution

The candidate launched in run `cords-e2e-20261212-172907-0d96a3`.
The owner claimed the server and approved Alpha and Bravo from the GUI.
The owner used the native roster controls to enroll each member device
before sending on the MLS channel.

- `CORDS-NATIVE-ATTACHMENT-002` passed. The owner removed a third file from
  the draft and sent the remaining two. Both recipients independently saved
  both files. All four saved files matched their expected size and SHA-256.
- `CORDS-NATIVE-ATTACHMENT-003` passed. Both recipients saved the MLS
  attachment. Each saved file matched the 630,000-byte source and its
  SHA-256.
- `CORDS-NATIVE-ATTACHMENT-004` passed. With delayed attachment HTTP,
  the owner observed progress, cancelled, and retried using the preserved
  draft. The owner switched channels while upload progress was visible
  and sent unrelated text that a peer independently observed. The
  attachment appeared back in its original channel.

The separate `verified-downloads.jsonl` records the expected and observed
size and digest by recipient and channel.

`CORDS-NATIVE-ATTACHMENT-005` has failed automation records. The timed
probe missed the success notice for a Unicode basename and later failed
to find the unwritable-folder entry. Before teardown, interactive
verification found `verified résumé.txt` at the exact selected path and
matched its 630,000 bytes and SHA-256. A cancelled dialog left its target
absent. Selecting the 0500 directory through the dialog returned
`Permission denied` and left the target absent. A separate attempt to
exercise transfer cancellation reached the diagnosis window's teardown
deadline before producing a result.

All seven size-and-digest receipts, the sanitized progress screenshots,
and the explicit guest, container, volume, image, and TLS-key cleanup
receipt are under
`/opt/agent/artifacts/cords/cords-e2e-20261212-172907-0d96a3/`.
The packaged client executable SHA-256 was
`391889dd856a6aab0f273f540a5bb67ca757dfc500bbeb08eff7da59bad073dc`.
The server executable SHA-256 was
`f7bb6c69635559f950285075e76564b1e8b18fee24965c231d24b4c7e945f301`.

The native runner used one disposable Ubuntu 24.04.5 cloud-init desktop at
a time, with 1.5 GiB RAM, one vCPU, three independent synthetic vaults,
and one disposable PostgreSQL 17 deployment. Delayed transfers used the
fixture TLS proxy. The runner retained structured results incrementally and
collected an allowlist of application-window screenshots, synthetic traces,
and file receipts.
The shared host's suite lock serialized provisioning. Guest image hashes,
package and framework identities, and dependency details are in the run
receipts.

## Authenticated and local regressions

All 15 PostgreSQL/TLS procedures passed in
`cords-e2e-20261212-174200-aa94fd`. Procedure 005 repeated nine
definitively rejected attachment submissions, confirmed that the failed
transcript remained visible, reused the staging allowance, and reopened
the vault with no rejected stages. It also checked that a rejected
cross-channel association did not take ownership of the original draft.
The ten channel authorization procedures passed. The isolated test
binary, source and dependency identities, structured verdicts, and
teardown evidence are under
`/opt/agent/artifacts/cords/cords-e2e-20261212-174200-aa94fd/`.

The targeted local Rust libraries passed 71 tests. A separate SQLite
regression passed with an injected deletion failure, then reopened the
vault, reclaimed the rejected stage, and retained the pending and
uncertain stages. All four packaged Qt test groups passed, including
separate composer receipts for ordinary and attachment submissions.

`CORDS-FUNC-ATTACHMENT-007` passed on the same application revision in
`cords-e2e-20261212-211135-c04635`. The rebuilt server executable matched
the packaged server SHA-256. Three independent cloud-init guests used
`cords-dev` with controlled exits at durable outbox persistence and after
the relay response, in both public and MLS channels. Each of the four cases
converged to one message and one attachment association in every client.
Each client verified the attachment bytes before and after the server
restart. The build receipt, structured results, and guest identities are
under `/opt/agent/artifacts/cords/cords-e2e-20261212-211135-c04635/`.

Both executable compatibility procedures passed with the same current
revision and the verified pre-attachment `0bfb50b644767ab7659c5ddd432f88dbf99128eb`
counterparts. `CORDS-FUNC-ATTACHMENT-011` preserved ordinary text through
the older server and explicitly declined attachment staging.
`CORDS-FUNC-ATTACHMENT-012` gave the older client an upgrade error at the
first attachment event and preserved its text-only control channel. The
current client verified the attached content. Binary receipts and teardown
records are under `/opt/agent/artifacts/cords/cords-e2e-20261212-212358-12beaa/`
and `/opt/agent/artifacts/cords/cords-e2e-20261212-212415-1f36f3/`.

## Extended filesystem and outgoing checks

Run `cords-e2e-20261212-175029-ab173c` used the same package and suite
`54be5e96f3e5426b9a084c4aa6028228cb4d0494`. It passed download
cancellation during active transfer and verified the saved retry by
size and SHA-256. It also published and verified a file in Home. The
automation could not find the highlighted Home shortcut on later
dialog visits. The Downloads, overwrite, disappeared-directory and
capacity procedures therefore did not exercise their expected
application boundary in this run.

In the same guest, the native permission editor denied Send for
`$default`. Alpha's transcript displayed the failed row and the
composer cleared. The owner restored inheritance and independently saw
the fresh ordinary send. The member process restarted. The driver then
missed the login control and did not verify the failed row after unlock.
The rejected-row screenshot and original failure records are under
`/opt/agent/artifacts/cords/cords-e2e-20261212-175029-ab173c/`.

Run `cords-e2e-20261212-210020-2dd79d` used the same archives and native
suite `676167625b9ed231f8aa0ebd72074713de783018`. It repeated admission
and download cancellation. Both Home and Downloads receipts match the
630,000-byte source by size and SHA-256. A 128 KiB disposable filesystem
returned an insufficient-space error and had no published target.

The runner initially missed the fallback dialog's nested overwrite
confirmation. That open dialog also blocked the next procedure. Both
original failures remain in the evidence. During the preserved diagnostic
window, the `be0ad7311e8857ac4c951f37aa5fc6023fede59b` probe verified that
the application refused the confirmed existing-file destination and the
synthetic sentinel was intact. The confirmation click was assisted. A
separate probe removed the selected folder while its dialog was open and
verified the application reported the missing staging directory with no
published file. A final diagnostic using suite
`14bf99c5e44e135368d2035b5ada9c100968b8af` narrowed OCR to the confirmation
pane. Both cases then passed without assistance. The screenshots, digest
receipts, original failures, and diagnostic passes are under
`/opt/agent/artifacts/cords/cords-e2e-20261212-210020-2dd79d/`.

`CORDS-NATIVE-OUTGOING-005` passed on this run. It used the native
permission editor, observed the failed row and cleared composer as Alpha,
restored inherited Send, and independently observed the second message as
the owner. The failed row remained after the packaged app exited cleanly,
restarted, and unlocked Alpha's vault.

An additional workstation run passed 70 Rust library tests across identity,
protocol, crypto, client, server, and storage. The `cords-dev` test also
passed with the fault-injection feature enabled and verified attachment-key
redaction. The default server library invocation skipped 72 tests that
require explicit integration setup, including manual fixtures. The selected
PostgreSQL/TLS procedures above have separate results. The workstation log
and packaged Qt results are under
`/opt/agent/artifacts/cords/cords-attachment-remediation-949210aebf82e7173f283143e36ee99a03276d02/`.

## Active transfer lifecycle

Run `cords-e2e-20261212-212605-3c608a` used the same packages with suite
`e55266f218058b0f6c68a2eb4ed2f8a3a832ae10`. Run the packaged runner with
`--attachment-delay --transfer-lifecycle` to reproduce these procedures.

- `CORDS-NATIVE-ATTACHMENT-011` passed. The owner staged a second route's
  file with upload progress still visible. The original attachment reached
  its own channel and the second route retained its separate draft.
- `CORDS-NATIVE-ATTACHMENT-012` and `013` passed with diagnostic retries.
  Locking and cleanly closing during an active download left no destination
  through unlock and restart. During the automatic retries, the syscall
  tracing run timed out before the save notice. Those failures remain in
  the results. The diagnostic suite `e3d7643667fd90268438d223439065ebbe17b31e`
  drained trace output as it arrived and allowed more time. Both explicit
  retries saved 2,380,000 bytes at the exact expected paths and matched the
  source SHA-256 `ecd4d09850e83f684ddc5e79aad88d15c64214a8fcf0817e7298316f05810185`.

The original results, diagnostic receipts, sanitized screenshots, and
cleanup receipt are under
`/opt/agent/artifacts/cords/cords-e2e-20261212-212605-3c608a/`.

## Acceptance verdicts

| Scope | Verdict | Evidence and remaining gates |
|---|---|---|
| `CORDS-DEF-ATTACH-SAVE-001` | PASS for verified fallback publication | Exact destinations and full digests were verified for the original package and candidate. The prior success notice without an independently verified file remains inconclusive. Typed absolute filenames remain unsupported in this fallback dialog. |
| `CORDS-DEF-ATTACH-NAV-001` | PASS for exercised scheduling | A delayed upload continued while the owner changed channels, sent text that a peer saw, and staged a separate route's draft. The attachment appeared on its originating route. Active download cancellation, manual vault lock, clean app close, and explicit retry passed. |
| Local staging lifecycle | PASS for authenticated and SQLite coverage | Nine definite refusals kept the failed transcripts and left capacity available. A failed deletion rolled back and reopen reclaimed only rejected owned stages. Native lock/unlock during stage ownership was NOT TESTED. |
| Native attachment submission and retrieval | PASS for three-vault Linux X11 scope | Two public files and one MLS file were independently saved by both recipients. All six byte counts and SHA-256 digests matched. Draft removal, upload and download progress, and explicit retry passed. |
| Complete packaged Linux attachment acceptance | BLOCKED | Active-transfer revocation, switching to a different vault while a transfer is active, forced GUI process termination, server restart in the packaged-client workflow, and interrupted local publication were NOT TESTED. The guest provided Qt's fallback chooser. Native OS chooser coverage remains BLOCKED. |
| Complete packaged outgoing lifecycle | BLOCKED | Ordinary sends, concurrent upload and text, rejection, cleared composer, permission restoration and post-restart unlock passed. Native interrupted-send uncertainty, preservation of a newly entered draft during that fault, and exactly-once native reconciliation were NOT TESTED in this candidate. |
| Channel authorization regression | PASS for authenticated PostgreSQL/TLS coverage | Ten procedures passed, including live subscriptions, stale-session denial, and role-driven MLS exclusion and enrollment. The separate attachment procedures covered known-ID retrieval and live Send revocation. |
| Overall production readiness | BLOCKED | The complete Linux attachment and outgoing gates remain open. Windows and macOS native acceptance remain BLOCKED in this environment. |

The historical launcher defect `CORDS-DEF-LAUNCHER-001` remains separately
tracked. These candidate runs launched the packaged client on Linux.

## Pinned-candidate follow-up

These runs reused the application revision and package checksums above.

| Suite revision | Run | Observed result |
|---|---|---|
| `11f69942f67b040cdbb0fc411e5d1f7c55dc6b78` | `cords-e2e-20261212-223431-42cbfb` | `014`–`016` passed. The packaged client exited with status 137 during upload and download. Restart preserved empty peer history for the interrupted upload and left no partial download. Explicit retries matched size and SHA-256. Switching to a separate local identity while downloading also left no destination. Reopening Alpha restored access to the original attachment and an explicit retry verified its bytes. |
| `ba289f896ff792058143955ba1a95d07ba1df064` | `cords-e2e-20261212-224322-890bec` | `OUTGOING-006` and `007` passed controlled request and response interruption with draft preservation and exactly one event. `ATTACHMENT-017` and `018` passed actual packaged sender termination at sealed-before-forwarding and accepted-before-acknowledgement boundaries with one event and one association each. All three attachment receipts matched. `019` reached server readiness after restart and failed in the subsequent native procedure with `CalledProcessError`; full native restart recovery remains open. |
| `e6fc52945146a15de0bea3a342c9abef2b5f04a0` | `cords-e2e-20261212-225435-854292` | `020` failed to locate the native save-permissions control. `022` could not return to the channel list. `021` and `023` were blocked by fixture setup. These attempts did not establish active-transfer authorization or cryptographic exclusion in the packaged client. |

Each run's structured results, test artifacts and teardown receipt are
under `/opt/agent/artifacts/cords/<run-id>/`. No application code was changed
for this follow-up. Interrupted local publication and the nested-path Qt
fallback check have committed procedures and remain NOT TESTED. Native
attachment and outgoing release-gate closure remain withheld pending the
outstanding scope and a consolidated verdict. Daybreak did not launch a
scan because it denied access for the current workspace.

## Publication failure reproduction

`cords-e2e-20261212-234125-5339ed` reused the pinned packages and began with
suite `d058f1ea903acadad025150983366a7c9ee82c70`. The original debugger
missed two boundaries. During diagnosis, the syscall register helper at
`154ea19d73a131f815ab5b47f7c7ecd4cc730360` verified the exact boundaries.
The failed automation entries remain in the receipt.

- `CORDS-DEF-ATTACH-PUBLICATION-001`, procedure `026`, interrupted the
  client before `renameat2`. The expected destination remained absent.
  Restart left a 630,000-byte staging file with mode `0600` in the chosen
  directory. After successful `renameat2`, procedure `027` found the
  complete SHA-256-verified file and no named staging file.
- `CORDS-DEF-ATTACH-SAVE-001`, procedure `028`, typed an absolute filename
  while the fallback dialog was browsing a folder containing the matching
  nested directories. The intended destination remained absent. Qt prefixed
  the browsing folder and Cords reported success after publishing 630,000
  matching bytes there. This reproduced wrong-path publication. The older
  incident without a verified destination remains historically inconclusive.
- The diagnostic repeat of `024` interrupted anonymous-file creation.
  Restart left no destination or staging file. A separate recipient then
  saved the verified file at that destination. Procedure `025` still lacked
  a catchpoint in this baseline run.

Original structured results, synthetic file receipts, screenshots and
verified teardown are under
`/opt/agent/artifacts/cords/cords-e2e-20261212-234125-5339ed/`.

The corrected client archive is from
`c058dde88d5bf1f9f4d736106ecb19505c3d37ba`, SHA-256
`ddf8971067bf159be805b944509ec0f587e76ffe68dc0ee16dd3525d5d8d4a4c`.
The paired server remains `949210aebf82e7173f283143e36ee99a03276d02`
with the original archive and executable hashes. The runner checks both
packages and their separate source receipts. The publication changes are
confined to the client bridge and SQLite-independent local file handling.

The Linux bridge rejects the ambiguous double separator returned by the Qt
fallback, before filesystem access. The user can browse to the desired
folder and enter a basename. For Linux filesystems with anonymous file and
hard-link support, Cords verifies into a mode `0600` anonymous file, syncs
it, and uses `linkat` to publish without replacing an existing destination.
The verified-copy fallback remains available when anonymous creation is
unsupported. A process killed during the fallback's named staging step
can leave that private file behind. No platform-provided chooser was
available in the disposable X11 guest.

The Linux Rust publication regression passed. All four Qt test groups,
including the controller regression for the ambiguous path, passed. Their
receipts are under
`/opt/agent/artifacts/cords/cords-attachment-publication-c058dde88d5bf1f9f4d736106ecb19505c3d37ba/`.

## Native Qt continuation, 2026-12-13

The workstation test candidate was the working tree based on
`70bf3664955bac8806fb63a59feb014861a79f4f`, including the local native avatar
changes already present in the checkout. This run used the Windows Rust bridge
and vault tests and WSL for harness integrity. It produced no packaged candidate.

| Finding | Change and verification |
|---|---|
| A cancellation for an earlier transfer could overwrite the cancellation for the active transfer. This was identified by inspecting the single cancellation slot. | The slot now binds cancellation to the active transfer ID and clears when the job or vault closes. The Windows bridge test covers successive transfers, stale cancellation, and cancellation after close. |
| A chooser opened on one channel could accept a result after navigation away and back to that channel. This was identified by inspecting the channel-scope comparison. | Navigation invalidates and closes the chooser when the account, server, or channel changes. Attachment Save is disabled while a transfer is active, matching the bridge's existing single-transfer limit. Native dialog execution remains pending. |
| Cancelled attachment sends must preserve draft captions on both routes while a successful retry clears only the submitted version. | Added this case to the existing Qt Quick composer tests. The pinned Qt SDK was unavailable in the local Windows and WSL environments. The new QML case awaits execution. |
| A private fallback staging file may survive a forced process kill. | The Windows bridge verified normal cancellation cleanup and cleanup on a destination collision, including preservation of the existing destination bytes. Crash cleanup on filesystems requiring named staging remains open. Existing Linux anonymous publication has separate historical evidence above. |

The locked Cargo test run passed eight bridge unit tests and eight vault
integration tests. The vault tests covered real local restarts and locking
during stalled TLS. The live history, live two-vault, and native notification
fixtures were skipped by their existing opt-in markers. The three Python
harness integrity tests passed under WSL with a disposable local cache.
The default harness cache is unavailable on this workstation. These harness
tests exercise evidence handling and do not launch Cords.

### Remaining acceptance requirements

- Re-run packaged transfer progress, cancellation, account switching, draft
  navigation, process restart and explicit retry with a fresh candidate.
  Procedures `011`–`018` have the historical results above. The account-switch
  procedure exercised a download. Repeat with an upload and confirm that neither
  the new vault nor the peer sees an unintended submission.
- Re-run `019` through native server restart and recovery. The recorded client
  procedure failed after the server reached readiness. Re-run active authorisation
  procedures `020`–`023` with verified fixtures and preserve the original failures.
- Re-run publication boundary and fallback destination procedures `024`–`028`
  on the corrected client. Preserve the distinction between anonymous publication,
  normal named staging cleanup, and named staging left after forced termination.
- **BLOCKED** — approval-gated procedures were left unattempted. Native platform
  chooser coverage and full packaged acceptance on Linux, Windows, and macOS
  remain open. Production acceptance remains **BLOCKED**.
