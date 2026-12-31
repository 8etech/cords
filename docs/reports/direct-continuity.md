# Direct conversations across couriers

31 December 2026. **Development pilot only. Production acceptance withheld.**

Signed application `e62b7f66bbe968e63a411eebb02d65a5f3649bd9` (tree
`c4927879590d6e24df54df48bbde2e6e650da0ac`) builds on
`6731ee2add3e6732cddc1f9823c8e158e7032fcf` and [prior evidence](direct-device-delivery.md)
at `3056a968e2e992244d64a95820abcdab6eba289e`. Earlier component verdicts stand.

## What changed

[ADR 0027](../adr/0027-unanimous-courier-handoff.md) extends the development
pilot. Independent protocol and security review remains open. Use matched
clients and disposable servers with `cords-server-core/direct-pilot`. Default
builds omit direct handlers. Keep the [linking procedure](direct-device-delivery.md#compatibility-and-use)
and `CORDS_DIRECT_DEVELOPMENT=1` for device controls. Retain PostgreSQL migrations
through `202612300001_direct_blobs.sql`. Include the new SQLite reader fence
`202612310001_unanimous.sql`. Do not mix client versions or roll back a vault.
Signed discovery adds `dm-unanimous-v1` and `dm-pages-v1`. Older transcripts
remain readable. New moves require device delivery. Only new
`request_continuity` agreements offer explicit mentions.

1. Synchronize every device and finish outstanding submissions and files.
   Each current MLS device joins the same unused destination. On that server
   the original initiator chooses **Move to selected server** first. A device
   verifies the complete destination roster against its local MLS leaves,
   device authorizations, courier bindings and encrypted history commitment.
   Each additional device must independently approve there.
2. Voting pauses that device's sends. The inbox shows the tentative courier
   and approval count. Wait for offline devices. The initiator can choose
   **Finish move** after all votes and a fresh eligibility check. The group,
   conversation ID and local history continue. The destination receives no
   earlier segment or historical file copies.
3. Before a final decision, **Cancel move** signs a withdrawal. Other voters
   resume only after verifying it. Retain the advanced MLS state and exclude
   that destination from reuse. For an ambiguous submission use **Retry** on
   the same server. Never switch routes based on elapsed time. An outstanding
   final decision precludes the opposite decision. A missing receipt, lost
   anchor or inaccessible destination can still stall delivery indefinitely.

The inbox sorts local favorites first, pages up to 24 posts at once and
searches local history. **Save draft** and **Resume draft** preserve reply
or edit context separately from the composer. An explicit mention on a
reply is inside MLS and validated against the other account. The recipient
gets a local label. No additional OS notification disclosure is enabled.

Historical files identify the required origin. **Switch to original server**
selects that pinned courier for authorized, verified retrieval. An unavailable
origin can make a file unavailable indefinitely. Closing a conversation or
revoking a device elsewhere cannot be assumed to reach former couriers.
Apply revocation separately there. No automatic cross-server notices,
remote erasure or recovery of pre-enrollment keys.

## Live verification

Independent synthetic vaults, private PostgreSQL, loopback HTTPS and WSS.
No production accounts. The test suite uses real MLS. The four independent
[wire examples](../../test-vectors/direct-unanimous-v1.json) exercise canonical
framing and Ed25519 with opaque sample MLS fields.

- Two accounts with one linked installation each reached epoch 3. Missing
  destination membership blocked opening. A non-initiator without a proposal
  could not open another route. Three approvals out of four could not activate.
  A late source send produced a divergent prefix. The fourth voter refused
  the move. The initiator lost the withdrawal response, retried and restored
  delivery after verification. The abandoned destination could not be reused.
- On a second destination, the fixture deactivated one linked membership
  after all votes. Activation failed. The test restored that membership only
  to read the signed withdrawal. This models lost eligibility. Simultaneous
  cross-courier cryptographic revocation remains unverified.
- Two further destinations activated in sequence. The prior test listener
  stopped between moves. All participants had matching local prefixes.
  Concurrent original and linked senders delivered messages. A later real
  device revocation and MLS removal denied the linked client refresh. A
  remaining sibling received the next post in the three-device group.
  Pre-admission text remained absent on a late joiner.
- The two-device case exercised lost opening and activation responses,
  restart, refusal to withdraw a pending activation, retained favorites
  and original-courier file verification after two moves. The separate linked
  case covered competing enrollment, saved mention reply recovery, interrupted
  upload and download, two staged files, retry and exclusion. Channel
  attachment controls included quota serialization, live revocation,
  cleanup, unsupported servers, foreign bindings and authenticated transfer.
- An earlier fixture tried to authenticate a later-generation replacement
  without intervening authorization and revocation records. Admission failed
  with HTTP 400. The four-device exercise used complete device chains.
  Adding a fresh leaf after migration remains disabled. A new Welcome alone
  cannot establish the preceding chain.

## Bounded history and contention

Each history request rechecks admission. Each page carries at most 16 frames.
The first response fixes the upper bound for a refresh. Check offsets, counts,
scope and the accepted prefix before verifying the assembled signatures and
processing MLS. Account for serialized frame bytes with 8192 bytes reserved
for closure within the 4 MiB segment. Keep 64 application or change records
per segment, 16 routes, eight completed moves, eight withdrawn destinations
and separate attachment quotas. PostgreSQL still reads the whole segment.
Clients retain sealed history. Repeated verification and search still cost
more as the conversation grows.

Observed waits on exclusive role-policy reads prompted a narrower lock.
The courier transaction now holds shared policy locks through the actor and
contact eligibility checks and commit. Policy writes and separate session
preflight keep exclusive access. Membership, account, pair, quota and object
serialization remain in place.

For a disposable test database set `CORDS_TEST_DATABASE_URL` privately
and `CORDS_DIRECT_LOAD=1`. Run from the repository root.

```sh
cargo test --offline --locked -p cords-server-core \
  --config 'profile.test.package.cords-server-core.debug=1' \
  --lib desktop::direct:: -- enforced_roles::attachment \
  --ignored --test-threads=3 --nocapture
```

Twenty rounds of two concurrent sends from the same account's original and
linked installations followed two completed moves. There were 30 text posts
and ten posts with 300,001-byte encrypted files. The lagging recipient
caught up on 40 messages in three pages. All ten downloads matched byte for
byte. Send time includes uploads and local work. Catch-up excludes downloads.
Latencies in milliseconds use the lower median and nearest-rank p95.

| Debug run | Text median / p95 / max | File median / p95 / max | All sends | Catch-up | Frame bytes | Deadlocks |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| Earlier exclusive policy reads | 4120 / 4994 / 5144 | 8798 / 9519 / 9519 | 114106 | 2769 | 92199 | 0 |
| Application revision | 4049 / 4794 / 4827 | 8518 / 9324 / 9324 | 108695 | 2617 | 92178 | 0 |

These debug runs overlapped and had different surrounding workloads.
They do not isolate the effect of locking. Throughput on the final run was
about 0.37 posts/s. Latency remains high. The entire final 13-case process
peaked at 206,450,688 bytes working set with 555.33 CPU seconds at last
sample. The separate earlier single-case process reached at least 117,825,536
bytes. These figures exclude the database. Across the private cluster's
mixed test log, PostgreSQL recorded 835 acquisitions after long waits
(100 ms logging threshold, maximum 734.551 ms), with zero detected deadlocks.
A separate 330-second sampler recorded nonzero lock waits in 404 of 1321
samples, peak 10. These are cluster observations across overlapping
experiments. The sampler ended before the last run finished.

**Regression verdict.** The explicit live run passed all seven direct and
six attachment tests in 379.63 s. Standard library runs passed 129 tests
across client, crypto, identity, protocol, Qt bridge, server and storage.
88 were ignored by default, including cases exercised explicitly above.
Default server check succeeded. Clippy completed with warnings. Earlier
Windows debug test attempts overflowed the 2 MiB test stack. Nested futures
were boxed and the test harness used an 8 MiB stack matching the native
worker. No increase to the production worker stack.

## Native verification and provenance

**Windows AMD64, local Release.** Qt 6.10.3 with MSVC 2022 on Windows 11.
The package used the client sources in this application revision before the
final server-only lock change. ZIP CRC, 263 installed entries, AMD64 PE and
the migration were checked. Four CTest suites passed, covering QML, native
media, the controller and row filtering. The initial QML build caught an
invalid Page Up handler. The corrected build uses the general key handler.

The separate offscreen Release controller case `liveDirectPair` passed
in 79.956 s against a live pre-lock-change fixture. It exercised independent
accounts, a rootless installation, profile initiation, consent, encrypted
setup, reply, search, reaction, unread state, linking through the typed API,
no pre-join posts, sibling delivery, a clipboard image and a text file,
Return to send, inline image display, saved bytes, revocation and vault lock.
The fixture checked two associated files and absence of the sentinel and
filename from relay frames. An installed package startup with the test CA
and offscreen plugin available showed two unread DMs and a channel image.
The offscreen session reported Windows lock registration error 87.

**Linux AMD64, CI development artifact.** [Forgejo run 99](https://pubcode.archuser.org/8etech/cords/actions/runs/99)
on the application SHA passed 4/4 native tests. Job 3765 ran on
`ghcr.io/catthehacker/ubuntu:act-22.04` for linux/amd64. Verified artifact
756, archive CRC, revision, tarball, executable and SQLite migration.
In WSL Ubuntu, isolated networking, private D-Bus and offscreen software
rendering, the extracted client unlocked a copy of the synthetic Windows
vault, displayed two unread DMs and the cached channel, reported the
unreachable service and disabled server-only file actions. Executable
and media dependencies resolved. XCB dependency inspection used staged
libraries. PipeWire and OS lock events were unavailable.

These are packaged startup and controller checks. Interactive packaged
acceptance of migration, device management, keyboard focus, transfer
cancellation and retry, and inline audio and video on both platforms
remains open. No external notification or actual call transport was tested.

| Item | SHA-256 |
| --- | --- |
| Local Windows direct-release-continuity-2.zip | `e5efd073fcff6d6086ac7df35144ee829160f6aa3cba4903099cfc76041f91d5` |
| Cords.exe | `df1f40a30dcd2f83f4a5861bfc57443ad0fff3b347b63b4d34b61baadddbd7e6` |
| Forgejo ZIP 756 | `7f989a293c234035e089df40e587d55c60a8aa09c322d3f7e10313935e2ede92` |
| Linux development tar.gz | `1fc5d11d2859e1c86194208ae56cecaed5330075ffc2883fde2dffd4e0b7afdf` |
| Linux bin/Cords | `61e3d8b2c541bc1dfae9ab92eeb611004e30fd34535cb569d1e2bd3da657d995` |
| SQLite 202612310001_unanimous.sql | `8cfa9a0441676d80af5004706bb83cb32f44da4965ccc5fab34ec4340901b344` |

## Remaining gates

- A competing choice without the initiator fails closed. Further tests
  must cover competing live destinations, prolonged loss of a destination
  during a decision, crash injection at every durable transition, offline
  voters, concurrent revocation during partitions and loss of an anchor.
  No timeout-based fallback. Recovery can require the original participants
  and destination to return. No cross-server consensus claim.
- The segment, route and history limits still constrain long conversations.
  Post-move Adds require continuity of authorization evidence. Private OS
  notification classification, broader organization and interactive native
  acceptance remain incomplete.
- Keep one-to-one voice gated on continuity and review. Retain the existing
  MLS signaling, WebRTC, scoped TURN, consent and media lifecycle requirements.
  Encrypted typing stays disabled. Keep the original account-worker termination
  open. The debug test stack overflow is separate.
- Preserve prior deployment, channel authorization, WSS, attachment and
  outgoing lifecycle verdicts. Backend restart, OS notifications, outstanding
  Windows deployment, macOS, physical ARM64, Raspberry Pi OS, openSUSE ARM64
  and approval-gated infrastructure procedures remain separate gates.
