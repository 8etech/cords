# v0.5 message interactions and native previews

December 26, 2026. Development evidence only. Production acceptance remains withheld.

## Source and deployment

The signed implementation is `6f288ba5688155ab3b8fa5111fc23bd5a244d3ff` (A),
based on `df483f90b5bb77d74c1ef96ac27fc2ab43225966`.
The signed [operator instructions](../op-guide.md#enable-message-interactions)
are `e722da0043209de651f2cc1aa21010b34aea142f` (B). B changes only the guide.
Both development branches were verified at D before this record.
The follow-ups C and D change Qt presentation, tests and documentation
only. Their Rust implementation is identical to A.

**Implemented with a compatibility gate.** Set `message_actions = true`
under `[server]` only after upgrading all readers. Old readers reject
unknown inner events. The default is off. Signed discovery advertises
`message-actions-v1` when enabled. This signal is cached, does not revoke
old history and does not replace send authorization. See [ADR 0016](../adr/0016-message-interactions.md).

Ordinary text stays text. A post carries at most one reply reference and
one resolved account mention. Edits affect text only. Six reaction choices
support per-account add and remove. Writers share pins. Only the author
can edit or request a tombstone. Clients suppress unauthorized changes.
Deletion requests hide the message and attachments in supporting clients.
Original events and copies can remain. Server redaction, MLS omission and
rejoin remain separate. References outside local history do not reveal
earlier content. The sealed projection keeps IDs and changes for the life
of retained history. Large-history storage growth has not been benchmarked.

## Verification

**PASS for public and MLS protocol and persistence.** Independent synthetic
vaults used a local TLS server and isolated PostgreSQL. Both channel modes
covered rejecting edits and deletion by a different account, refusing
cross-channel targeting, pinning, editing, reacting, replying with a
mention, reopening the sender before first transmission, flushing twice,
observing one reply, reopening the reader, navigating by ID, removing a
reaction, unpinning, deleting and refusing subsequent changes. A focused
run took 78.73 seconds. The signed discovery test separately verifies
default-off and opted-in metadata. Local authorization tests distinguish
client refusal from relay behavior. The MLS relay never interprets these
operations.

**PASS for local Rust regressions.** 43 client-core, 25 protocol and 14
Qt bridge tests. Two server executable tests passed during development.
The link tests use a private loopback TLS endpoint and a test-only root.
They check inert title extraction, no credential, cookie or referrer headers,
a rejected redirect, unsupported MIME type and oversized response. Other
tests cover explicit approval mismatch and URL and address restrictions.
No external website was contacted for this test. In production only the
first eligible canonical HTTPS link can be selected. Fetch requires one
explicit approval, a checked public IPv4 address, no redirect or compressed
response, a direct 200 HTML response, at most 64 KiB and eight seconds.
Only a simple UTF-8 title is shown, labeled unverified. This deliberately
excludes IPv6-only sites, queries, ports, fragments and many large pages.

## Media

The verified viewer exposes type and byte information on attachment
controls, fit and actual preview size, and scrolling. Actual size refers
to bounded preview pixels. The viewer does not execute files. No external
player, in-app audio or video decoder was added.

**Measured, performance still open.** The release-mode
`cords-avatar-codec` example `playback_latency` ran against the repository's
looping and static JPEG XL fixtures. First looping frame times including
startup in three processes were 5.325, 4.520 and 4.048 seconds. In the
last run opening the first decoder took 4.047 seconds. Subsequent looping
first frames took 1.085–1.229 ms and static frames 1.081–1.150 ms in that
process. This is a small decoder benchmark, not a packaged release UI
measurement or proof of a specific compiler bottleneck. The sandbox and
bounded decoding remain intact.

## Windows package

Local AMD64 development build of A, Qt 6.10.3 MSVC x64 with the Rust
dev profile. This is a local test ZIP, neither a release nor a CI artifact.
All 338 entries passed ZIP integrity verification. The PE machine is
0x8664.

| File | SHA-256 |
| --- | --- |
| package-v05-actions-3.zip | `3c20899a8cbe1d32d46744e22cad8c044cd9ed9cc02cf09f06cca14bb3d6935d` |
| Cords.exe | `b22e96c766a0fe1a85b545e7813cc1b6acabc0f941c5ca71f3071199a68d7157` |

**PASS for all four Qt suites.** QML controls 1.87 s, native media
82.59 s, controller 94.89 s, row filter 0.65 s. The controller suite
passed 25 cases and skipped seven opt-in cases. The new dialog regression
exercised scope clearing, lock, plain-text display and the distinction
between rejection before recording and an uncertain outcome after durable
handoff. Qt reported temporary directory cleanup warnings. Test vaults,
keys, fixtures and raw logs stay outside the repository.

**Offscreen controller and independent member.** Run
`packaged_admin_fixture` against disposable PostgreSQL with
`CORDS_PACKAGED_ADMIN_FIXTURE` set to a fresh private directory. After
`ready.json`, run `CordsControllerTests liveDesktopInteractions` with
`CORDS_QT_ADMIN_FIXTURE` pointing to it. Use offscreen QPA and the software
backend. The administrator creates a public channel. The owner creates an
MLS channel and enrolls the independent device. In each channel the
controller receives the member message, replies with a mention, edits,
pins, jumps and reacts. The independent member checks the combined state,
reaction removal and tombstone. The controller checks pin clearance.
The initial development run passed in 189.179 s. Its companion passed
despite a connection-close warning at teardown.

At A the fresh offscreen controller case passed again in 198.986 s,
with both channel types and a clean controller exit. The full
PostgreSQL-backed server library suite passed 85 cases in 232.66 s,
excluding six interactive or child harnesses. The named controller
fixture was run separately.

### Direct Windows package checks at A

The packaged client used the existing test-only stdin unlock path with
an isolated owner vault. Desktop interaction used Computer Use. No
interactive user credentials or unrelated accounts were involved.

- In the public Lobby, Ctrl+V staged a PNG from an otherwise blank
  1536 × 864 Windows Paint selection. Send became available. The draft
  stayed unsent while reacting. After the bounded client closed cleanly
  and reopened with the same vault, the identical generated PNG filename
  returned in the Lobby composer. This covers Windows image paste,
  staging and recovery. The earlier offscreen clipboard delivery test
  retains its own transfer scope. The synthetic image replaced clipboard
  contents, which were not read or archived.
- The verified member image displayed at fit size. Switching to actual
  preview size rendered 128 × 128 pixels and exposed the fit control.
- From the message menu, the owner chose a check-mark reaction. The
  visible chip offered removal. On removal the chip disappeared.
  Independent WSS receipts on December 26 UTC confirmed the state below.
  The recipient retained exactly one original message with its three files.
- The row margin opened the menu on right-click. Pinning produced a count
  of one. Opening the list showed the member message. Selecting it showed
  the pinned and selected markers and a path back to latest messages.
  Right-click directly over selectable text and Shift+F10 after a pin jump
  did not establish a reliable menu opening in that run.
- Windows reported Busy in Notifications. No DND, notification or
  operating-system preference was changed. This verifies suppression
  status only.

| Time UTC | Active reactions | Messages | Attachments |
| --- | ---: | ---: | ---: |
| 22:02:51 | 0 | 1 | 3 |
| 22:04:29 | 1 | 1 | 3 |
| 22:04:45 | 0 | 1 | 3 |

No private logs, identifiers, captures or test credentials are included.
Direct cross-window file-manager dragging remains **BLOCKED** because
the Windows automation interface targets one window per drag.

## Menu verification

Signed revision C `9bc602d1883fc67d1da9de3852ef90b052c49c3c` collapses unavailable
actions. Windows Qt suites passed again (1.62, 72.69, 76.79 and 0.03 s).
The package reopened the existing pin and staged PNG in the same
vault. In the direct Windows GUI, the unrelated member's message had
a compact menu of Reply, React, Unpin, Copy message and Copy message ID.
The reply dialog showed its reference and offered three accounts plus
the option to omit a mention. Composer focus was not identifiable from
the accessibility tree, so the dialog was inspected without sending
text. Full delivery through this dialog remains distinct from the live
controller result.

| C build | Package SHA-256 | Executable SHA-256 |
| --- | --- | --- |
| Windows local package-v05-actions-4.zip | `5f99c68de248ffb4e0d220954f5395805db847a8b87a379644b355c1db42b4d0` | `e93834690bc3eca3fa7aaf56b5c5d1dd9483fdf922054e2b7a172f80cae14998` |
| Linux CI 77 tar.gz | `cb882e63f5fdbb03ca321219efb5d2834e986d11a5d75296496d2e6a54be83ff` | `ba9b594be1b21efd676342951b1b4a83e37882972038e70db224b6473b90af96` |

## Final follow-up

Revision D `da0c6cdc7aeba4a34b0543a3dbb99a3efefbee14` adds a secondary-click handler
directly to the selectable message body. It also avoids duplicating
the account ID as both name and suffix in the mention picker.
The focused Qt test opened the menu with the Menu key, Shift+F10 on
a focused row and a right-click inside the actual text. It confirmed
mouse selection remained enabled. The test passed in 75.956 seconds.
This does not establish focus restoration after every popup transition.

`git diff --check df483f9 HEAD` passed. Workspace-wide
`cargo fmt --all -- --check` remains red with 38 diff locations.
For the touched Rust files, a comparison against the baseline using
the same formatter identified no newly introduced formatting lines.
Unrelated formatting and the pre-existing deletion of
`docs/reports/reports.zip` were left untouched.

**PASS for direct Windows secondary clicks at D.** The restored pin
and staged PNG were visible again. Right-click on the text itself
opened the compact menu. The owner selected the independent account
from the mention list and sent a reply containing an example URL.
The GUI showed the reference, mention and acceptance. At 22:15:53 UTC
the member's WSS receipt showed two Lobby messages and still only
three attachments. The separate PNG was still staged. The author's
menu included Edit, Delete and Preview link. The latter presented
the exact URL, disclosure and Fetch once. No external fetch was
approved. At this revision website results and attachment previews
still used a dialog. Inline presentation is a subsequent change.

The second fixture was kept alive for these direct tests and later hit
its 40-minute timeout while idle. **Fixture teardown failed** on that
run. The earlier independent receipts and controller exit were recorded
before timeout. The first companion exited successfully.

Windows local D passed four Qt suites in 1.67, 70.58, 74.64 and 0.14 s.
[Forgejo 78](https://pubcode.archuser.org/8etech/cords/actions/runs/78/jobs/0)
job 3703 passed all four Linux Qt suites and produced artifact 738.
Revision and checksum verified. The isolated Linux launch produced the
same picker PNG as C and exited cleanly.

| D build | Package SHA-256 | Executable SHA-256 |
| --- | --- | --- |
| Windows local package-v05-actions-5.zip | `c366ed88f6437899f242b52faf7527927f8a7848a03255dbc8ded342ce139b21` | `533abc27b814da9c221277eda3241b1a02bd39300cd7cb070b704dd3e7495547` |
| Linux CI 78 tar.gz | `c191805b90639e1151b74c0a937e36a0dbb1a667ad034719699554d0389b04c1` | `91284cf21e37294b84deabf7075c1fc45bc36e0542a477d268bb22e650faf6f7` |

## Publication and remaining gates

**CI recovered.** [Forgejo 75](https://pubcode.archuser.org/8etech/cords/actions/runs/75/jobs/0)
at A and [76](https://pubcode.archuser.org/8etech/cords/actions/runs/76/jobs/0)
at B failed preparing the uploader. Jobs 3700 and 3701 both reported
DNS failure resolving `code.forgejo.org` before repository checkout.
Neither produced a Linux package. The later implementation push triggered
[run 77](https://pubcode.archuser.org/8etech/cords/actions/runs/77/jobs/0)
at C. Job 3702 passed all four Qt suites and published development
artifact 737. No runner network, DNS, storage or signing configuration changed.

**Linux AMD64 CI package PASS for startup.** Artifact 737 passed ZIP
integrity, exact source revision and tarball SHA-256 sidecar checks.
The executable is 64-bit x86 ELF. With fresh state under Ubuntu WSL,
D-Bus and offscreen Qt, it rendered the 1180 × 760 account picker
and exited normally. The first wrapper had a trailing carriage return
after capture. The corrected wrapper passed in a second fresh directory.
The screen explicitly warned that OS lock events are unconnected.
This does not establish interactive Linux messaging or KDE alerts.

The earlier [acceptance record](desktop-administration-and-attachments.md)
still applies within its original scope. Live Windows alert delivery,
activation, mute, lock and DND transitions and KDE Plasma delivery are
separate from classifier tests. The Windows integrated installation
still requires a designated disposable host and authorized SSH path.
Keep backend restart during transfers, prior approval gates, macOS,
physical ARM64, Raspberry Pi OS and openSUSE ARM64 separately **BLOCKED**.
The original account-worker incident remains **OPEN**. Live MLS enrollment
and subsequent operations did not reproduce the stop. The run loop exits
on startup failure, stop or command-channel closure, with an outer panic
handler. No incident evidence identifies one of those paths. Passing
the synthetic panic cleanup test does not establish a cause.
