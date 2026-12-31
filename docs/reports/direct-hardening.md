# Direct continuity hardening

31 December 2026. **Development pilot only. Independent review and production
acceptance withheld.**

Application `80ceb7a3c5ee71e002a251154bc164bb93a85574` (tree
`8ed8b5ac4b94b497346c483d90a5480699dc2156`) follows signed application
`e62b7f66bbe968e63a411eebb02d65a5f3649bd9` and [previous evidence](direct-continuity.md)
`5009cad546753a48edbd8315fd3b57c7fd2bdefa`. Prior scoped verdicts stand.

## Operator and enrollment changes

Use [ADR 0028](../adr/0028-direct-enrollment-evidence.md), the existing
[account linking procedure](direct-device-delivery.md#compatibility-and-use)
and matched development builds. Production defaults still omit the
courier. Use `cords-server-core/direct-pilot`, signed `dm-lineage-v1`,
`CORDS_DIRECT_DEVELOPMENT=1` for linking controls and the complete migration
sets including SQLite `202612310002_lineage.sql`. PostgreSQL is unchanged.
Do not downgrade or reset the vault, reuse a KeyPackage, mix old readers
with moved additions or copy a root to the joining installation.

1. Both original devices and all current leaves need the correct courier,
   current membership, valid bindings and continuous account histories.
   Certify the new device's verified public key and register it independently
   on the active courier. Missing generations at that server still stop
   admission. Never authorize from the latest certificate alone.
2. After a move, on the original installation open the conversation and
   choose **Devices → Export enrollment evidence**. Transfer the result
   privately to your own verified installation. It exposes past ciphertext,
   file references, timing and device and courier relationships. It contains
   no decrypted messages, providers, file keys or root material. Avoid
   shared clipboards. No prior segment goes to the new courier.
3. On the linked installation select **Prepare after a move**, supply the
   evidence, then return the resulting package privately to the original
   device for **Add to conversation**. The existing ID-only flow remains
   for unmoved conversations. Retrieve an outstanding package by ID.
   Missing retained contacts or a proof larger than 512 KiB blocks export.
4. Every client requires the device-signed Add to bind the same prior
   digest. The linked device checks the earlier signed frames, device
   authorization and revocation sequence, unanimous decisions, scope,
   epoch, matching offer and post-Welcome roster. It skips pre-join
   applications. It cannot independently decrypt earlier vote commitments.
   Existing members must still verify them. The new courier can verify
   current registered credentials and eligibility. It cannot attest to
   another courier's private history.

## Decision and failure review

| Condition | Required recovery and observed test |
| --- | --- |
| Alternative destination | While one opening was active, both accounts and their linked devices authenticated at a second candidate. The original initiator and peer both failed to start a competing route. The alternative stored zero pairs. |
| Missing voter | Three votes out of four could not activate. Wait for the voter or have the original initiator sign a withdrawal before deciding. A connected non-voter can still advance the source before voting. A divergent prefix refused the move. |
| Ambiguous receipt | A simulated successful hash receipt without persisted delivery left the draft pending. Only verified readback of the actual frame, or the signed withdrawal in retained evidence, completes a submitted decision. Explicit retry delivered once. |
| Lost vote and unavailable destination | Suppressed the response after accepting a vote. Reopened the vault with the destination returning HTTP 503. Three retries failed with sends still frozen. Restoring the service allowed exact retry. No timeout transition exists. This is a bounded outage simulation. |
| Eligibility loss | Disabled a destination membership after the fourth vote. Activation failed. Signed withdrawal survived restart. The disconnected voter could read the cancellation only after membership was restored. Local status loss cannot establish global revocation. |
| Missing previous courier | Disposed the prior TLS listener between successful moves. Identical complete prefixes and all current voters allowed the next transition. Missing source history requires the source or independent authenticated recovery. |
| Missing anchor or decision | No substitute signer. Loss of the deciding installation or withholding a final decision can cause an indefinite stall. There is no safe automatic fallback. Permanent hardware loss was not simulated. |

The process fixture ran four exits for **each** of opening, voting,
withdrawal and activation. A child exited without unwinding at each
boundary. Each next process unlocked the same vault, then the parent
reopened it after the final exit. The database and HTTPS endpoints stayed
live. Neither a backend restart nor power loss is implied.

| Exit | Expected durable state |
| --- | --- |
| Before save | No network effect. Initiate again from accepted state. |
| Sealed, before POST | Exact pending frame and advanced provider. Retry only. |
| Acknowledged, before readback | Still pending. Resubmit identical bytes and verify the stored record. |
| Installed | Continue from the accepted transition. Never rewind the provider. |

The four-leaf test then revoked a linked device after two successful
moves. It enrolled a generation-four rootless replacement on that same
courier after the earlier generation-two enrollment and generation-three
revocation. Bad signature, missing segment and mismatched offer digest
were rejected. The replacement was offline during Add, reopened with
zero prior posts, sent a verified new post, and lost refresh and send
after removal. A remaining sibling received the next message. The separate
competing Add test reconciles a lost receipt and a conflicting prefix.
An enrollment racing the final decision across partitioned servers,
permanent loss of an anchor and arbitrary correlated failures remain open.

## Performance and storage

Release profile on the Windows AMD64 workstation, authenticated HTTPS,
real OpenMLS, separate vaults, a private PostgreSQL 18 cluster on WSL
loopback and disposable courier listeners. Two installations of one account
send in pairs for 20 rounds following two activated moves. Five rounds
include concurrent uploads of 300,001 bytes each. Measure sender wall time
through verified readback, including upload if present. The lagging peer
then reads all 40 messages in three pages and verifies every download byte
for byte. The next 20 pairs are text, each followed by an immediate
recipient refresh and count assertion. Pair delivery includes both sends
and receiver persistence. No DMs were sent to unrelated services.

| Release run | Text p50 / p95 ms | Files p50 / p95 ms | First 40 ms | Catch-up ms | Deadlocks |
| --- | ---: | ---: | ---: | ---: | ---: |
| Starting application | 162 / 173 | 274 / 284 | 3604 | 63 | 0 |
| Full transcript authentication, instrumented | 156 / 179 | 261 / 269 | 3464 | 62 | 0 |
| Incremental, focused two-case run | 154 / 172 | 249 / 261 | 3364 | 58 | 0 |
| Final Rust, broader suite | 151 / 161 | 242 / 249 | 3242 | 59 | 0 |

The first two comparisons used successive working builds. The focused run
preceded the final private inbox labels. The broader run at `80ceb7a`
overlapped desktop work. Treat differences as observations. There was no
change to database lock semantics. The earlier 109 s debug observation
cannot predict optimized throughput. The focused run logged 92,192 frame
bytes at post 40. Posts 41–80 took 122 / 169 ms per send and 155 / 202 ms
per pair through recipient delivery (lower median / nearest-rank p95).
The corresponding final figures were 122 / 162 and 153 / 193 ms.

- In the focused first 40, 80 transcript checks had a median 311 µs,
  compared with 1,198 µs with full verification. There were 40 MLS
  encryptions (median 90 µs), 40 peer decryptions (89 µs), 80 roster
  checks (820 µs) and 80 vault writes (3,956 µs). Catch-up used 2,933 µs
  for 40 decryptions, 1,687 µs for signed transcript validation and
  3,672 µs to persist. The transcript timer covers structure, prefix
  comparison and signatures together.
- The larger costs were the authenticated request paths. Median middleware
  wall time was 16.932 ms over 80 direct reads and 62.490 ms over 40 POSTs.
  These include transactional policy and database work. They are concurrent
  durations and cannot be added to derive elapsed time. They do not isolate
  SQL execution, network delay or lock waits. No change to lock granularity
  is justified by these data alone.
- The focused process reached 117,870,592 bytes peak working set and 9.14
  sampled CPU seconds across 44.30 s. That includes in-process clients and
  server, excluding PostgreSQL and child workers. No separate per-service
  resource attribution. No additional acquired waits above the 100 ms log
  threshold during the focused load. Across the private cluster through
  that run, 22 such acquisitions peaked at 382.214 ms. No deadlocks.
- Read pages remain bounded at 16 frames. The vault supplies a previously
  verified prefix. Compare actual bytes, scope and contacts before skipping
  older signatures. Reject changed bytes. The courier skips hashing unrelated
  signatures when looking for an identical retry. The history endpoint still
  parses a whole segment, signatures for fresh enrollment still require
  replay, and search and projection still scan retained local history.
  The view pages 24 visible posts. No archival or unlimited-history claim.

Continuity segments on matched upgraded peers allow 256 ordinary records.
Six additional removal slots and byte reserves protect exclusion at capacity.
Keep 64 on legacy agreements, the 4 MiB row cap, 16 routes, four outstanding
requests and eight moves. Attachments keep the independent quota and pinned
origin. A closed or unavailable old courier can prevent retrieval permanently.
Existing copies cannot be recalled. Raising the global route limit still
requires aggregate vault budgeting, indexed heads and an archival design.

## Reproduction

Use an isolated empty test database and a private `CORDS_TEST_DATABASE_URL`.
The fixture provisions and mutates disposable data. Use the following
environment only with the explicit fault-injection test build. The worker
exits 73 intentionally. Never deploy a fault-enabled binary.

```sh
CORDS_DIRECT_LOAD=1 CORDS_DIRECT_GROWTH=1 CORDS_DIRECT_TIMING=1 \
CORDS_DIRECT_CRASH_MATRIX=1 cargo test --release --offline --locked \
  --features cords-client-core/fault-injection -p cords-server-core \
  --lib desktop::direct:: -- enforced_roles::attachment \
  --ignored --test-threads=1 --nocapture
```

Use the filters `direct_pair_tls direct_unanimous` in place of the two
suite filters for the focused run. For timing, collect `direct_us` samples
between `load begin` and `load committed`, then separately to
`load synchronized`. Keep counts and durations only.

The final broader run passed in 88.78 s. Fourteen entries include seven
direct scenarios, six channel attachment controls and the process helper
which does nothing outside child mode. The matrix separately verified
all 16 child exit codes. Standard Rust library regressions passed 130
tests across seven crates. 89 were ignored by default. The protocol
tests include the [independent Add vector](../../test-vectors/direct-lineage-v1.json)
and reject removal of the signed ancestry field. Formatting passed for
changed Rust files.

The server also passed a default-feature check. Clippy completed with
warnings, including pre-existing lint debt and direct code size/style
warnings. This is not a warning-clean build.

A final isolated repeat of the signed Rust workload without crash workers
passed in 26.50 s (114,339,840 bytes combined peak working set and 6.59
sampled CPU seconds). First 40 in 3,218 ms, text 151 / 159 ms, files
245 / 252 ms, catch-up 57 ms and 92,185 stored frame bytes. The next
40 delivered in pairs at 167 / 203 ms through receiver refresh. A separate
50 ms sampler overlapping the latter part of this trial observed 64
samples with a waiting backend, at most one simultaneously. No long
acquisition was added during the measured burst. The full cluster log
including overlapping builds and injected failures ended at 150 long
acquisitions, maximum 462.481 ms, no detected deadlock. These observations
cannot establish behavior under sustained production concurrency.

## Native and packaged evidence

Final signed native follow-up `f2502e8ea8197316de7f8b6f349c16299b35a76f`
(tree `96f5bdaae6296a817086fe9d5397cc8c8623113f`) changes QML and its
controller test only. The client now distinguishes pending move actions,
offers private enrollment evidence, identifies the required courier
offline, and classifies verified unread messages, mentions and attachments
inside the unlocked inbox. This classification makes no OS delivery claim.
The native picker uses a generic type. Matching channel-style filename
hints now select the viewer. Rust still verifies downloaded bytes, bounds
the decode and validates media. No URL, sound device or microphone fallback.

- Local Windows 11 AMD64 Qt 6.10.3 MSVC Release. Both builds passed four
  CTest suites. A live offscreen controller run on the first build exposed
  a stale delegate reference during media replacement and incomplete
  shortcut registration. The follow-up guards teardown, binds the standard
  Find sequences and bounds the display height to leave room for playback
  controls. A new isolated live controller run passed in 16.589 s with
  software video conversion and neither QML warning.
- Independent synthetic accounts used consent, MLS establishment, WSS
  updates, reply, keyboard Find, reaction, rootless linking, file upload
  and verified text save. The linked client received both additional
  media attachments. The sender's live view decoded a six-second synthetic
  MP4 and silent PCM WAV. Both began paused and muted. Play, video frame,
  audio duration and pause were checked. The service confirmed four
  file associations and no tested plaintext sentinel or filename in
  relay frames. Removal and vault locking followed. This is offscreen
  controller evidence. No claim of audible playback or a voice call.
- The locally installed Windows package with the SDK offscreen plugin
  and fixture CA unlocked the synthetic vault and showed two unread DMs
  and the lobby image. Windows lock events were unavailable (error 87).
  The final ZIP contains 264 entries, verified against the installed
  files, with CRC, PE AMD64 and migration checks.

- [Forgejo 100](https://pubcode.archuser.org/8etech/cords/actions/runs/100)
  and [Forgejo 101](https://pubcode.archuser.org/8etech/cords/actions/runs/101)
  each passed 4/4 Linux native tests on
  `ghcr.io/catthehacker/ubuntu:act-22.04` linux/amd64. Verified artifact
  757 at the Rust revision and 758 at the final client revision against
  source SHA, ZIP CRC, packaged tar checksum, ELF machine and migration.

- The final CI package unlocked a private copy of the synthetic Windows
  vault in Ubuntu WSL under a network-isolated namespace and private D-Bus.
  It rendered two unread DMs, the cached lobby and the reconnect prompt
  with remote file actions disabled. Executable and FFmpeg dependencies
  resolved. XCB inspection used staged libraries. PipeWire and OS lock
  events were unavailable in this offscreen environment.

### SHA-256

| Development artifact | SHA-256 |
| --- | --- |
| Local Windows hardening-2 ZIP | `479ed4b8085141d6c954d846f221d2d0530d6c1ad42bce9eb0d373f2789d9a90` |
| Windows hardening-2 Cords.exe | `f1f4761fe0b96cfbd6594c168b31b94dbb276b3514a1de87c388961bbbd71320` |
| Local Windows hardening-3 ZIP | `1bf9ebc095469793cfac92d841fbb82306733642df5008d7392269f85bb901b6` |
| Windows hardening-3 Cords.exe | `77709fb9f38d71763b9cf1fac8a86b9071a8fcf553a1c6b8e5afc7cb91985385` |
| CI ZIP 757 | `7ae82ae7dfe67359f08e3bf46a30ae83a7811f4cf7d7a8cdfcc153b547ba65eb` |
| CI 100 Linux tar.gz | `4248d4d3804c5f14ae9f8b2af1464f3324f9ca3848f08eaf175c2bc164ceae36` |
| CI 100 bin/Cords | `249a5cb9d891c97af285db3e08100b4be5ffb3ad79b6eb84e8a490db5849f60b` |
| CI ZIP 758 | `7a533c046a822909307b2eda72c008aefce5a62e3e15f53b5a19c4d8ad654d72` |
| CI 101 Linux tar.gz | `b9ff42e4b5639bd5b81b224dfaada6f93ac133f7d9b5ed437b08239ba4529bfc` |
| CI 101 bin/Cords | `28460f3d7ac91376baa0402045ba72a2e017a675bd9e045b9f6b3c16eebe1e07` |
| SQLite 202612310002_lineage.sql | `ae20cb53d2a030b7922269cf2737183adf15f58bff904cc4e800654a3f41c403` |

## Independent review and acceptance gates

The safety argument assumes intact vaults, an uncompromised root, honest
non-cloned authorized signers, verified out-of-band linking and validated
server pins. A courier can censor, reorder, partition or present stale
records. Clients require the signed prefix and exact scope, independent
authorization checks, matching MLS state and signed decisions. A receipt
or server count by itself is insufficient. A compromised anchor may sign
conflicts. No cross-courier transparency service or consensus exists.
Replay protection depends on retained state. Rewinding an installation
or restoring an old signing snapshot is outside the supported model.
A new leaf cannot audit hidden historical plaintext or prove global
freshness. Review metadata disclosure, recovery of outstanding packages,
key expiry during historical verification, simultaneous revocations,
conflicting final decisions and aggregate storage before activation.

**BLOCKED** pending independent review and broader acceptance. No manual
packaged UI verification this pass. Interactive enrollment, unavailable
courier recovery, cancellation, retry and system notification behavior
remain separate gates. Preserve encrypted typing restrictions, the open
account-worker defect, backend restart, Windows deployment and prior
hardware, macOS, Raspberry Pi OS and openSUSE ARM64 gates. Both disposable
fixture servers and the private PostgreSQL cluster were stopped.

Voice remains gated by continuity and review under ADR 0023. Muted playback
tests do not exercise MLS signaling, WebRTC, TURN credentials, explicit
call consent, microphone activation, duplex media or capture teardown.
No new call transport or access to the user's microphone.
