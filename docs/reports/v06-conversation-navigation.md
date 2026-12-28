# Cords v0.6 conversation navigation

28 December 2026, Windows AMD64 workstation, UTC−05. **Development
evidence. Production acceptance withheld.** This extends
[the foundations ledger](v06-foundations.md) at
`92b178f7440585d3787ec37ccef097e4d29f4729` and implementation
`c8c3b878ed3a46ca77bbb141f1513d1c0e66abec`. Retain all earlier scoped
Linux and Windows attachment, draft, channel authorization, deployment,
WSS and outgoing lifecycle acceptances at their original revisions.

## Source and packages

Signed implementation `b71cd34f50a3859b89bfa74c9e8d8e55ed09cbb5`.
Verified both Pubcode development refs at that revision before the
evidence commit. No release tag or production publication.

| Artifact | SHA-256 |
| --- | --- |
| Local Windows AMD64 ZIP, find-release-3 | `c816ea5ba5417f375cd7b1fa543007402c962c223c7de560cb7a68d627860849` |
| Windows Cords.exe | `0c8230c8971e75ed54c0a58a779f9ce09bbee3ea833fc70079217074e8af9145` |
| Forgejo Linux AMD64 artifact 746 ZIP | `6ce4e0764c6b4b4b4adea30f58a3692e81a2253391fd2af9e491027d77a85754` |
| Linux distribution tar.gz | `f972b89faf86f80cc274cc5fbb6d456dafdeecff52957085f1b4f0e61fea66e8` |
| Linux bin/Cords | `ac68300b0b8000df6f6d597639b5b943951530bb974a9a591a1add3018548772` |

Windows **PASS for build and startup**. Qt 6.10.3 Release, four CTest
targets passed. Checked 348 ZIP entries and PE AMD64 identity. Seven
isolated empty registry commands with SDK paths removed measured 328.11 ms
median and 2660.02 ms maximum. These are process and registry timings.
Deployment warned about dxcompiler, dxil and VCINSTALLDIR. No physical
GPU or clean-machine claim. Only the optional C++ test changed between
this package build and signing, to require measured byte progress during
scrolling. Relinked and exercised that test separately.

Linux **PASS for CI and offscreen package startup**.
[Forgejo run 88](https://pubcode.archuser.org/8etech/cords/actions/runs/88)
ran job 3730 on the act-22.04 AMD64 image. All four CTest targets passed.
Verified artifact ZIP integrity, full source receipt and API revision,
distribution checksum and ELF architecture. The extracted package ran
in a fresh WSL session with Qt SDK variables unset. Inspected the 1180 ×
760 account picker capture. It warned that OS lock events were unavailable.
Bundled Qt Multimedia and FFmpeg resolved. The XCB dependency check used
existing isolated distro libraries. PipeWire symbols were unavailable.
Seven empty-registry runs measured 35.17 ms median and 36.45 ms maximum.
This does not exercise physical display, audio or OS lock integration.

## Navigation and search

[ADR 0019](../adr/0019-private-read-positions.md) still governs reading
state. [ADR 0020](../adr/0020-local-conversation-search.md) defines
unlocked local search. No server lookup, plaintext index or network
query for matching posts. Eligible public and MLS posts must be accepted and present in
authenticated local history. Revocation takes effect when learned.
Disconnected clients cannot know about undelivered changes.

- Ctrl+F filters the page. Enter opens history search with the text.
  Ctrl+Shift+F opens it directly. Scope covers this channel or readable
  channels on the current server. Filter by the current account, a result
  author's ID, pins or posts with files. Results show context and local
  history limitations. Enter jumps to the post with surrounding history.
  No attachment download is required for filtering.
- The Rust worker yields between batches of 64 rows. Each page holds up
  to 32 hits. The current route comes first, then channels by name, with
  newer posts first per channel. Matching uses Unicode lowercasing and
  substring search. There is no cross-server or archive-wide search.
  A completed page can require refresh after new arrivals. Permission
  loss or a changed action projection invalidates the session.
- Ctrl+K prioritizes mentions and unread conversations. Filter servers,
  channels, saved places or favorites. Favorites sort first in the
  channel list and persist in the local sealed reading state. Arrow keys,
  Enter and Escape operate the finder. Scope changes and lock clear it.
- A single Discord comparison in Codex Parity Test showed a server-named
  search box with sender, channel and content filters. Escape dismissed
  suggestions. No query or message sent. Cords uses explicit local scopes
  and an attachment filter. No Discord assets were used.

## Functional evidence

**PASS within the following scope.** Windows Release Qt controller
tests used the offscreen software backend, real Rust workers and isolated
TLS clients. This is separate from interactive packaged GUI acceptance.

- The ordinary controller suite reported 26 passed and 10 opt-in skips
  including setup and cleanup in the pass count. The isolated activity
  run reported six passed including setup and cleanup. Three unread
  Lobby posts, one direct mention and four server-wide posts were
  observed. First unread, first mention and saved-place navigation did
  not acknowledge activity. Marking the channel left one unread on the
  server. A second account posted over the live connection while the
  reader was browsing. The anchor and visible row count held. Latest
  exposed exactly one additional post. Only Mark as read cleared it.
- The favorite moved to the top. A channel-scoped file query returned
  no hits. Expanding to this server located the MLS post in a different
  channel, jumped to its ID and retained its unread count. Ctrl+K put
  the unread route first. An author-filtered public hit matched the
  expected mention. Lock cleared hits and both navigation models.
- Real inline image, muted MP4 and WAV loading, seeking, cancellation,
  retry, simultaneous media and lock cleanup passed. The optional
  scrolling test captured 20 frames with actual viewport movement in
  290 ms as the large inline download went from 2% to 5%. Short software
  render sample only. A website title was supplied in memory with the
  vault opted out. No new external website request.
- The live administration controller used separate owner, administrator
  and member vaults. Public creation, real delivery, role create, edit,
  reorder, assignment and removal, read/send Deny, Allow and Inherit,
  MLS enrollment, removal, re-enrollment and retirement checks passed.
  Independent member WSS receipts on 28 December UTC showed two public
  entries at 15:26:33, the route absent at 15:26:53 and two entries
  again at 15:27:12. The MLS route had two entries at 15:28:25, was
  absent at 15:28:45 and returned at 15:29:22 with the fresh post and
  no excluded-epoch post. No manual member synchronization trigger.
  This exercises controller commands and a Rust member observer.
  It leaves direct packaged role editing and screen-reader tests open.
- 109 default library tests passed across client core, protocol, Qt
  bridge, server core and storage. Six additional PostgreSQL integrations
  passed, including independent TLS clients with WSS catch-up, role loss
  and MLS exclusion, and public and MLS interactions. Checked original
  text invalidation, author and account isolation, edited pins, deleted
  targets, saved places, favorites and restart. Cache tests cover tied
  sequences, pending rows, paging and a damaged authenticated record.
  Existing failed SQLite commit, interrupted cleanup, migration, vault
  and draft recovery tests passed. Clippy on the development tree
  reported warnings. No warning-free claim.

## Storage pressure and failure isolation

Cancelled and expired tiny objects could consume staging metadata even
when live-upload and byte ceilings left space. As a development policy,
charge all unassociated reservations through committed reclamation.
Refuse new reservations at 128 per account or 4096 globally under the
existing serialization lock. Preserve eight usable slots and the prior
byte ceilings. Associated messages stay outside this staging count.

Two same-account requests raced for one remaining staging slot. One won,
the other received HTTP 429. Replaying the winner recovered the same
manifest. Additional synthetic metadata for another uploader exercised
the global staging ceiling. Both scopes admitted a new request after
collection. The independent two-account byte race, failed-reclamation
sweep and send-revocation regressions passed. No real volume exhaustion
or backend restart. These bounds still require operational sizing.

## Workload measurements

Release x64. Timings are observations on this workstation. They do not
establish an interactive frame budget. For the optional
`conversationWindowWorkload` test set `CORDS_TEST_NAVIGATION_COST=1`,
`QT_QPA_PLATFORM=offscreen` and `QT_QUICK_BACKEND=software`.
The test feeds the production QML and list model from 10,000 synthetic
posts, processes UI events and captures the 1024 × 768 window. The
controller poller is stopped. Timings exclude transport and storage.

| Draw workload | Before, median / p95 ms | Final, median / p95 ms |
| --- | --- | --- |
| 20 overlapping 300-row pages, both directions | 105.70 / 127.05 | 67.26 / 81.09 |
| 40 scroll draws with synthetic transfer progress | 1.36 / 1.92 | 1.55 / 2.10 |
| 20 alternating 100-row channel switches | 104.68 / 113.95 | 48.48 / 54.45 |

The baseline used the same working tree workload before deferring
message menu, reply and mention controls and fixing the height binding.
The final sample ran alongside a disposable administration fixture.
Both samples preserved the viewport when newer activity was signalled.
Paging and switching still take multiple frame intervals. Scroll timing
did not improve. Retain list virtualization without pooling delegates
that could retain private accessible text. A search page no longer
requires a full conversation refresh. No persistence migration.

Release core probes, four passed. Run with `CORDS_MEASURE_HISTORY=1` and
`cargo test --locked --release -p cords-client-core --lib -- projection_scaling unread_scaling history_windows_are_bounded local_search_pages --include-ignored --nocapture --test-threads=1`.

| Probe | Result |
| --- | --- |
| 10,000 accepted posts, 313 matching pages / absent query | 92.55 / 78.31 ms total |
| Vault reopen | 75.70 ms |
| 100 / 300 authenticated history rows, median | 1.01 / 2.65 ms |
| Same windows, p95 | 1.80 / 3.25 ms |
| 1k / 10k / 100k pending, seal | 0.097 / 0.992 / 11.425 ms |
| Same sizes, 1,000 summaries total | 0.092 / 0.101 / 0.158 ms |
| 1k / 10k / 100k interactions, seal | 0.113 / 1.598 / 12.706 ms |
| Same sizes, restore | 0.288 / 4.477 / 33.317 ms |

The 100k unread and action indexes sealed to 4,700,784 and 5,297,853
bytes respectively. Sealing excludes SQLite commit. The 10k search
probe covers one route. Many-route scans with realistic permissions,
sustained media traffic and assistive technology still need profiling.

## v0.6 reconciliation

| Requirement | Current boundary |
| --- | --- |
| Notifications, mentions, mute and DND | Mention counts and notification privacy regressions passed. OS delivery remains separate. |
| Read state | Private per-installation recovery and explicit acknowledgement. No cross-device sync or public receipts. |
| Search and jump | Active readable public and MLS history tested. Incomplete local history disclosed. Packaged interaction remains open. |
| Organization | Favorite ordering, unread priority, quick switch, pins and one saved position per channel. Shared categories and custom ordering remain open. |
| Typing and presence | [ADR 0021](../adr/0021-ephemeral-signal-privacy.md) specifies exposure, consent and expiry. No transport or preference controls enabled. |
| Drafts | Prior scoped acceptances retained. Revision-aware handoff and composer isolation tested. |
| Keyboard and accessibility | Search, focus, navigation, menus and labels improved. Full mouse-free operation and screen-reader acceptance remain open. |
| Trust, delivery and failures | Existing recovery, Nginx identity separation and offline paths retained. Search exposes incomplete history and stale scope. Comprehensive UX acceptance remains open. |
| Preferences | Existing theme, sizing and control regressions passed. Full desktop preference matrix remains open. |

No release checklist promoted. Multi-server use with end-user silencing,
independent search privacy review and accessible security warnings still
need end-to-end acceptance. The original account-worker stop remains
**OPEN**. Injected failure cleanup and phase diagnostics passed. The
enrollment exercise cannot identify the historical cause.

The disposable server fixture exited successfully. Checked zero other
client sessions before stopping the isolated PostgreSQL cluster and
verified it was down. No backend restart procedure was exercised.
Qt warned about temporary directories it could not remove. No recursive
cleanup attempted. Preserve private fixture boundaries. **BLOCKED** gates
include backend restart, physical ARM64, Raspberry Pi OS, openSUSE ARM64,
macOS, integrated Windows provisioning without an authorized disposable
target and SSH path, packaged Windows administration, native Windows
alerts, representative Linux DND and notification delivery, physical
desktop drag and drop, and earlier approval-gated procedures. No
operational host, shared storage or OS preference changes.
