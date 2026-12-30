# Live direct conversations and courier continuity

30 December 2026. **Development only. Production acceptance withheld.**

Signed application `8ae10ebead7716a967809c69c9f1f55839aa0b47` (tree
`9d41f86f34b0b4971cf884e06e0ad7db701ff557`) follows [the initial pilot](direct-pair-pilot.md)
at `d8c72e410d7b4f023c93e1de593c44f31486afde` and evidence
`cc4b362d9fbc013e5734c7aa987a4942f7fd87af`. This report tracks incremental
checks. Earlier channel, attachment, deployment and WSS verdicts stand.

## Compatibility and operator limits

Use matching development clients, disposable vaults and couriers built with
`cords-server-core/direct-pilot`. Ordinary servers omit the handlers.
[ADR 0025](../adr/0025-direct-synchronization.md) extends the signed
`dm-pair-pilot-v1` capability with `dm-pair-heads-v1`, `dm-pair-actions-v1`
and `dm-pair-cutover-v1`. Older clients cannot read new action routes.
Existing text agreements stay text only. Established groups that predate
provider isolation stay on their original courier. Use matching migrations
including `202612290002_direct_providers.sql`. Keep the current authenticated
vault intact. Never rewind an MLS snapshot to recover a failed operation.

- WSS carries an existing reauthorized activity hint to the peer without
  a DM identifier, content, count or read receipt. On activity, connection
  and periodic repair, the desktop checks the corresponding HTTPS inbox
  heads. Counts only schedule work. Full pulls authenticate the frame
  prefix and MLS content. Refresh still checks equal-length transcripts.
- Initiate from a member profile, verify the fingerprint and courier, then
  request contact. Accept or decline explicitly. The initiator finishes
  setup. Arrivals update automatically. Retry remains explicit on failure.
  New conversations support replies, author edits and a thumbs-up toggle
  using the channel action format and reducer. Search uses visible local
  posts. Ordinary text drafts and read positions remain device private.
- Four unanswered requests per account in either direction combined, 16
  routes per account locally and per courier, one lifetime route per pair
  on a courier, 64 application frames per segment and 4096 encoded body
  bytes limit this experiment. Unblock permits retained history after
  closure. It does not reopen the pair. Pagination, retained storage
  accounting and sustained abuse controls remain outstanding.

## Changing couriers

Each person independently selects the same mutually joined destination
and confirms **Move to selected server**. The two original root-certified
devices must match, with verified destination MLS bindings. Both sign
approvals carrying MLS-encrypted controls over the scopes, transcript
digest and epoch. The first saved approval freezes old sends. The new
courier learns the conversation ID, participants and consent timing.
It receives no old history or private keys. The original group, local
history, draft and reading position remain with the clients.

Only one change is supported. Resolve pending sends first. There is no
background contact probing, forced switch, abort or automatic fallback.
Divergent prefixes, lost access or a missing second approval can stall
delivery indefinitely. Old ciphertext can remain on the first courier.
A complete outage during handoff and simultaneous revocation are open.

## Independent verification

The [direct integration suite](../../crates/cords-server-core/src/messaging/tests/enforced_roles/direct.rs)
passed all five explicitly selected cases in 66.50 s with private PostgreSQL,
TLS, synthetic identities and fault injection. Run against isolated fixtures
with `cargo test --locked --offline -p cords-server-core --lib desktop::direct:: -- --ignored --test-threads=2 --nocapture`.

| Case | Observed result |
| --- | --- |
| direct_pair_tls | Offline write, restart, retry and lost acknowledgement reconciled once. An unselected second courier received zero copies. Lost approval acknowledgement survived restart. Early sends failed and the peer had to approve. Three original posts remained and the fourth arrived through the replacement. Its three records were two approvals and one application frame. The old server ID and text sentinel were absent in clear. Stale sends and a second move failed. Block survived restart and unblock preserved closure. |
| direct_crossed_requests_and_live_delivery | Concurrent requests converged on one ID with explicit consent. Two sessions exchanged live actions. An outsider received no hint. Unauthorized editing failed. Reply, edit, reaction, both drafts and the single unread post count were checked. |
| direct_request_budget_and_revocation | The fifth request failed and decline freed an unanswered slot. Root revocation and loss of ViewServer denied further access. |
| direct_pair_device_exclusion | Third-party, altered and ineligible credentials failed. An additional eligible sibling still suspends live pilot delivery. |
| direct_device_epochs | Two accounts, four leaves and real device sessions exercised epochs 1 through 5. Competing adds, discard of the losing candidate, stale commit rejection, offline restoration and replay, sibling traffic, revocation, removal and replacement with a fresh ID passed. New leaves could not open earlier content and the removed leaf could not open future content. |

**Multi-device verdict.** The last case passed commits and messages directly
between OpenMLS providers. The local validator checks a linear account
chain, leaf credentials and one epoch step at a time, up to four leaves
per account. Network delivery remains one eligible device per account.
Rootless device enrollment, durable conflict and revocation reconciliation,
courier commit coordination and the corresponding desktop flow are open.
Do not copy a root key to simulate enrollment.

The selected Rust library suites passed 122 tests with 86 ignored in those
runs. Eight account tests passed separately. The two new independent
[action](../../test-vectors/direct-actions-v1.json) and
[cutover](../../test-vectors/direct-cutover-v1.json) framing vectors
verified in Rust. Targeted Clippy completed with warnings. Workspace
format checking still reports pre-existing differences. An expanded
debug test needed boxed futures after a stack overflow. The original
account-worker termination remains unexplained.

## Desktop and packages

Windows 11 AMD64, MSVC Release, Qt 6.10.3 passed four CTest cases.
The offscreen live controller test passed in 40.951 s with two independent
accounts, two WSS upgrades and six activity notices. Profile initiation,
request, acceptance, setup, Enter to send, unread arrival, reply, local
search, reaction and clearing on lock required no manual refresh.
The channel media regression passed in 22.015 s for image, encrypted WAV,
mute and video cancellation. This covers channel media only. The disposable
fixture finished and its private database was stopped after checking clients.

[Forgejo run 96](https://pubcode.archuser.org/8etech/cords/actions/runs/96)
(job 3754, Linux AMD64, `ghcr.io/catthehacker/ubuntu:act-22.04`) passed
four tests. Artifact 754 passed ZIP integrity, exact source receipt, tar
checksum, ELF architecture and bundled SQLite migration checks. Windows
was built locally from the application tree and passed ZIP integrity
(350 entries) and PE AMD64 checks. Both precede this report.

| Artifact | SHA-256 |
| --- | --- |
| Local direct-release-3.zip | `a5869407b905bc6c536b6df78e7c7a370f9821d9a1997847e847daf85a9ba53e` |
| Windows Cords.exe | `2a33df032810ed4ca3e85b4023104a266e2d7e08014107229210b12164c80327` |
| CI linux-96-754.zip | `0666d23b8ef8ae98c7f7dabb4979d160b869b3f6dd14f6fcf7b8d1f682554163` |
| CI verified-96.tar.gz (local name) | `fc813a51a0cde03bf6d5a113ac4b5365f17a307f203dd44bc9c2f0de61953ca3` |
| Linux bin/Cords | `ed42bb95e0af044b4d7cd6680498f83134ba97dd97ff86b57585f40e37975997` |

**Packaged smoke only.** Windows rejected the synthetic issuer without
the fixture CA, then connected with the scoped CA and restored the channel,
roster and one unread DM. This used offscreen SDK support and private
fonts. Session lock and graphics tool warnings remain. Linux opened an
isolated copy of that synthetic vault under WSL Ubuntu with networking
disabled. It showed one unread DM, cached channel items, disabled offline
retrieval and Reconnect. PipeWire was absent, OS lock events unavailable
and the XCB dependency check used staged libraries. Neither procedure
establishes clean-machine or interactive two-window acceptance.

## Voice

The desktop can list and select inputs and adjust local gain. Synthetic
PCM tests cover gain, disconnect, stale callbacks and reset on lock.
No microphone opened. Physical capture, MLS call signaling, WebRTC, TURN
and independent media exchange remain pending under [ADR 0023](../adr/0023-ephemeral-mls-and-audio-boundaries.md).
Encrypted-channel typing stays disabled.

## Remaining gates

DM attachment staging, transfer integrity, verified inline media, durable
reply and edit context, mentions, broader organization and private native
alerts remain open. Preserve independent blocks on backend restart, OS
notifications and DND, outstanding interactive administration, integrated
Windows deployment, macOS, physical ARM64, Raspberry Pi OS, openSUSE ARM64
and other approval-gated procedures. No production feature activation or
release acceptance follows from these results.
