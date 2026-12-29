# Everyday navigation, offline behavior and audio output

December 28–29, 2026. Development builds only. **Production acceptance withheld.**

This extends the [organization ledger](v06-organization-and-activity.md)
at signed `e59584702787ae902debc62963dc59b7beac06a5`. Retain the earlier
scoped channel authorization, Linux deployment, WSS, outgoing lifecycle,
draft and attachment acceptances. No release tag or change to production.

## Decisions and roadmap

[ADR 0023](../adr/0023-ephemeral-mls-and-audio-boundaries.md) keeps
encrypted typing **disabled**. Dropping MLS chat generations to carry
ephemeral traffic would leave gaps for offline clients. Retaining typing
history would violate the privacy requirement. The separate ephemeral
MLS group described there remains a review candidate. The binding to
current authorized devices and parent epoch, freshness, replay bounds,
loss recovery, cost limits and approval remain gates. No new wire feature,
plaintext fallback or server migration.

| v0.6 requirement | Evidence and remaining work |
| --- | --- |
| Alerts, mentions, mute and DND | Private suppression tests pass. Counts remain visible when collapsed. Windows reported busy with alerts enabled, previews off and DND off. No forced interruption. Representative Windows and Linux OS delivery still needed. |
| Read state | First unread and counts survive local reopen. [Read positions](v06-foundations.md) are private to the installation. Cross-device convergence remains open. |
| Search and jump | Retain [local public and MLS search](v06-conversation-navigation.md) over permitted history, including incomplete-history handling. Packaged workflows and independent privacy review remain open. |
| Organization | A manager can distinguish duplicate labels by position and mode, place channels, and cancel a named removal with focus restored. Edits survive a failed submission. Client-specific favorites and collapse state remain separate from shared order. Mixed versions and broader interactive coverage remain open. |
| Typing and availability | Opt-in public typing expires within six seconds and availability within sixty. Observed loss of read or send access clears typing consent. Offline clients cannot detect a denial that was entirely missed. No presence history. |
| Drafts | Keep the established vault-scoped text and attachment behavior. Rechecked account, server, channel, permission and offline composer states. |
| Keyboard and accessibility | Channel focus, filter handoff, Home, End, arrows, collapse, menu focus, status descriptions, slider contrast and primary focus improved. Real assistive technology, keyboard security prompts and interactive popup verification remain open. |
| Trust and failures | Offline enrollment and sharing labels reflect actual connection state. Direct connection failures have actionable messages. Other failures retain their detail. No verification policy changed. |
| Preferences | Native theme, text scale and focus tests plus a session-local output control. Full desktop preference matrix remains open. |

The combined multi-server navigation and muting scenario, independent
search privacy review and accessible security workflows still prevent
v0.6 release acceptance. No checklist promotion.

**v0.7 groundwork only.** Settings → Audio controls the existing inline
player's speaker and volume. The controller holds device IDs only for
the unlocked session, mutes on observed output changes and resets on
lock or account change. It never adjusts system volume. No microphone
access or calls. The [relay baseline](../protocol/rework-baseline.md)
and ADR 0007 still require two-account MLS DMs, device authorization,
blocking and courier continuity before one-to-one voice signaling.
WebRTC, scoped TURN, persistent voice channels and group media trust
remain open. No parallel relay.

## Independent sessions and regressions

- At `815cf434f14546e02fbf3fcf3b27714ab838c0ee` the Windows Release
  offscreen administration test passed in 293.399 s. A separate member
  observed the following through WSS on December 29 UTC. Public Garden
  had two posts at 00:47:22, disappeared after Deny by 00:48:16 and
  returned with two at 00:48:36. MLS Sequoia had two posts at 00:49:56,
  disappeared by 00:50:18 and returned at 00:50:59 with three, including
  the fresh message and excluding the post sent during removal. Covered
  role operations, policy inheritance, explicit overrides and rejected
  unauthorized retirement. This is controller integration evidence.
- The initial five library runs passed 112 tests, excluding ignored
  cases. Seven additional PostgreSQL and TLS tests passed, including
  concurrent administrator edits with one revision winner, sibling
  sessions, live policy rechecks, roster exclusion, admission and real
  account workers. Send denial cleared typing on both live connections.
  Restoration required a new opt-in while availability stayed independent.
  `a2305cc50bd6876e241496d7edf0db7d75c1c8cd` extended the test for
  hiding the last readable child and restoring its private collapse state
  without restoring consent. The rerun passed in 94.50 s. Readers retain
  hidden IDs only in bounded vault state. Only current groups can appear.
- At `1913e3428b0a37325f496d8b6fbc47954a03e57a` the live Qt organization
  test passed in 49.615 s. At
  `a633788ddc9da3f7b0afe4dbf316c9de60f0aab3` it passed in 46.737 s.
  The owner created a category, selected a destination and moved Lobby
  by keyboard. The second controller updated automatically. Escape
  cancelled deletion and returned focus. Collapse preserved three
  unread and one mention. Favorites remained private. Shift+F10 opened
  the anchored menu with the first item selected. Escape restored focus.
  A keyboard edit appeared as typing on the other client. Enter cleared
  it. Lock removed navigation and withdrew availability.
- Final packaged source `0389d5fc86c4744b5fb757a6fc9d6297643b9409`
  passed 49 client and 17 bridge library tests, two manual probes ignored.
  A real HTTPS loopback refusal omitted the URL. Certificate, outer trust
  recovery and permission contexts were preserved. The late-activity
  regression verifies that a disconnected account never displays stale
  readiness, allows withdrawal and prevents new offline opt-in.
  Manual sync updates the same health record as background refresh.
  Recovery against a restarted backend remains untested.
- The original enrollment worker failure remains **OPEN**. Injected
  worker failure cleanup and the live roster runs passed. No historical
  cause established. No attribution to playback or connectivity errors.

## Windows AMD64 packages

Local Qt 6.10.3 Release builds. Each ZIP had 348 entries, clean CRC and
an AMD64 PE. QML controls, native media, controller and row filter passed.
The deployment tool warned about dxcompiler, dxil and VCINSTALLDIR.
No Windows CI publication or clean-machine qualification.

| Build and revision | ZIP SHA-256 | Cords.exe SHA-256 |
| --- | --- | --- |
| m6-release-3 · 815cf43 | `c4146fd1651c1df0b8ad012534234eb8e0c8baef91fc9e6352110f3c2ad45053` | `d8b75a53f75e80370acf3f33651a102959a3d5ae64b2a0250cac33aaa89eaf30` |
| m6-release-4 · 1913e34 | `af8290275e3a5d371c74281e160d8339aaa83b29dda6571a89254eb6be333284` | `c495d3bae25ba7faf79ed8eb60355e7831352f66f28296cf4cc1134c672a778c` |
| m6-release-5 · a633788 | `21721232b96c7bcb359040c9969d027e4b99c20cae3d4373cc77e33737c60e71` | `d8f3d453972294f4d2cdd35f02675849668f89140d35d7c389b745e08e2f9c6e` |
| m6-release-6 · 0389d5f | `6492dada2c6a0338f3216c077727908f72890176240ad3fcc9935df4323cb34f` | `685559b486199831502a7e087f7c1ab088fb43a1166eb8e7baaa2fb692cb14a8` |

**Interactive, scoped.** On build 3 Alt+C focused Lobby. Up and Left
collapsed the category, Right expanded it. The accessibility tree kept
three unread and one mention. Audio exposed System default. Left moved
the volume from 51 to 50. Ctrl+L returned to the picker and removed the
unlocked controls. Build 4 removed the overlapping keyboard tooltip and
showed the focus ring and singular mention label. Neither Shift+F10 nor
Menu produced a verifiable popup in the interactive capture or accessibility
tree. Focus reporting diverged from the visible focus. Keep that procedure
open despite the offscreen test passing. No screen-reader verdict.

**Offscreen, scoped.** Build 5 loaded three members, a ready video,
three unread, one mention and shared availability. Reopening after normal
fixture shutdown kept history, paused availability, offered Reconnect
and removed idle Cancel preview buttons. A raw policy request error
remained. Build 6 on the same vault displayed “Connection refused. Check
that the server is running.” Both runs used the SDK offscreen plugin.
The shipped Windows platform plugin alone timed out with offscreen
requested. The generic offscreen font scan selected unusable symbol
glyphs, so these captures used a private directory of Segoe fonts.
OS lock registration was unavailable offscreen. Separate 150% scale
Qt tests passed across three themes and text scale settings. No physical
speaker hotplug, audible output, GPU or mixed-monitor claim.

## Linux AMD64 packages

Development jobs used the observed act-22.04 AMD64 runner image.
[Run 91](https://pubcode.archuser.org/8etech/cords/actions/runs/91)
passed at 815cf43, job 3740, artifact 749 left undownloaded. For the
following packages the API revision, source receipt, archive CRC,
tar checksum and ELF machine all matched. Four CTests passed per job.

| Run · job · artifact · revision | ZIP SHA-256 | tar.gz SHA-256 | bin/Cords SHA-256 |
| --- | --- | --- | --- |
| [92](https://pubcode.archuser.org/8etech/cords/actions/runs/92) · 3741 · 750 · 1913e34 | `f031c9cccbe1b6a93b033ab7775c84ea4bb9abbc95a22656bc9004ed2fe2f3cf` | `3683f7f52f0cd274dc775fed3704bb9bc8830aca677aeece43931b8a9ffe28a7` | `f697fd809be74b7d0b20e685c843aafabb8365adff599e28ce4b8381c147bdb7` |
| [93](https://pubcode.archuser.org/8etech/cords/actions/runs/93) · 3743 · 751 · a633788 | `d4a5a254772f3bd73b8873d4febb8b73fd7bd4d4a75e293badaa2a7ee3fd5d60` | `bc7206c9a353a4006ed44c09ed07fbb47f69f66dd87dbc312e0fa4ed081baa3e` | `1d38c721e9c866e513b26f5880b6a7855eaf61695946b1b9802292bbb56ea71f` |
| [94](https://pubcode.archuser.org/8etech/cords/actions/runs/94) · 3744 · 752 · 0389d5f | `9ad8640bdcd0ef6a9cbeebf1f39ccacbe537bda669521a5cb7dabc08b26b282c` | `a142c8c799301e6dd1f73c814d0b98c7dd1ec13b6b45e075a7ae003dea94f310` | `5bf456fbce4740ca02b93477de758cef5a61dd4ab1da7e982d17c72441af59c5` |

**Linux offscreen.** Fresh WSL homes with Qt SDK paths unset loaded
the picker. Bundled FFmpeg resolved. XCB inspection used existing
isolated distribution libraries. PipeWire symbols and OS session lock
were unavailable. A private network namespace with a copy of a synthetic
vault restored Lobby, three unread, one mention and cached attachments.
Run 92 incorrectly showed shared availability and Cancel preview while
disconnected. Runs 93 and 94 offered Reconnect, paused sharing and hid the idle
preview controls. The discovery failure explained that the server was
unreachable. No system preferences changed or external link loaded.

## Rendering and boundaries

The 1024 × 768 Qt software workload uses 10,000 synthetic posts with
polling stopped. Four interleaved runs per QML version in ABBAABBA order
used the same current test code and separate builds. Values are ranges
of per-run median and p95 milliseconds. The default offscreen font
warning applies. Excludes live traffic and persistence.

| Draws | A · e595847 median / p95 | B · 1913e34 median / p95 |
| --- | --- | --- |
| 20 overlapping 300-row pages | 56.13–60.36 / 64.18–70.13 | 54.18–57.14 / 62.68–68.76 |
| 40 transfer scrolls | 1.27–1.46 / 1.74–2.23 | 1.33–1.51 / 1.82–2.11 |
| 20 alternating 100-row switches | 38.86–57.79 / 44.78–62.14 | 52.95–56.52 / 59.89–64.59 |

Switch times varied. These samples cannot establish a speedup or a
physical frame-rate budget. Earlier unpaired runs of B ranged from
41.73 to 61.67 ms median for switches.

Test-only `d92d965edd84b3f624b33041a2f9fb049e09e5ff` replaced an
assertion unwrap in the refusal regression. The targeted rerun passed.
The CI branch stays at the packaged application revision. Targeted
Clippy completed with warnings. Workspace formatting remains red with
53 differences outside the changed hunks. No broad reformat. Qt reported
some temporary directory cleanup failures. No forced deletion. Test
listeners exited normally, including the last fixture despite early TLS
connection closures. Verified zero other clients before stopping the
private test database and confirmed it stopped.

**BLOCKED** independently where the required fixture, desktop or approval
is absent. These include backend restart, packaged Windows administration,
integrated Windows provisioning without a designated target and SSH path,
actual Windows alerts, representative Linux DND and OS delivery, physical
file-manager drops, clean machines, macOS, physical ARM64, 64-bit Raspberry
Pi OS, openSUSE ARM64 and all earlier approval-gated procedures. No change
to shared infrastructure, signing policy or OS settings.
