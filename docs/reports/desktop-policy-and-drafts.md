# Desktop policy and draft verification

## Linux AMD64 packaged composer

**PASS, scoped to the local development build** of
`7d74edfc024c2c53b794fff4125725d2dac63c29`. Both local AMD64 packages
passed four Qt test groups and included the SQLite composer migration.
These hashes describe local outputs, independent of Forgejo artifacts.

| Package | SHA-256 of archive | SHA-256 of executable |
| --- | --- | --- |
| Linux x86-64 tar.gz | `b17ed9a5b37b05df66fed8d4f6a04461508ff10b8b0c788fea7432c0a12c7cc6` | `1e5c3bbb252bd83ac22585a69d6ae7bb0b13d3b9fedeea7f6641c3e5a6a9ec99` |
| Windows x64 ZIP | `45cb586d9bc0c4f911cae24a7e3d0c3ddfddc61d07b922d9f095018e81073026` | `51bc799f9db23fd2cb8415ff0fcf8565ff5576bded1fed6d65828ed02258ed3f` |

On the disposable Linux desktop, use different text in the public and MLS
composers. Stage a 16 MiB file in MLS, navigate away and return, then send.
On December 21, 2026 the packaged client showed 17% upload at 20:55:43.350
UTC. SIGKILL targeted that client at 20:55:43.446. Restart restored the
caption and file awaiting Send. Switching to an independent blank vault
showed neither draft. Returning restored the public text and the separate
MLS draft. After explicit retry, at 20:56:43.887 the composer contained a
new edit while the upload was at 15%. Server acceptance cleared the file
and preserved that edit, including after a second forced exit at 20:57:20.045.
An independently authenticated owner synchronized both histories and found
one original caption with one file in MLS and zero matching public messages.

Local evidence bundle `linux-drafts-7d74edf/screens.tar.gz` contains synthetic
desktop captures, UTC markers and the filtered owner receipt. SHA-256
`0fbaae5318783e1763aa3c38bdefc196d2d847c965a1b9570084a80740c27d62`.
This extends the [Linux attachment record](linux-native-attachment-acceptance.md)
without reopening its transport or integrity verdict.

## Windows AMD64 authorization and WSS

**PASS for the packaged member path, partial for administration.** The first
Windows build matched the desktop sources at
`b7c1af4c6791e7c2191bbccff4ed81a3398f88a1` (built during development before
that commit was recorded). Independent Rust clients drove the owner and
administrator over the isolated PostgreSQL/TLS fixture. The member used the
packaged Qt GUI, including composing and sending both messages. No manual
sync, SQL policy edits or injected desktop snapshots were used for this run.

| UTC on December 21, 2026 | Observation |
| --- | --- |
| 21:03:18.411 | Member WSS upgraded. The administrator had created an explicitly public channel and the owner a default MLS channel. Ordinary member creation failed. |
| 21:03:45.828 and 21:03:53.362 | WSS activity after Send Deny and Allow. The disabled composer explained the denial, preserved the public draft, then allowed sending it. |
| 21:04:16.369 and 21:04:18.525 | WSS activity after Read Deny. Both channels disappeared and the timeline showed the empty state. The owner completed removal and sent a marker in the excluded epoch. |
| 21:04:37.775 onward | Inherit restored the public channel and administrator message. MLS stayed absent. |
| 21:04:51.732 onward | Fresh enrollment restored MLS. The previous baseline and fresh Welcome marker appeared. The excluded marker did not. The owner revoked the test role. The member sent an encrypted reply. |

The independent administrator's public history and owner's decrypted MLS
history each contained exactly one expected receipt from the member. The
times above are connection events, not measurements of GUI repaint latency.
The Windows accessibility tree still exposed an old message after the initially
visible timeline cleared. The same item was later reused for a different
channel. This prompted the follow-up at `78c62ff`.

To reproduce, set `CORDS_TEST_DATABASE_URL` for isolated PostgreSQL and
`CORDS_PACKAGED_POLICY_FIXTURE` to a new absolute directory. Run
`cargo test --locked -p cords-server-core --lib packaged_policy_fixture -- --ignored --nocapture`.
After `ready`, use its account ID with the packaged client's `--account`
and `--password-stdin` test entry point, the fixture's `member` state and
`ca.pem`. Keep private state and stdin out of the evidence. Write each named
marker file only after checking the preceding condition. Use `deny-send`
with the draft “Public receipt”, then `allow-send` and send. Select MLS
and advance through `deny-read`, `inherit`, then `enroll`. Send “Encrypted
receipt” in the restored MLS channel. The `stop` marker verifies both histories.

## Local development and CI

The signed merge `cef965d25bead1563e9bbabcd2f5af91d254ded6` preserves both
the published `c064000` lineage and subsequent local work. Pubcode accepted
ordinary pushes. Neither main nor a release was updated.

| Source | Package | Archive SHA-256 | Executable SHA-256 |
| --- | --- | --- | --- |
| `b7c1af4` desktop sources | Windows local ZIP, first member run | `699d8bf8a6bf4130deaa32a0d1885e236ed8bf041f534597798662ee630c75f1` | `0b22995503456a1c66f9622beec817bc1da0a9dea72474a9ea65d77ae76afc07` |
| `876dbf89506491e9f6abf60fb80523ee14e56543` | Windows local ZIP | `6874fb8811de1bd94f98461a4ce3efa9009e65160c3e048c4319e6feb0201d0f` | `a563a01e7be2500a7d57dc8fa06b0e26bf99b7a80ae1a6213dd4bf41bdd5baba` |
| `876dbf8` | [Forgejo run 70](https://pubcode.archuser.org/8etech/cords/actions/runs/70), artifact 700, Linux x86-64 tar.gz | `32e691a9aa38dd616c14a2de168de4f9f61a5f05ecd54bcc3d642689d895fadf` | `eeb367a473b54adb2be25b227d25436e8fae9a54982e0856afe1e08163863988` |
| `78c62ff6a3b5ff56cf6426dd4b4840bc55d042c5` | Windows local ZIP | `ebddce520bdeb7640c4e55bb33ec0b52228b47baf8f3733df662dddc3ccbcdc8` | `a3f2bfb09d2f48c419c5df703f35c5a2ce98455544535b46e2cf6614b759055f` |
| `78c62ff` | [Forgejo run 71](https://pubcode.archuser.org/8etech/cords/actions/runs/71), artifact 701, Linux x86-64 tar.gz | `354ea0b25e8eb6b1c86320f1c33d3a090eb130df5d3ad566581dce214a4746a2` | `b0b3311f0a0dc11329ac030faa7685a7a8671b8aa06c0e25c3f5fa838cfa4941` |
| `6a1653030eb89bb9e17defdd0dee71423212ff8d` | Windows local ZIP, final member run | `df89e862b373b2d672b40254d709b706f413319d3cdb159670eec251f9068693` | `87c59f9870ec76bb6440fccf9b5fc59f1a012ee267a1231c4fbed583f1661b66` |
| `6a16530` | [Forgejo run 72](https://pubcode.archuser.org/8etech/cords/actions/runs/72), artifact 702, Linux x86-64 tar.gz | `04384f879ff4aee67f30c50234e0688a9370799a740d3761aee4f980e564e253` | `5be3d0f2fc23bf1aa089d518a80fb987d444785afecd39026b6235e65e5dca11` |

All three Forgejo development runs passed. Download checks matched the
source receipts and tarball sidecars, x86-64 ELF headers and SQLite composer
migration. Windows ZIP checks covered CRC, PE machine 0x8664, the executable
digest and migration. No CI ZIP was substituted for a packaged desktop run.

## Final verification at 6a16530

**PASS, Windows member workflow.** The second run used fresh accounts with
the final Windows package and server. On December 22, 2026 UTC, WSS upgraded
at 01:17:58.714. Send Deny and Allow activity at 01:18:13.252 and 01:18:19.078
left the same text available for explicit submission. After Read Deny activity
at 01:18:50.311 and 01:18:51.590 both channels disappeared. Two Windows
accessibility inspections showed no previous message text or message rows.
The public channel returned after Inherit at 01:19:07.830. MLS returned after
fresh enrollment with WSS activity at 01:19:22.241 and 01:19:29.156. No
manual sync was used. After normal application exit and restart, WSS upgraded
again at 01:20:12.749. The selected MLS timeline showed the original baseline,
fresh Welcome marker and accepted encrypted reply, with no excluded-epoch
marker. Both independent receipt assertions passed in the fixture (386.39 s).

**PASS, automated scope.** Windows ran 84 server tests with isolated
PostgreSQL 18, 37 client tests, 12 Qt bridge tests and four native CTest
groups. The server command used `--include-ignored --test-threads=3` and
excluded only the five standalone harnesses `desktop_role_acceptance_fixture`,
`desktop_admission_acceptance_fixture`, `native_role_management_fixture`,
`role_recovery_process_fixture` and `packaged_policy_fixture`. The last ran
separately. The child recovery harness is exercised through its parent test.

**PARTIAL, Windows deployment.** The package exposed Create and Join,
collapsed Advanced by default, disabled Test Connection on incomplete inputs,
selected Docker, and explained the native SSH detection requirement. The
offscreen controller test covered synthetic plan confirmation and recovery.
Its standalone screenshot run emitted a temporary directory cleanup warning.
Rust tests covered key review before authentication, encrypted PuTTY keys,
certificate validation, TLS rotation, plan binding, volume preservation and
recovery revalidation. No deployment host was changed. Live provisioning
remains **BLOCKED** pending a confirmed disposable installation target and
suitable SSH authentication.

**Open gates.** Windows reported Busy with notifications enabled, previews
hidden and app DND off. No system settings were changed. OS delivery and
activation are **BLOCKED** on Windows and Linux. Full packaged owner and
administrator editing, channel succession, and a corrected roster request
after a definitive conflict still need GUI evidence. The original Windows
worker stop was not reproduced. The scheduler defect is independent and
does not establish the cause of that stop. Existing Linux deployment, WSS,
authorization, outgoing and attachment acceptances and the scoped Windows
attachment verdict stand. Backend restart during attachment operations,
macOS, physical ARM64, Raspberry Pi OS, openSUSE ARM64, and previously
approval-gated procedures remain independent gates. Production is withheld.

## Engineering findings

1. Filtering ordinary WSS route notices correctly excluded a revoked device
   but left it without a prompt to refresh. A committed policy or channel
   change now sends an empty route with sequence zero. MLS removal also
   invalidates the targeted device. Ordinary route notices still require
   current authorization and active delivery. A real TLS socket test covers
   denied routes, device targeting, duplicate policy requests and reconnect.
2. An initial automated run passed 83 checks, invoked two manual helpers
   without inputs and failed a real native role refresh test. A healthy WSS
   connection deferred HTTPS polling for 60 seconds. The worker's early return
   also skipped the independent presentation deadline. At `876dbf8`, all
   84 automated server checks passed, including the original 45-second test.
3. Qt now disposes of the message delegate when a conversation disappears.
   Regression coverage checks that the old object is destroyed. The client
   also prunes queued notifications and activation targets after access loss.
   A stronger test at `78c62ff` found that the pre-existing display-name lookup
   used only the route when the cache was keyed by server and route. That
   intermediate build could suppress valid alerts. The corrected lookup at
   `6a1653030eb89bb9e17defdd0dee71423212ff8d` passed the positive, foreign-server,
   removal, retained public channel and restart assertions against PostgreSQL.
4. The v0.5 composer accepts copy drops of local file URLs through the existing
   staging path. Tests cover invalid and mixed URLs, network authorities, file
   counts, and read-only state. A native file manager drag remains unverified.
   Safe previews, file opening and clipboard image paste remain separate work.
5. Captionless attachments use “New attachment” when previews are enabled.
   With previews hidden the alert remains “New message”. Tests cover mute and
   suppression. No OS setting was changed. The Linux Xvfb fixture cannot
   demonstrate a session lock, a notification daemon or DND. The desktop
   notification protocol alone does not confirm these conditions. A future
   Plasma adapter should verify the session's notification inhibition and
   locker state, suppress unknown results and test lock transitions on a real
   desktop before enabling presentation.
