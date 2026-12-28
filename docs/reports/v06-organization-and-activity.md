# Cords v0.6 channel organization and live activity

28 December 2026, Windows AMD64 workstation, UTC−05. **Development
verification only. Production acceptance withheld.** Continues the
[navigation ledger](v06-conversation-navigation.md) at
`baf18debe9de460a1e56898b19394eac88799518` and implementation
`b71cd34f50a3859b89bfa74c9e8d8e55ed09cbb5`. Retain previous scoped
attachment, draft, deployment, channel authorization, outgoing lifecycle
and WSS verdicts at their recorded revisions.

## Signed source and packages

- `315342502f0317544aaa52aacb13bf45a59fcbde` implements shared organization,
  private collapse, availability and public typing. Local Windows build.
- `95dc5f2532d3f1e4ae2014294e77b6ea772c2171` limits replacement snapshots
  to changes visible to the reader. Server, regression and ADR changes
  only. No desktop source differences. Verified both Pubcode development
  refs at this revision. No release tag or production publication.
- [Forgejo 89](https://pubcode.archuser.org/8etech/cords/actions/runs/89)
  reported cancelled at run level as the follow-up landed, despite job
  3731 logging four passing CTests and upload 747. Excluded from the verdict.

| Artifact | SHA-256 |
| --- | --- |
| Local Windows AMD64 org-release-2 ZIP | `4c4edc733db3c9ca2b119109d6c9550ef933257d1d401674d28486aba25addfd` |
| Windows Cords.exe | `62768e1f6dd96c5380fbed610b834204666b949c47e53a031fc255127db423b1` |
| Forgejo Linux AMD64 artifact 748 ZIP | `6ee531dab4ec143984882c9446c1a26dc8a938c7b9a9d430ea4df2e1b41c6139` |
| Linux distribution tar.gz | `2488235cdadeab350b40c4a36812474dfcda152f31468459cf65f60ac17a9ba4` |
| Linux bin/Cords | `e671e3fa4d2e3110a552cbdc2cf8552fc66289b09e7dee9e69f0eb96fa6f3a94` |

**Windows build and startup PASS.** Qt 6.10.3 Release. QML controls,
native media, native controller and row filter passed in CTest. Verified
348 ZIP entries, CRC and PE AMD64. Seven isolated empty-registry commands
with SDK paths removed measured 356.83 ms median and 2655.57 ms maximum.
Deployment warned about dxcompiler, dxil and VCINSTALLDIR. Physical GPU,
clean Windows installation and interactive package operation remain open.

**Linux CI and offscreen package startup PASS.**
[Forgejo 90](https://pubcode.archuser.org/8etech/cords/actions/runs/90)
ran job 3732 using the act-22.04 AMD64 image. All four CTests passed.
Matched the API commit and source receipt to the server follow-up.
Verified ZIP integrity, tar checksum and ELF architecture. Extracted
the package into a fresh WSL session without Qt SDK paths. Inspected
the 1180 × 760 account picker, including its OS lock warning. Bundled
Qt Multimedia and FFmpeg resolved. XCB dependency inspection used
existing isolated distro libraries. PipeWire symbols were unavailable.
Seven empty-registry commands measured 36.06 ms median and 37.63 ms
maximum. No physical desktop, sound or automatic OS lock verdict.

## Product and compatibility decisions

[ADR 0022](../adr/0022-navigation-and-live-signals.md) extends the
[privacy rules](../adr/0021-ephemeral-signal-privacy.md). The signed
features are independent. Without them the client retains ordinary
channel navigation and messaging. Existing clients can keep their flat
lists. Mixed-version interactive qualification remains open.

- In server settings under Channels, managers create, rename, reorder
  and remove categories, and place a channel before another or last.
  Removal returns channels to the ungrouped list in order. Display
  categories never inherit or change permissions. PostgreSQL migration
  202612280001 adds a singleton layout. Apply it before server startup.
  It does not advance the independent action-reader gate. The server
  requires current ManageServer, checks route and placement visibility,
  and serializes revision-checked edits. A stale editor must review
  and retry. The global revision can reveal that an edit occurred.
- Each reader receives readable routes only. Empty categories remain
  editable by managers. Other readers see no empty headings. Favorites
  stay above groups and count once. Collapsed headings aggregate unread
  and mentions for the remaining visible children. Filtering searches
  the underlying channels even when collapsed. Collapse, favorites and
  sharing choices stay in the account vault for the pinned server.
  Limits are 100 categories and 1,000 active channels. Larger servers
  fall back to flat navigation and cannot edit organization.
- Live activity has separate opt-ins for the selected server and each
  writable public channel. Members and profiles show available or
  unknown. Silence cannot establish offline, and there is no last seen
  or inferred idle state. Typing comes from actual composer edits.
  Stop on clearing, submission or leaving. No transport for MLS typing
  until a reviewed loss-tolerant MLS mechanism exists. Both core and
  relay reject sending it as public activity.
- The dedicated WSS subprotocol uses the existing events path. No history
  cursor, offline queue, notification or durable activity record. The
  UI updates activity separately from timeline snapshots. Deadlines use
  monotonic time, up to six seconds for typing and 60 for availability.
  A null reply cannot extend a deadline. An inaccessible change must
  not cause a replacement snapshot. Network timing remains observable.
  The development cap is 64 live sessions per process, eight per
  account. No distributed presence or capacity qualification.

## Verification boundaries

**PASS for the exercised development paths.** Synthetic accounts, isolated
loopback TLS and PostgreSQL. No operational server, personal vault,
Discord workflow or OS preferences used for these tests.

- 112 default Rust library tests passed across client core (47),
  protocol (27), Qt bridge (17), server core (17) and storage (4).
  Reran the 17 server tests after the privacy fix. Ignored procedures
  are excluded. Coverage includes malformed frames, stale serials,
  oversized row sets, simulated expiry, duplicate rows, ordering,
  private search, drafts, notification suppression, failed worker
  cleanup and migration checks. Clippy completed with warnings including
  function length and style in new code. Checked new Rust modules with
  rustfmt. No repository-wide lint clearance.
- Five additional live integrations passed against the revised server
  in 140.62 seconds. An ordinary peer could not see the MLS-only group
  before enrollment. Tested moves, rename, local collapse across vault
  reopen, removal, unchanged MLS epoch and subsequent decrypted history.
  Concurrent owner and administrator writes from revision six produced
  exactly one winner and both clients converged at seven.
- Independent clients checked default silence, opt-in, typing expiry
  without a stop, explicit stop, disconnect, reconnect without replay,
  opt-out, wrong route, foreign server and wrong account filtering.
  Two certified devices produced one availability entry. Dropping the
  typing device left the other available. Raw TLS clients tested send
  denial, read denial, rejection of public signals on MLS and a null
  response to a hidden typing stop. Starting those sockets concurrently
  avoided expiring an idle test connection during sequential handshakes.
  Other live tests covered WSS authorization, MLS exclusion and fresh
  enrollment, plus public and encrypted interactions across reopen.
- Test-only follow-up `7ee94c1f592fcc9b8f142b0718bda0f2e161abdc`
  extended the live client integration. A send override was denied
  while peer typing was visible. Both live links closed, typing cleared,
  and after synchronization the member retained availability without
  typing permission. The extended run passed in 81.80 seconds after
  waiting for the previous test executable to exit so Windows could
  relink it. No application or package change.
- Two further real Qt bridge worker tests passed in 40.99 seconds,
  exercising admission review and live role metadata over TLS. The
  original enrollment worker termination is **OPEN**. No historical
  cause established by these runs.
- Windows **offscreen Qt PASS**, 48.227 seconds on the revised server.
  Two independent controllers and the real QML shell exercised category
  creation, a controller move with automatic peer update, three unread
  and one mention, private collapse, favorite promotion and removal,
  and expansion. Enabled sharing with the native controls. A keyboard
  edit appeared on the peer, Enter cleared typing, and vault lock cleared
  navigation and removed availability. The test waits for live capability
  readiness after cached vault restore. The SDK warned about a missing
  font directory. No interactive packaged GUI or screen-reader verdict.

## Performance

Same Release offscreen software workload as the previous ledger. Synthetic
10,000 posts, 1024 × 768 capture, poller stopped. Excludes transport,
persistence and sustained live activity. No inference about physical frame
rate or a production latency budget.

| Workload | Earlier median / p95 ms | Current median / p95 ms |
| --- | --- | --- |
| 20 overlapping 300-row pages | 67.26 / 81.09 | 60.87 / 76.78 |
| 40 draws with transfer progress | 1.55 / 2.10 | 1.43 / 2.04 |
| 20 alternating 100-row switches | 48.48 / 54.45 | 43.39 / 47.88 |

## Roadmap and gates

Organization and optional live signals have implementation and targeted
development coverage. Search, navigation, private read positions, mentions,
drafts, theme and existing offline explanations retain their previous
scope. No public receipts or cross-device read synchronization added.
Multi-server use with muting, accessible security warnings, full keyboard
and screen-reader operation, desktop preferences, sustained large-list
load and independent privacy review remain open. No roadmap checkbox
promoted.

The disposable server fixtures exited normally. Verified zero other
client sessions before stopping each private test database and confirmed
both stopped. The Qt workload warned it could not remove a temporary
directory. No forced deletion, backend restart, shared infrastructure
change or approval bypass.


**BLOCKED** gates remain separate for backend restart, integrated Windows
provisioning without an authorized target and SSH path, packaged Windows
administration, native Windows alerts, representative Linux DND and
notification delivery, physical drag and drop, physical ARM64, Raspberry
Pi OS, openSUSE ARM64, macOS and prior approval-gated procedures.
