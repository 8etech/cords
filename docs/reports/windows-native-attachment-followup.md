# Windows native attachment follow-up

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
and focus checks. Packaged OS delivery and suppression under the actual Windows
Do Not Disturb settings remain unverified.
[Microsoft API documentation](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shqueryusernotificationstate)

Linux OS presentation remains **BLOCKED**. The desktop notification standard
defines alert delivery. The presenter still requires a verified privacy and
Do Not Disturb integration for the target desktop session before enabling it.
[Desktop Notifications Specification](https://specifications.freedesktop.org/notification/latest/)

## Independent gates

Windows Create Server remains **BLOCKED** pending a suitable Windows SSH
authentication path to an authorized disposable target and explicit confirmation
of the proposed host changes. Linux backend restart with pending operations,
physical ARM64, 64-bit Raspberry Pi OS, openSUSE ARM64, and macOS retain their
separate verdicts. Pubcode publication and CI remain **BLOCKED** while the
previously diagnosed Forgejo volume has no writable capacity. Production
acceptance remains withheld.
