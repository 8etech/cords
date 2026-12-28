# Cords v0.6 foundations and v0.5 stabilization

27 December 2026, Windows development workstation (UTC−05). **Development
evidence only. Production acceptance withheld.** This supplements
[v0.5 maturation](v05-maturation.md) and preserves all earlier scoped
Linux and Windows attachment, channel authorization, deployment, WSS,
draft and outgoing lifecycle verdicts.

## Source and packages

- Parent evidence `f31c7443499295deda18d06d9f8ddbe5e45df819` follows implementation `f0c8bfbbe04bc4ee62d3ee346681e4c9112d80e9`.
- Signed implementation `c8c3b878ed3a46ca77bbb141f1513d1c0e66abec` was fast-forwarded to both Pubcode development branches and checked with `git ls-remote`. The evidence branch subsequently advances by the documentation commit. No release tag, stable distribution or OCI publication.
- Windows AMD64 is a **local** MSVC release build with Qt 6.10.3.
  Linux AMD64 is the **CI** development artifact from
  [Forgejo run 87](https://pubcode.archuser.org/8etech/cords/actions/runs/87/jobs/0)
  (run ID 1079, job 3728, artifact 745). The job passed including
  QML lint and four native CTest suites. No main or tag trigger was used.

| SHA-256 subject | Digest |
| --- | --- |
| Windows portable ZIP, 348 entries | `b81c372ee227352cdef7d215ea4035124ca224a78457dd261cb729f6304b1ff1` |
| Windows Cords.exe | `9445d4eb0315e51eb9b674de144910946c2ba33d4dca962afaf6b9f18c37794d` |
| Linux CI download ZIP | `a5093737f86bb0249bd357e8649356c6c739d29817c136ffd9324939c9e582f2` |
| Linux distribution tar.gz | `5c77e758526c1c31f06e6e1dac93b94160e70cc1907d4ad2a071ea1cd37886f9` |
| Linux bin/Cords | `22134cf90c6029095e2becbe7a851282c6d3789b99af5f52901ba9deb77f3005` |

Both ZIP integrity checks and executable architecture checks passed.
The extracted Linux distribution matched the CI checksum and its source
receipt matched the full implementation hash. These are development
artifact checks. No production artifact signature or clean-VM claim.

- Windows package **PASS, limited startup**. With SDK and developer
  paths excluded, seven empty-registry `--list-accounts` invocations
  succeeded, median 374.65 ms and maximum 2315.18 ms. Packaging warned
  about unavailable dxcompiler, dxil and VCINSTALLDIR. Graphics and
  runtime completeness on another machine remain open.
- Linux package **PASS, offscreen startup and dependency check**.
  Fresh WSL state, isolated session bus, Qt SDK variables unset. Inspected
  the 1180 × 760 account picker capture. The app explicitly warned that
  OS session-lock events were unavailable. Multimedia and FFmpeg libraries
  resolved from the distribution. The XCB dependency check used the
  existing private distro libraries. PipeWire symbols were unavailable.
  Seven empty-registry runs measured 36.35 ms median and 36.81 ms maximum.
  These timings measure the registry command, not first interactive paint.

## Private reading state

[ADR 0019](../adr/0019-private-read-positions.md) applies. Acknowledgements,
pending post IDs, direct mention sequences and the optional saved place
are inside the existing authenticated account vault. No public receipts,
new wire capability, plaintext activity index or remote read-state service.
Upgrade starts with no backlog for previously cached messages. Newly
received, verified history counts even when the client is in the background.
Cross-device synchronization remains open.

- Server badges aggregate readable channels only. The navigation list
  shows unread or direct mention counts. The first unread post breaks
  visual grouping and is labelled for assistive technology.
- First unread (Ctrl+Shift+U) and first direct mention (Ctrl+Shift+M)
  show surrounding messages. Replies and pins use the same anchor.
  Newer pages retain an overlap. Latest returns to following the thread.
- Mark as read applies through the snapshot's last incoming post across
  pages. A concurrent later arrival survives. Opening, OS focus, changing
  servers, jumping and refreshing never mark anything read. Alerts, mute
  and Do Not Disturb are separate. Only structured mentions count.
- One local saved place per channel can be changed or cleared from
  message actions. It survives acknowledgement and does not affect
  shared pins or another member. Accepted deletion clears the target.
- Verified access loss suppresses the count and return point. Previously
  read positions are preserved for restoration. A newer enforced policy
  invalidates stale channel hints. Removing a server discards its index.
- In Discord's designated test server, Mark Unread on an existing synthetic
  post exposed a channel indicator and separate jump and acknowledgement
  controls. Jumping preserved the marker. Mark As Read restored the
  original state. No post, upload or change to permissions or preferences.
  Cords uses an independent saved place for revisiting an already-read post.

## Attachment storage and media

The minute-based collector still locks a single eligible reservation at
a time and attempts at most 16 objects per tick. A failed filesystem
removal leaves metadata and quota intact, advances the in-memory sweep
past that object and reports failure for retry. Successful removal
precedes metadata deletion. A subsequent sweep handles missing files.
The lock remains held while filesystem work runs off the async executor.

- Four waves of 48 isolated reservations exercised expired partial
  uploads, cancelled uploads, retained metadata after association loss,
  leftover staging files and missing directories. In wave one the 16
  oldest entries were deliberately unusable. Later objects were reclaimed
  while those entries stayed charged. The fixture repaired only its own
  synthetic entries and verified zero rows and directories each cycle.
  An initial test exposed a cursor carrying successful deletions into
  the next cycle. The corrected sweep advances only on failure.
- A bounded fault injected a storage-full error after seven bytes in
  each of 32 staged writes. No partial chunk or staging file remained.
  Retry succeeded and a subsequent failed write left the winner unchanged.
  This tests the actual temporary-file path without filling a volume.
- Separate TLS tests exercised concurrent global and per-account quota
  reservations, send revocation and real attachment handoff racing
  reclamation. This does not establish an arbitrary orphan scan, real
  filesystem or database exhaustion, crash durability of the backend or
  a long-running production soak.
- Oversize files avoid an unavailable small-file preview action. Save,
  explicit large-media loading, verified decoding, cancellation and retry
  remain available as applicable. Space and Return control a focused
  inline surface. Seek controls identify audio or video and the filename.
  [ADR 0018](../adr/0018-reader-requirements-and-media-budgets.md) still governs
  media limits and reader compatibility. No external website lookup was
  made. Local synthetic card and opt-out checks do not supersede the
  previously recorded external certificate failure.

## Verification

**Implementation and automated functional checks passed within the following
scopes.** Live Qt checks use a separate offscreen Windows test executable,
Rust account workers, isolated vaults and an independently running member
on loopback TLS/WSS. They do not establish a packaged end-user GUI verdict.

| Check | Result |
| --- | --- |
| Locked library tests on the signed source | 107 passed across client (44), protocol (25), bridge (17), server (17) and storage (4). The default selection excludes 79 ignored cases. |
| Focused storage and live client/server selection | 8 passed in 94.17 s including the bounded write fault already in the library suite. Seven normally ignored PostgreSQL tests selected explicitly. |
| Windows release build | Four CTest suites passed. Final QML lint target passed with no reported QML warnings. An earlier link collided with a running controller test. Rebuilt after both processes exited. |
| Native activity and media, signed source | 22:08 local, 6 passes including test setup and teardown, zero failures or skips in 30.082 s. Public channel 3 unread, 1 mention. Server 4 unread. Both jumps preserved counts. Mark left only the encrypted channel's single post. Saved place still navigable, then cleared. Lock emptied both lists. |
| Inline media | Public image and video, switch to MLS, release old surfaces, muted WAVE playback and pause, cancel and retry a large video, three loaded surfaces, video frame and seek, lock teardown. Software conversion. |
| Desktop administration | 22:06:28 local, pre-final controller build passed in 216.853 s. Administrator created a public channel, sent, created, edited, reordered, assigned and removed a role, changed read/send overrides, and was refused retirement. Owner exercised encrypted enrollment, exclusion, new enrollment and retirement. Independent member receipts included fresh content and excluded the intervening message. |
| Desktop interactions | 22:06:14 local, pre-final controller build passed in 178.328 s. Public and MLS reply, edit, pin, jump, reaction add/remove and delete with member projections. |

The last two live controller runs used the preceding local working tree
before the final role delegate lint fixes, string reuse adjustment and
additional test assertions. They have no separate signed revision. Do not
attribute a packaged administration verdict to the final binaries.
The signed-source live tests repeated the unread, media and privacy cases.

The server selection covered the four attachment cases described above
plus the write fault, `interactions_across_public_and_mls_history`,
`policy_loss_completes_real_mls_removal_and_requires_fresh_enrollment`
and `independent_tls_clients_admission_mls_multiserver_departure_archive_and_burn`.
The last test kept another server selected, disconnected a WSS subscription,
reconnected after a missed encrypted post, synchronized twice and reloaded.
Counts progressed from one to two, stayed at two through selection and
dropped to one when marking only through the older snapshot. Public and
MLS histories retained a saved place over vault reopen and cleared it on
verified deletion. Wrong account and server scopes were rejected.
Authorization loss hid the affected route and refused acknowledgement.
Re-enrollment restored the old pending position without granting intervening
history.

Targeted Clippy with tests and no dependencies completed with warnings
including 35 client, 84 bridge and 68 server lib-test warnings, including
duplicates. Strict workspace lint and formatting remain open. No broad
formatting pass. The harness reported Qt test font and temporary directory
warnings, software conversion and some connections closing before an HTTP
message completed. All selected final assertions passed. Synthetic fixtures
completed their stop assertions. The private PostgreSQL 18 cluster had
zero other sessions and was stopped and verified inactive. Raw logs, test
credentials, captures and disposable directories stay outside Git.

## Responsiveness measurements

Release probes on the development workstation under varying load.
The history test reopened a vault with 1,001 rows including sequence ties.
It traversed twelve overlapping forward windows and rejected a foreign
route anchor. Selection remains scoped and authenticated. This measures
data loading separately from UI layout and frame pacing.

| Measurement | Result |
| --- | --- |
| Vault reopen | 73.52 ms |
| 100 authenticated rows, 21 samples | 1.079 ms median, 1.498 ms p95 |
| 300 authenticated rows, 21 samples | 2.706 ms median, 3.218 ms p95 |
| 1k / 10k / 100k projected actions, median seal | 0.114 / 0.930 / 13.796 ms |
| Same projections, median restore | 0.280 / 3.028 / 33.262 ms |
| 1k / 10k / 100k unread posts, median seal | 0.077 / 0.856 / 9.265 ms |
| Same sizes, 1,000 activity summaries total | 0.098 / 0.104 / 0.112 ms |
| Windows controller process, live activity and media | Peak working set 214,818,816 bytes. Last periodic sample 144,961,536 bytes. Short run only. |

The synthetic 100k projection sealed to 5,297,853 bytes and the independent
100k unread index to 4,700,767 bytes. The latter indexed every 50th post
as a mention. Ordered mention sequences avoid a full scan on every badge
refresh. The seal probes exclude SQLite commit and other account state.
At the upper end the full rewrite deserves further profiling with real
account traffic. No segmented migration was introduced. A split would
need atomic cursor, hidden-action and acknowledgement updates plus
authenticated migration, recovery and rollback tests.

Run the three client probes with `CORDS_MEASURE_HISTORY=1` for that process.

```sh
cargo test --locked --release -p cords-client-core --lib -- projection_scaling unread_scaling history_windows_are_bounded --include-ignored --nocapture --test-threads=1
```

The JPEG XL release probe used the same codec source in six fresh test
processes. Run `release_first_frame_cost` alone with test-only
`CORDS_TEST_JXL_WORKERS` set successively to 4, 2, 2, 4, 4, 2.
Four workers compiled in 1.046–1.242 s with 323–416 MiB sampled process peaks.
Two workers compiled in 1.961–2.166 s with 238–252 MiB peaks. Warm median
decode was 0.667–0.728 ms across runs. Keep the existing four-worker cap
for now. The lower peak costs nearly another second on first use. The
probe does not change runtime limits or establish a sustained memory bound.

## Independent gates

The Windows account worker now distinguishes roster processing, navigation
storage, failure recovery and view refresh without logging credentials or
message bodies. The original termination remains **OPEN**. A successful
enrollment run and the existing injected panic regression cannot establish
its cause.

Full packaged Windows administration, integrated Windows provisioning
without a designated disposable target and SSH path, native Windows alert
delivery, a representative KDE Plasma session with known DND state,
cross-window file-manager drops and clean-machine execution remain
**BLOCKED**. No system preference changes. Audible output, hardware
decoding and interactive scrolling under sustained network transfers
remain unverified in this run. Retain the separate backend process-restart,
macOS, physical ARM64, Raspberry Pi OS, openSUSE ARM64, infrastructure
and prior approval gates. No attempt to retry previously blocked recursive
cleanup. No operational host changes. Neither roadmap milestone is closed.
