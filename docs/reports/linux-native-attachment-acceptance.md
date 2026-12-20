# Linux native attachment acceptance

## Scoped component acceptance

The operator formally accepted the demonstrated packaged Linux attachment
transport at `9c07d5746fa3578fc9e09f2849a4ec6de15dddaa` (AMD64 development
archive SHA-256
`99758266570cbbbe8a2c487f7ea9622b9af1da5cf4b3cfe8c14308d98560d828`).
The scope includes concurrent messaging and in-channel attachment arrival,
cancellation, vault isolation, process-loss recovery, explicit retry,
staging cleanup and verified file integrity. Linux OS notifications and
backend restart with pending attachment operations remain independently
**BLOCKED**. Existing deployment, channel authorization, WSS and outgoing
lifecycle verdicts retain their original scope. Production acceptance
remains withheld.

## Packaged client process-loss recovery

Used the unchanged Linux AMD64 `9c07d57` development package and independent
owner and recipient sessions on the disposable direct HTTPS fixture.
On December 20 the recipient showed 4% download progress at 18:30:22.662
UTC. The test sent SIGKILL to that desktop process at 18:30:22.832 UTC.
The selected destination remained absent and the directory had no named
`.cords-download-*` file. The reopened recipient restored the attachment
message and accepted an explicit Save. The retry saved 16,777,216 bytes
with a byte-for-byte match and SHA-256
`341aacac661ccb210720bedaa9ead5d668fe5ea41a73532fc147c71e34040df1`.

At 18:31:16.203 UTC the owner showed 7% upload progress. The test sent
SIGKILL at 18:31:16.418 UTC. The peer did not display the interrupted
caption. Reopening the owner's vault restored the sealed attachment draft
to its public channel. Composer text was session-local. An explicit retry
with a fresh caption produced one message and one attachment association
in the independent peer's history. The peer saved 16,777,216 bytes with
the same verified source digest. Read-only staging counts around the retry
went from two unowned stages and 128 chunks to one unrelated unowned stage
and 64 chunks. The completed retry left zero owned stages. The download
directory again had no named temporary download files.

The `process-loss-*` captures cover the active transfers, reopened vaults,
and the peer's verified retry. This procedure targeted process loss during
transport. The separate historical cases cover loss after durable outbox
recording and after relay acceptance. The server remained running.

## Timed upload responsiveness follow-up

Two native Linux AMD64 sessions using package `9c07d57` exercised the
existing direct HTTPS fixture with native WSS enabled. The synthetic fixture
was 100,663,296 bytes with SHA-256
`5a310b10d915ba9166406006738169f7e56e1e6525cc8ee0a2e608f013c49d57`.
Times below are guest capture times in UTC on December 20. Server message
timestamps have one-second precision.

| UTC | Packaged observation |
| --- | --- |
| 15:49:05.888 | First public upload showed 4%. |
| 15:49:07.850 to 15:49:09.962 | Selected the encrypted channel. Its history was visible at 14% upload progress. |
| 15:49:15.046 | Returned to the public channel at 30%. The independent public marker was visible alongside the original upload caption. The encrypted channel had kept its own staged attachment and separate text. |
| 15:49:35 | The public attachment appeared in the recipient's history with its caption. |
| 15:50:41.239 to 15:50:42.958 | Second upload was in the encrypted channel at 3%. The public history was visible at 8% after leaving the origin. |
| 15:50:47.675 | A separate ordinary message from the uploading account appeared in the public channel with server acceptance at 13% upload progress. |
| 15:50:56.565 | The encrypted channel and the original caption were visible at 46% progress after returning to the origin. |
| 15:51:12 | The sender's encrypted attachment message appeared with one attachment and server acceptance. |

Evidence uses the `responsive-*` screenshot and diagnostic prefixes. The
timed runs established channel navigation, incoming public text, ordinary
outgoing text and returning to the originating draft while the upload was
active. Another run enrolled the independent peer through the native MLS
roster workflow. At 18:36:26.240 UTC the uploading client displayed the
peer's decrypted ordinary MLS message and its distinct MLS attachment
with a Save action. The owner's progress showed file 2 of 2 at 23%.
Progress reached 41% at 18:36:31.345 UTC and the owner's attachment-bearing
message appeared with both files at 18:36:48 UTC. Independent sender and
recipient captures use the `active-mls-*` prefix. These runs required no
scheduling change. After the active transfer, the original uploader saved
the peer's 2,097,152-byte MLS attachment. It matched the source bytes and
SHA-256 `91d3beb88a9b2f778a6c44a1c53b63d3c79931845a9aef84b3fb414610bd1938`.

The in-channel arrival and Save action are verified. The Linux package's
native presenter deliberately suppresses OS alerts because notification
privacy and Do Not Disturb integration is unavailable. The
OS notification procedure remains **BLOCKED** on that platform integration.

### Cross-vault retry and existing destination

While the public upload showed 14%, selected Switch identity and opened a
second, newly created synthetic vault. That vault's shell and Add Server
dialog worked independently. Neither the upload progress nor the first
account's draft appeared there. The peer's loaded history contained no
interrupted submission. After reopening the original vault, its sealed
attachment was still staged. Explicit Send with a fresh marker produced one
accepted caption with one attachment in the independent peer's history.
The peer saved 16,777,216 bytes. The saved file matched the source byte for
byte and had SHA-256
`341aacac661ccb210720bedaa9ead5d668fe5ea41a73532fc147c71e34040df1`.
Evidence uses the `responsive-cross-*` prefix.

In a separate save, created a 40-byte sentinel at the selected destination
after the GUI showed 9% download progress. Publication stopped with
“A file already exists at the selected destination.” The sentinel retained
its bytes and SHA-256
`ea19823bd53c310507070c0f103625aa75be9f8973b5de7ec78b35037ed50c3c`.
The destination directory had no named `.cords-download-*` files after
either check. Evidence uses the `responsive-destination-*-valid.png` captures.

### Windows AMD64 functional follow-up

The local Windows package at `9c07d5746fa3578fc9e09f2849a4ec6de15dddaa`
had ZIP SHA-256 `f3603766c84bd7fcde9ac67e18acb7ced54d23b8d39d655ecb53829999ffbf14`.
The packaged executable reopened a copy of an existing synthetic Windows
vault. Through the normal Join dialog it verified TLS and the signing
identity over a temporary loopback SSH forward to the existing direct HTTPS
fixture. The Windows client showed pending admission. An independent Linux
owner approved the matching synthetic account. Windows loaded public
history. A later public message from that Linux owner appeared without
refresh, and the Windows diagnostics recorded a WSS upgrade and activity for
this server.

Windows showed download progress and completed a native Save As. The
saved 16,777,216 bytes had the same SHA-256 as the cross-vault source above.
Cancelled one native open dialog, reopened it, staged two synthetic files,
and removed only the first. The second file and its caption appeared in
both the Windows and independent Linux clients. After closing and
relaunching the package, the public history showed one copy of the Windows
submission. The isolated profile kept the diagnostic and restart receipts.
On the same package, a fresh profile created a local identity through the
native account picker. Switch identity locked it. A clean package invocation
reopened it via the supported stdin entry point and captured the correct
empty server list at `windows-new-vault-reopened.png`. The Create Server
wizard opened with Advanced collapsed, Docker selected, and Native gated on
SSH compatibility. Integrated provisioning still requires a designated
disposable installation target and explicit confirmation of host changes.

The admitted Windows vault published a KeyPackage and the Linux owner
enrolled its device in the encrypted channel. The initial Windows instance
reported a stopped account worker after this update. A clean diagnostic
relaunch recovered the enrolled channel and did not reproduce the stop.
The Linux owner received the Windows MLS reply at 18:45:12 UTC. A new Linux
MLS marker at 18:45:23 UTC appeared on Windows without refresh. The Windows
diagnostic log recorded WSS upgrade and activity for the matching server.
The initial stop remains unexplained.

During a 96 MiB public download, Windows loaded encrypted history and
restored its separate staged file and caption with 27% progress visible.
Cancel was invoked while the progress display reached 44%. The package
offered an explicit retry, and the cancelled destination and named
temporary files were absent. The retry saved all 100,663,296 bytes and
matched SHA-256
`5a310b10d915ba9166406006738169f7e56e1e6525cc8ee0a2e608f013c49d57`.

Windows then staged this verified binary as a public upload. At 35%,
encrypted history, its independent caption and staged attachment were
visible. Switch identity immediately returned to the picker. After closing
the desktop, the second synthetic vault reopened independently via the
supported stdin entry point and showed no transfer or draft from the
first account. Its own historical endpoint was offline. Reopening the
original vault restored its encrypted attachment in its own channel and
the interrupted public binary in the public composer. Text drafts remained
session-local across lock and restart. The independent Linux peer loaded one
explicit Windows retry at 18:52:03 UTC with one file and did not show the
interrupted caption. Its saved 100,663,296 bytes matched the original
synthetic fixture byte for byte and by the same SHA-256 above.

These are scoped functional passes for the existing package. The Windows
vault switch used the picker to stop the active transfer and a clean
package invocation with the second account to reopen it. Integrated Windows
deployment remains **BLOCKED** pending an approved Windows SSH
authentication path to a disposable installation target and confirmation
of host changes. Windows acceptance remains separate from the Linux scope.

## WSS-enabled Linux development candidate

Tested the packaged AMD64 native client at
`9c07d5746fa3578fc9e09f2849a4ec6de15dddaa`, archive SHA-256
`99758266570cbbbe8a2c487f7ea9622b9af1da5cf4b3cfe8c14308d98560d828`.
Two independently enrolled accounts used the existing disposable terminating
Nginx and direct HTTPS deployments. The terminating proxy's per-response
throttle was temporary, left the WSS route available and was restored after
the test. Direct HTTPS supplied the remaining checks after the administrator
certificate on the terminating test fixture expired.

| Procedure | Current package observation |
| --- | --- |
| Encrypted upload, download and live messaging | The owner showed 62% upload progress. The recipient displayed a new incoming MLS message while the file download showed 12%. The download completed, and the saved 2,097,152 bytes matched the source with SHA-256 `91d3beb88a9b2f778a6c44a1c53b63d3c79931845a9aef84b3fb414610bd1938`. |
| Direct upload and navigation | A synthetic 16 MiB public attachment showed 9% and 21% upload progress. An independent account submitted a public marker during this upload and received server acceptance. Selecting the encrypted channel from the uploading account during the upload showed loading while the original channel stayed visible. The encrypted channel eventually opened. This run did not establish navigation completion or receipt of the new marker on the uploading account before transfer completion. The recipient displayed the attachment with its caption. |
| Direct upload cancellation, draft scope and explicit retry | Cancelled an MLS upload with 17% progress visible. The UI offered Send to retry, with the caption and attachment retained. Navigated to the public channel, entered a separate draft, returned to the encrypted channel and verified its original draft. Explicit Send produced one accepted caption with its attachment in the sender's history and cleared the composer. |
| Direct download cancellation and explicit retry | Cancelled with 14% progress visible. The UI offered Save to retry. The cancelled destination remained absent, and a scan of the selected directory found no named `.cords-download-*` files. Retried from the same attachment action and verified 16,777,216 bytes by byte comparison and SHA-256 `341aacac661ccb210720bedaa9ead5d668fe5ea41a73532fc147c71e34040df1`. |
| Vault lock and desktop restart after upload cancellation | Used Switch identity while an MLS upload showed 14%. The picker opened and the interrupted caption never appeared in sender history. Reopened the same vault, restarted the desktop, and authenticated to the same server. The sealed attachment draft remained available. Entered a fresh caption, sent explicitly and observed one accepted message with the expected attachment in sender history. This restart followed the vault lock and cancellation. |
| Ordinary outgoing text during download | Entered a new ordinary public message during the retry. The composer still showed text at 18% download progress. Its message was subsequently shown once with server acceptance and the composer was clear. Timing of the durable handoff relative to download completion remains unverified. |

Screenshots use the `attachment-wss-*`, `attachment-direct-*`, and
`attachment-active-lock-*` prefixes
under the development evidence directory. These checks used Qt's file chooser
on the isolated X11 guest. The later evidence above establishes active
navigation, incoming public and encrypted activity, cross-vault retry, and
process exit with an active transfer. The active-transfer backend restart
procedure is **BLOCKED**.
The execution policy rejected the stop/start command before it ran.
Historical tests and approval-gated BLOCKED procedures
retain the scope recorded below. Production acceptance remains withheld.

## Discord behavioral comparison

In the dedicated `Codex Parity Test` server, selected two synthetic files at
once with the Windows picker. Discord showed each file independently beside
the existing caption. Removing one kept the other file and the caption.
The adjacent test channel had an empty composer. Returning restored both
the caption and the remaining staged file. The comparison stayed within
the dedicated server. A subsequent authorized post displayed the caption
and a text preview, with the filename and size below it. The small upload
finished before a progress state could be observed. The attachment's More
menu offered Download and opened native Save As. The saved file matched
the 32-byte source and SHA-256
`d69b15b1c95c9d087144dd7005d7bcdf1708faf38a29c5c98d4b9b51b7f6c83f`.
Multi-file presentation was observed at staging. Reconnection and
navigation during an active transfer remain unverified in Discord.

Both clients preserve channel-scoped drafts. Discord makes the staged
filenames individually visible before Send. Cords uses its own attachment
list and typed progress, cancellation, and retry, with sealed drafts in the
originating vault and verified download publication. Keep per-file removal
discoverable when several files are staged.

This report records the original candidate. The follow-up records the traced
save investigation for `CORDS-DEF-ATTACH-SAVE-001` and the packaged navigation
regression for `CORDS-DEF-ATTACH-NAV-001`.
[Linux native attachment remediation](linux-native-attachment-remediation.md)

The candidate is `c5637d53cdde0cc6dc7ffc49f51141c4e3db7c01`. The
[authenticated boundary report](linux-attachment-boundaries.md) records
the gate that preceded native integration.

## Native implementation

Qt uses the platform file dialog API for local file selection and saving.
The native account worker reads the selected files and stages encrypted
chunks and sealed descriptors in the vault. Qt receives the attachment ID
and display name. The selected draft is scoped to the unlocked account,
pinned server and channel. SQLite records ownership in the transaction that
creates the outgoing message. Existing delivery states continue to report
pending, accepted, rejected and uncertain transmissions.

The worker reports upload and download progress by authenticated chunk.
Cancelling an upload before handoff preserves the local draft. Sending
again replays the stored ciphertext and checks current authorization.
Removing a draft requests cancellation of its server reservation. Expiry
reclaims reservations that cannot be reached.

Downloads write verified chunks to an anonymous temporary stream in the
selected directory. Only after complete content verification does Cords
copy bytes into a private named temporary file and publish the destination
without clobbering an existing path. A process kill during final local
publication can leave a private `.cords-download-*` file containing
already verified bytes. The operating system and filesystem may retain caches
or deleted blocks. Downloads already saved by the user remain on their
device after authorization changes.

Transfers use the account worker outside the Qt GUI thread. They still occupy
the serial command lane. Channel navigation and unrelated submissions can
wait for completion or cancellation. Independent interaction during transfers
remains open as `CORDS-DEF-ATTACH-NAV-001`. To reproduce, select a large
attachment and start uploading it. While progress is visible, attempt to
switch channels and submit ordinary text in another conversation. Expect
both actions to remain available while the upload continues. The candidate's
controller instead holds the command lane until the transfer stops.

The eight-object vault staging limit includes stages already owned by
outgoing records. Accepted records release their staging on reconciliation.
The candidate has no equivalent local reclamation for a definitively
rejected attachment. This limitation was identified in source review and
was not exercised in the packaged smoke run.

## Reproduction

On the designated Linux acceptance host, place the checksum-verified
candidate source under the owned runs directory with `source/`,
`source.tar.gz` and its SHA-256 sidecar. Build the two archives using
`build-scripts/linux-client-tar.sh` and `build-scripts/linux-server-tar.sh`,
set `SOURCE_DATE_EPOCH` to the candidate commit timestamp, and set
`CORDS_DIST_DIR` to the `client/` and `server/` directories respectively.
The runner verifies both package checksums, extracts the release server
binary and deploys it with the existing disposable Linux procedure.

```bash
bash tests/e2e/run-packaged-attachment.sh "$candidate_dir" "$source_revision" "$suite_revision"
```

The runner uses one dedicated guest with a private X11 display and three
separate account vaults. The guest uses 1,536 MiB of memory and one virtual
CPU. The package build uses two build jobs. The native and wire runners
take the suite lock so they do not provision concurrently.
Synthetic credentials are sent through stdin after checking the expected
process, active window and input focus. No vault or credential files are
collected. The published screenshots are drawn from synthetic sessions.
All four native run receipts confirm teardown. The retained text files
were checked for private-key markers, raw claim codes, and database URLs
with credentials.

The packaged client rendered “Which account are you using?” both offscreen
and in its X11 window. The Linux build passed all four Qt test groups.
The targeted Rust library runs passed 71 tests covering storage,
cryptography, protocol, client, server and Qt bridge. The local server
unit run recorded 72 tests that require a separately provisioned service.

Build and renderer receipts are under
`/opt/agent/artifacts/cords/cords-qt-attachment-c5637d53cdde0cc6dc7ffc49f51141c4e3db7c01/`.

| Linux artifact | SHA-256 |
|---|---|
| Client tar archive | `4c601acf34ae624c980b1c0e9af3b10f48d430caa4ddc66c736f02c1ce5d4381` |
| `bin/Cords` | `56878078c020fb5eb87b146fbdba4eb5a4650b2bbe2d27c83ac0968e96e73d85` |
| Server tar archive | `5e5f373cb2c375a6e51feda657c819968758096bdf3cea8d3c05fd3bcb62fc3f` |
| `cords-server` | `2900029fc30b9357969301ce97a61b5810f93b68f557fda02b158b8a02e50b74` |

The server executable is byte-identical to the one used by the preceding
authenticated gate. The updated native client requires its own evidence.

The PostgreSQL/TLS run `cords-e2e-20261212-003728-8d9169` passed all 15
procedures at the packaged source revision. Attachment procedure 005
reopened the staging vault, checked route-scoped drafts, and verified that
the durable outgoing record took ownership before relay submission. The
test executable checksum, PostgreSQL image digest, result files and teardown
receipt are under
`/opt/agent/artifacts/cords/cords-e2e-20261212-003728-8d9169/`.

The first X11 run, `cords-e2e-20261212-001547-cae441`, launched three
packaged client processes and captured the account picker. The automation
failed to locate a focused nickname placeholder. No channel workflow ran.
The test changed to target the form using its observed heading and the
expected control positions. The first run's evidence and cleanup receipt
are under `/opt/agent/artifacts/cords/cords-e2e-20261212-001547-cae441/`.

The next run, `cords-e2e-20261212-001847-87e62e`, reproduced an
automation recognition problem with the account submit control. The
driver switched to the application's keyboard submit path. In the
diagnostic run `cords-e2e-20261212-002145-93375e`, the owner claimed
the server through the packaged GUI, both members requested admission,
and the owner approved both requests. The approval notice moved the
second control down. The reviewed screenshots record the requests and
their resolution with no credential fields visible. The automatic
attachment procedure remained blocked at setup in that run.

## Packaged results

Run `cords-e2e-20261212-002849-d1c27b` used Ubuntu 24.04.5 LTS in one
disposable guest, with three packaged client processes, independent vaults,
and a private X11 display. Qt used its fallback file dialog in this guest.
The launcher used test suite revision
`a7e10b46b9dcc12e3d48b10143e43c647434013f`. The diagnostic continuations
reused the same guest and package. The directory under
`/opt/agent/artifacts/cords/cords-e2e-20261212-002849-d1c27b/` preserves the
original failed automation attempts, continuation script checksum, reviewed
screenshots, and teardown result.

| Check | Status | Expected and observed |
|---|---|---|
| `CORDS-NATIVE-ATTACHMENT-001` | PASS | The scripted run created three identities and completed both native admission approvals. |
| Public native submission | PASS | The owner staged files, removed one before sending, and the public transcript showed exactly the two retained files on the accepted message. A member independently displayed both files on that message. |
| MLS native submission | PASS | The owner used the default encrypted channel and submitted a message with the synthetic file. The transcript showed the attachment and server acceptance. |
| `CORDS-NATIVE-ATTACHMENT-002` | FAIL | Both public recipient vaults were expected to save both files and produce matching hashes. The first destination attempt returned an OS filesystem error. A manually selected Home destination later produced the success notice, but the intended file was not located or hashed before guest teardown. Root cause remains open as `CORDS-DEF-ATTACH-SAVE-001`. |
| `CORDS-NATIVE-ATTACHMENT-003` | BLOCKED | The sender-side check completed. Both recipient saves and byte comparisons remained blocked by the native automation and destination verification gaps. |
| Progress, cancellation, retry, interruption, and restart in the packaged GUI | NOT TESTED | The smoke procedure did not reach the controlled fault scenarios. |
| Restricted attachment authorization during packaged GUI use | NOT TESTED | Native role-driven attachment authorization and revocation during active transfer remain open. |

To reproduce `CORDS-DEF-ATTACH-SAVE-001`, send a synthetic attachment to a
public channel, open Save from a second native vault, choose Home explicitly,
enter a fresh basename, and record the displayed result and actual location.
Compare bytes with the original before teardown. Record the selected local
path in the synthetic fixture when investigating the discrepancy.

## Scope verdicts

| Scope | Verdict |
|---|---|
| Attachment protocol and cryptography | PASS for the exercised protocol and crypto cases |
| Authenticated server-side transfer pipeline | PASS in the exact-revision PostgreSQL/TLS retest and the preceding process-loss gate |
| Mixed-version negotiation | PASS in the preceding executable compatibility matrix |
| Cross-server isolation | PASS in independent HTTPS and PostgreSQL fixtures |
| Attachment authorization | PASS for the exercised wire controls |
| Storage lifecycle and global resources | PASS for logical quota and cleanup procedures |
| Native Qt attachment workflows | FAIL for the current workflow gate. Verified native upload and draft removal passed. Local retrieval and concurrent navigation remain open. |
| Packaged Linux attachment acceptance | FAIL for the complete gate. The required byte-for-byte recipient evidence is missing. |
| Linux outgoing lifecycle regression | NOT TESTED through the current packaged GUI. Prior component acceptance remains scoped to its reported revision. |
| Linux channel authorization regression | PASS for the ten exact-revision authenticated TLS procedures. Packaged native checks for this candidate remain NOT TESTED. |
| Overall production readiness | BLOCKED. Attachment checkpoint §13, the v0.5 roadmap gate, and independent Windows and macOS native acceptance remain open. |

`CORDS-DEF-LAUNCHER-001` remains an independent historical issue. The
recorded launcher runs here exited cleanly.

## Coverage

- **Implementation completeness.** Native selection, draft staging and
  removal, durable handoff, per-chunk progress, upload and download
  cancellation, retry and private staging are present. Concurrent
  navigation and staging reclamation remain open. The save discrepancy
  requires further investigation.
- **Procedure coverage.** The executable smoke procedure covers ordinary
  admission, channel creation, draft removal, multi-file send and byte
  comparison in both channel modes. Authenticated procedures cover
  negotiation, isolation, authorization, and quota. The native runbook
  still needs automated fault injection around active transfers.
- **Execution coverage.** Three setup runs and the fourth packaged run
  exercised Linux X11 with synthetic accounts. The final run reached
  public and MLS submission. The Qt groups, targeted Rust tests, and all
  15 PostgreSQL/TLS procedures ran separately from packaged interaction.
- **Verified requirements.** Package identity, the account picker, admission,
  native staging, removal, recipient presentation for public attachments,
  and both sender-side submissions have current evidence. The two recipient
  byte comparisons, controlled cancellation, transfer recovery, and platform
  gates stay open.
