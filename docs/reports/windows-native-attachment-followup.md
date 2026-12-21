# Windows native attachment follow-up

## Scoped component acceptance

The operator formally accepted the demonstrated Windows AMD64 attachment lifecycle at
`dbd461d904cbece7f22f401732fbe22c782fda6d` on December 21, 2026. The scoped
verdict covers concurrent public and MLS delivery, in-channel attachment arrival,
ordinary cancellation, vault isolation, durable text and attachment drafts, client
process-loss recovery, explicit retry, and byte-verified file integrity. It includes
the earlier packaged cancellation and vault-switch evidence referenced below. Native
notifications, service restart during transfers, and other unverified procedures
retain independent verdicts. Production acceptance remains withheld.

## Worker stop after MLS enrollment

The original stop occurred in the local Windows AMD64 package at
`9c07d5746fa3578fc9e09f2849a4ec6de15dddaa` (ZIP SHA-256
`f3603766c84bd7fcde9ac67e18acb7ced54d23b8d39d655ecb53829999ffbf14`). An
instrumented restart loaded encrypted history and exchanged MLS messages without
reproducing the stop. The cause remains open. The original evidence and the
ordinary cancellation and vault-switch results are in the
[attachment acceptance record](linux-native-attachment-acceptance.md).

The candidate reports the worker phase if that thread stops and clears the
unlocked presentation and queued commands. A failure writing opt-in WSS
diagnostics, including a broken output pipe, can no longer terminate the worker.
Regression coverage injects a diagnostic write failure and checks the worker
failure snapshot for account, composer, attachment and notification data.
These changes improve diagnosis and containment. The original trigger remains
unverified.

## Draft persistence and native alerts

The native composer now retains text and staged files within the owning unlocked
vault, grouped by pinned server identity and channel. A confirmed local outbox
handoff consumes the matching text edit in the transaction that records the
outgoing message and its attachment association. A later edit remains a draft.
The core regression reopens the vault, checks isolation, and verifies rollback
and conditional removal. Functional acceptance is tracked separately below.

The Windows presenter requires a usable tray, an unlocked vault, and a successful
`SHQueryUserNotificationState` result that permits interruption. The app also
applies the account's alert and preview preferences, route mute, Do Not Disturb,
and focus checks. The packaged settings showed alerts enabled, previews off,
and Windows reporting the session as busy. Native/background attachment alert
delivery during uploads remains **BLOCKED** in that session. Live delivery and
actual Windows Do Not Disturb transitions require an available presenter.
[Microsoft API documentation](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shqueryusernotificationstate)

Linux OS presentation remains **BLOCKED**. The desktop notification standard
defines alert delivery. The presenter still requires a verified privacy and
Do Not Disturb integration for the target desktop session before enabling it.
[Desktop Notifications Specification](https://specifications.freedesktop.org/notification/latest/)

## Packaged Windows AMD64 acceptance

The local development package was built from signed commit
`dbd461d904cbece7f22f401732fbe22c782fda6d`.

| Artifact | SHA-256 |
| --- | --- |
| `cords-dbd461d-windows-amd64-dev.zip` | `a0336440c5f7098e874d365467339ed4b34c3bf23d90cef6ab86893e39ca1eec` |
| `Cords.exe` | `5200e863f1224043c7032e802edddd16cd6f6fe9b83e6a54a08fc1e703723a1c` |

All 35 client core tests, 12 bridge tests and four Windows CTest targets passed.
The first CTest run exposed a test fixture that presented the composer without
the unlocked state. After the fixture reflected a real unlocked shell, the full
candidate build passed. The archive includes the composer draft migration.

| Procedure | Functional verdict and evidence (UTC) |
| --- | --- |
| Live public message during upload | **PASS.** The independent peer sent at `2026-12-20 20:46:56.848`. Windows displayed the new message with the upload still at 20–21% at `20:47:00.246`. |
| Forced exit during upload and durable retry | **PASS.** The test force-terminated the exact candidate process at `20:47:06.071`. At `20:47:23.015` the same vault showed the original caption and staged 96 MiB file, with manual Send available. The later explicit retry recorded one captioned message with one file at `2026-12-21 01:27:31`. Both the Windows timeline and independent Linux peer showed that single association. The Windows composer cleared after handoff. |
| Live MLS text and in-channel attachment arrival during upload | **PASS.** During the same retry, Windows navigated to the encrypted channel. The peer submitted at `2026-12-21 01:27:04.220`. At `01:27:07.944` the Windows channel showed the new decrypted message and its Save action with the public upload still at 36%. A later capture at `01:27:12.532` still showed both at 49%. This is in-channel evidence. Background and OS alert delivery have separate verdicts. |
| Forced exit during download and integrity on retry | **PASS for interruption during network transfer.** Windows showed 1% at `2026-12-21 01:28:11.219`; the exact candidate process was force-terminated at `01:28:15.464`. The destination directory contained zero entries afterward. The restarted vault exposed Save on the existing message, with no automatic transfer. After the explicit retry the directory contained only the 100,663,296-byte destination, which matched the original byte for byte and by SHA-256 `5a310b10d915ba9166406006738169f7e56e1e6525cc8ee0a2e608f013c49d57`. |
| Fresh MLS grant and removal in the Windows GUI | **PASS for the member workflow.** The fresh encrypted channel was absent before enrollment. At `2026-12-21 01:39:36.293` the Linux owner companion confirmed a corrected add and new MLS message. Windows displayed the channel and decrypted marker by `01:40:00.870` and sent one reply, which the owner independently confirmed. The owner removed the device and submitted a post-removal marker by `01:40:24.722`. After explicit server synchronization, Windows returned to the public channel and hid the test channel. At `01:41:47.639` a clean Windows restart still hid that channel, retained the existing authorized encrypted channel, and showed exactly one public attachment message with the recovered caption absent from the composer. |

These process-kill procedures extend the separately recorded ordinary
cancellation, vault switching, and clean desktop restart on Windows. They
exercise application-process loss with the server running continuously.

## Roster conflict follow-up

The initial owner add selected an older fixture device ID and returned HTTP 409.
After the current Windows device published a new KeyPackage, the older owner
client reported the same conflict on a corrected request because its outbox
replayed the rejected operation. The fix at signed commit
`db2c6b18096acb9ac2858e86e6e3dd9780ce189e` clears only the definite roster-state
conflict. The regression sends that response over TLS and reopens the vault to
verify the stale outbox entry is gone. All 36 client core and 12 bridge tests
passed after that fix.

The owner-side Linux `cords-dev` companion built from `db2c6b1` ran on a copy
of the locked disposable owner vault. Its local archive SHA-256 was
`69bed024fc978ee321e7bea32cb84d086789300ade8d406b5a8fa7158659117a`.
It replayed the prior conflict once and then succeeded on a corrected add.
The Windows observations used the `dbd461d` desktop package throughout. They
cover the receiving member's channel visibility and MLS membership. Full
Windows administration and granular role overrides remain open.

Local evidence includes the independent peer capture
`windows-retry-received-once.png`, the Windows capture
`windows-mls-channel-hidden-after-removal.jpg`, and the sanitized
`windows-mls-roster-receipts.txt`. These are local development artifacts. The earlier
Discord transfer and draft comparison remains in the attachment acceptance
record.

## Independent gates

Windows Create Server remains **BLOCKED** pending a suitable Windows SSH
authentication path to an authorized disposable target and explicit confirmation
of the proposed host changes. Linux backend restart with pending operations,
physical ARM64, 64-bit Raspberry Pi OS, openSUSE ARM64, and macOS retain their
separate verdicts. Pubcode publication and CI remain **BLOCKED** while the
previously diagnosed Forgejo volume has no writable capacity. Production
acceptance remains withheld.
