# Desktop administration and attachment verification

December 22, 2026. Times below are UTC. Production acceptance remains withheld.
The [previous component results](desktop-policy-and-drafts.md) retain their
original scopes. These tests used throwaway accounts, local TLS and WSS,
a dedicated PostgreSQL test cluster and isolated Windows application data.

## Builds

- A is `772020ac141193598800c8a36848c702ea006c1e`. The first Windows build
  was made from the desktop sources subsequently committed at A.
- B is `ca0a33debe3876a5b359ec8fef0e273cc014635a`. The second Windows
  build used B's application sources. Both local development ZIPs passed
  CRC checks, contained 338 entries and had AMD64 PE executables. Both
  passed all four default Qt test groups. Optional live tests are separate.
- [Forgejo run 73](https://pubcode.archuser.org/8etech/cords/actions/runs/73)
  passed at B. Artifact 735 identified B in source-revision.txt. The Linux
  tarball matched its SHA-256 sidecar. The x86-64 ELF referenced Qt6DBus
  and contained the Plasma probe. Ubuntu 26.04.1 under WSL loaded the
  bundled libQt6DBus, rendered the empty account picker at 1180 by 760
  and quit cleanly using Qt offscreen and a private D-Bus session.
  The window explicitly reported that OS session-lock events were
  unavailable. No production release was made.
- C is test-only revision `c9ccbfbc9deacbb3179098823c48156e562308cb`.
  [Forgejo run 74](https://pubcode.archuser.org/8etech/cords/actions/runs/74)
  passed. Artifact 736 matched its source revision and checksum sidecar.
  Both Linux packages rendered the same offscreen picker PNG, SHA-256
  `a0946e653c01928c5ea03e59de4792c542364961f42930b21cb146c5570bb27e`.

| Revision and package | Archive SHA-256 | Cords executable SHA-256 |
|---|---|---|
| A Windows local ZIP | `5076535c278a89812139c41466525a7978cd547de5066d3f26cbe2b68190f2ce` | `94f0299c937f104f413c1618d9b40495892d1f5b269eac58058208d525c2d264` |
| B Windows local ZIP | `e4cdf0bc4a4c798a810c6567bcead1748d320abb0a3d901530cf770586f2eefb` | `d559eafaec4379a64598477af6d28fba254a3f1eef9db434b63c67d875785bb5` |
| B Linux CI tar.gz | `5d1470046b21f091dbc335cf078b6f3bcb132055034a3bef12a0b91303868c63` | `eae2b0d659d59bf108962cff06c45c5c2aa5abc5ba48e3db1f1d72c1d153ed26` |
| C Linux CI tar.gz | `533259e3d57c5cb99f09a4116d20e35dd030ca628ede407dfb3066b8c0f1e91e` | `762414b38fe2a1c4bef6d8dc132c549d52d729ffcae76a6e0e366fcd6df40eff` |

## Windows AMD64 packaged GUI

**PASS within scope.** In A, the desktop owner used Create channel with
the default mode. At 05:09:19 the member observed a WSS change. The SQL
record showed Cedar, encrypted, owner creator, epoch 0. The unenrolled
member had no Cedar history. The owner's local message alone establishes
no recipient delivery. In a separate desktop vault the administrator
explicitly selected public mode for Grove. The 05:10:13 receipt confirmed
the administrator as creator and one independent member message. At
05:10:26 the member held both messages including exactly one administrator
message. The administrator GUI also displayed both authors.

The member sent one message with three files. Explicit Open displayed
the Cords PNG and showed an HTML-like image reference as literal text.
Binary input produced a refusal with a Save suggestion. Viewing uses the
authenticated download verifier, an 8 MiB bound, a 64 KiB plain-text limit
and a bounded first image frame. There is no external launcher or HTML
renderer. Clipboard images are re-encoded and staged through the vault.

In B the packaged administrator reopened the vault after controller testing.
Garden was marked archive, both messages were still present and the composer
was read-only. The Create channel button exposed its name to accessibility.
The Windows Computer Use skill prohibits changes to in-app security and
privacy settings. Privileged modifications below used the disposable
repository integration test. Full packaged management and corrections
after roster conflicts remain **BLOCKED** for direct GUI evidence.

## Windows live Qt controller

**PASS** for `liveDesktopAdministration` at B in 215.652 seconds.
Two offscreen production controllers used distinct vaults. A third Rust
member synchronized from WSS. No manual inspection markers drove this run.
The observations combine the member's history with SQL creator, epoch,
active-delivery, retirement and policy records. Timestamps reflect the
observer finishing a snapshot and are not latency measurements.

| UTC | Observation |
|---|---|
| 07:27:05–07:27:22 | Public Garden, one member send and one administrator send in member history. |
| 07:27:33–07:27:42 | Create and edit role, change priority from 10 to 20 through reorder, assign to the member. |
| 07:28:00 | Deny read and send together. Garden left the member's listed routes. |
| 07:28:13–07:28:23 | Allow restored both messages, then Inherit cleared the override. |
| 07:28:33–07:28:43 | Assignment revoked and role deleted. Owner created encrypted Sequoia. |
| 07:29:04–07:29:24 | Epoch 1 had active member delivery. Both member and owner messages decrypted. |
| 07:29:32 | Epoch 2 removed the member. Delivery was inactive and the route disappeared. |
| 07:29:55 | Epoch 3 restored delivery. History included the fresh owner message and excluded the one sent in epoch 2. |
| 07:30:05 | Sequoia retired and Next season appeared as a separate encrypted channel at epoch 0. |
| 07:30:24 | The built-in administrator lacked retirement permission. A direct attempt returned 403. The owner retired Garden successfully. |

An early test incorrectly expected administrator retirement to succeed.
The corrected test checks the capability and server denial. It never grants
extra authority. The observer also encountered an access change during
synchronization. It now retries a bounded permission refresh on that race.
No failed fetch counts as proof of exclusion. The fixture renews a closed
subscription. Earlier idle runs ended on disconnect or the 40-minute time
limit, including after the completed controller assertions. Those fixture
shutdowns are separate from the passing controller test.

At C the separate offscreen `liveRoleManagementWorkflow` passed in
19.277 seconds. The role workspace and profile actions operated with
independent owner and member vaults. The member saw the read-only role.
The Rust companion confirmed zero remaining assignments and four durable
assign/revoke audit entries. The standalone QPA runtime warned about
its missing fonts directory.

**PASS for Windows offscreen admission.** At `4ee921c` the fresh
`liveAdmissionWorkflow` passed in 57.108 seconds. The request was
reviewed, rejected, resubmitted and approved. The applicant saw the public
channel's existing message before sending. Reopening the applicant in the
Rust companion verified active admission, a directory of two accounts
and unchanged role defaults. The fixture passed. A TLS connection closed
before a message completed during teardown. The offscreen backend also
reported missing font-directory and unsupported window-raise warnings.

**Admission test conditions.** The first launch preceded ready.json and
an attempted reuse of the partially used applicant failed the empty-server
precondition. A fresh test needs a new applicant and a
ready fixture. The animated request avatar took 38.050 seconds to become
ready in the debug build under load. The 30-second test deadline was too
short. Test-only revision `4ee921c235b6ce0f2f8a958042ca0f1488e2fbee`
uses the media suite's 90-second wait for JPEG XL readiness. No production,
network or permission timeout changed. Debug decode latency remains a
performance concern. This optional Windows test change is outside the
Linux artifacts above.

The new member-device picker fills the exact ID from the loaded directory.
It leaves server checks and explicit removal confirmation in place.
Focused offscreen tests passed for device selection and scope clearing,
image paste handling with an isolated clipboard, preview clearing and
tray clicks. Qt emitted a temporary-directory cleanup warning in the
focused administration test. File-manager drag between two native windows
remains **BLOCKED**. The automation tool accepts a single target window
for a drag. URL drop validation and controller staging do not establish
that operating-system interaction.

## Clipboard, preview and save integration

**PASS on Windows in the offscreen Qt controller**, with application B
and test-only revision C, `c9ccbfbc9deacbb3179098823c48156e562308cb`.
The test uses the offscreen Qt clipboard, never the interactive clipboard.
On a fresh server it staged a synthetic 9 by 7 RGBA image, added a text
file and sent both together. At 15:53:16 a WSS-driven member receipt
showed two messages and five files in Lobby including the seeded
three-file message. The fixture separately verified exactly one owner
message containing both the PNG and note.txt. On the sender, explicit
Open verified the PNG preview and literal text. Save reproduced both
the re-encoded PNG and the note byte for byte. Both the controller
(18.832 s) and the fixture's clipboard stop assertions passed.

The initial test acted immediately after cached history appeared. A
second attempt read a pending outgoing row before its attachment actions
were available. The final test waits for a connection and advertised
attachment support before staging, then for server acceptance before
opening files. A caption in local history is insufficient evidence.
Interactive system clipboard paste remains a separate check.

To repeat either live test, start the ignored server-core library test
`packaged_admin_fixture` against isolated PostgreSQL with
`CORDS_PACKAGED_ADMIN_FIXTURE` pointing to a **new absolute directory**.
Use a fresh directory per run. When ready.json appears, point
`CORDS_QT_ADMIN_FIXTURE` at that directory, use Qt offscreen with the
software backend and run the named CordsControllerTests case directly.
Use `liveDesktopAdministration` or `liveClipboardAndFileDelivery`.
Write `done` or `clipboard` respectively to the stop file after the
test and check both process exits. The test vaults, local CA, device
IDs and raw logs are private test material. Keep them outside Git.

## Native notifications, deployment and reliability

**Implemented, live delivery BLOCKED.** The Plasma integration uses Qt
D-Bus when available. It checks the KDE session, the notification server's
Plasma and KDE identifiers, its boolean Inhibited property and the screen
saver's GetActive result. Probes are time limited, run off the GUI thread
and do not start services. A new check precedes presentation. Pending
entries carry only IDs and must still resolve to Rust-approved alerts.
Missing, stale or malformed results suppress presentation. A tray click
has no stable OS alert ID, so it opens pending activity instead of
automatically choosing a newer target. The probe does not implement Linux
vault locking. Live Plasma and Wayland delivery, DND and session lock
transitions still need a real desktop.

The packaged Windows administrator displayed Busy, notifications on,
message previews off and application DND off. No preferences were altered.
Windows alert presentation, OS activation and all live lock and mute
transitions remain unverified. The classifier tests cover captionless
attachments, previews, own messages, focus, duplicate/history suppression,
mute, vault lock and DND.

**Windows deployment PARTIAL.** The Create or Join test exercised the
wizard, plan review, verification retry and recovery. Existing Rust tests
covered SSH key changes before authentication, encrypted PPK v2/v3, plan
binding, Compose volume retention, native family and architecture selection,
administrator certificate checks, TLS rotation and recovery revalidation.
No designated disposable installation endpoint and usable SSH path were
provided for this run. Host changes, interactive sudo and integrated
Windows owner enrollment remain **BLOCKED**. No operational host or reverse
proxy was changed.

**Regression results.** The B application passed 37 client-core and 14
bridge library tests. The server test executable built for the administration
fixture passed 84 automated cases with six interactive or child harnesses
filtered. The final C server run repeated all 84 successfully. The default
Windows controller run at C passed 24 with six opt-in workflows skipped.
The separate live results above use explicit fixture selection.
The definitive roster-conflict restart test passed at core level.
The worker stop remains open. The bridge distinguishes more command phases
and clears the preview exchange even after a poisoned lock. The synthetic
panic test passed. It establishes cleanup behavior only.

## Remaining product scope

The v0.5 checklist stays open. Next work includes native file-manager
drops, additional media viewing, reactions, pins, mentions and opt-in
link previews. The settings and device-picker changes do not establish
complete administration or accessibility acceptance. Previously accepted
Linux deployment, WSS, channel authorization, outgoing lifecycle and both
attachment scopes stand. Backend restart with pending operations, macOS,
physical ARM64, Raspberry Pi OS, openSUSE ARM64 and approval-gated
infrastructure work remain separate **BLOCKED** gates.
