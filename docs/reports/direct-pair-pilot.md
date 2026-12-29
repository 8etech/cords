# Direct messages through a mutual courier

29 December 2026. **Development pilot only. Production acceptance withheld.**

Signed implementation `d8c72e410d7b4f023c93e1de593c44f31486afde` follows
application `0389d5fc86c4744b5fb757a6fc9d6297643b9409` and
[evidence](v06-desktop-and-audio.md) at `bb50adf0a5e0554164e1d16f6dda732c1ca1848e`.
Neither package contains subsequent documentation changes.

## Scope and compatibility

[ADR 0024](../adr/0024-direct-pair-pilot.md) limits the pilot to development
couriers built with `cords-server-core/direct-pilot` and advertising
`dm-pair-pilot-v1` in signed discovery. Ordinary server builds omit the
handlers. Use disposable vaults and databases with the matching SQLite
and PostgreSQL migrations. Rewinding a used vault risks reuse of MLS state.
No production upgrade or migration is authorized.

1. On a mutually joined server, open an eligible member profile and
   choose direct messaging. Verify the account fingerprint and courier.
   Display names alone do not authenticate contacts.
2. Send a request without content. The recipient uses **Refresh** in
   Direct messages and can decline or accept. Acceptance supplies a
   dedicated MLS KeyPackage. The sender refreshes and finishes setup.
   The recipient refreshes to process the Welcome.
3. Exchange text, checking **Refresh** for arrivals. The inbox shows unread
   counts, setup and delivery state. Reading position stays on this device.
   Draft saves follow a pause in editing. Abrupt loss before save can lose
   the latest edit. Retry sends the sealed pending frame again.
4. Blocking hides retained history, discards the draft and pauses optional
   activity sharing across contacts on this installation. Close can need
   retry. Unblocking restores access to retained history and cannot reopen
   the route. Delivered copies remain with the recipient.

The pilot checks both active memberships, policy, root-authorized device
records and signed MLS bindings. Each account must have exactly one
eligible device. The group ID follows the conversation ID. Routing uses the
original pinned server. The courier learns routing, device, consent, size,
timing and closure metadata. It can delay or suppress delivery. Existing
MLS application messages carry text. Device-signed requests, responses
and chained frames bind the participants and courier. The independent
[request vector](../../test-vectors/direct-pair-v1.json) passed in Rust.

Limits are 16 routes per local account and per account on a courier,
one lifetime route per pair there, 64 text messages per route and 4096
UTF-8 bytes per message. Closing remains possible at the message limit.
Switching to another mutual server preserves local history and suspends
sending on the original thread. There is no automatic migration.

## Automated evidence

**PASS within the cases below.** Independent synthetic accounts used
separate vaults, authenticated sessions, loopback TLS and isolated
PostgreSQL. The two explicitly run
[direct tests](../../crates/cords-server-core/src/messaging/tests/enforced_roles/direct.rs)
passed in 57.65 seconds.

| Case | Observed result |
| --- | --- |
| Consent and offline delivery | Self request and early text refused. Peer accepted, then disconnected. A rejected database update left a recoverable draft and pending frame. After reopening the sender and retrying, the returning recipient saw one decrypted message and one unread after two refreshes. Stored frames lacked the plaintext marker. |
| Lost acknowledgement | A successful courier write followed by a simulated failure reconciled on retry. Three logical messages remained after bidirectional delivery. |
| Authorization | An outsider, wrong signer and altered scope were refused. Replaying a request left one record. Adding a root-certified sibling device denied it access and suspended the original pair. |
| Second mutual courier | The second server could not silently receive a copy or replace the existing route. Zero copied rows. Returning to the original server preserved the conversation ID and history. |
| Block and termination | Local history hidden, activity suppressed, send prevented and peer saw closure. The block survived restart. After unblock the three messages remained readable with zero unread. Creating a replacement route was refused. |

Local library suites passed 119 tests across client, crypto, protocol,
bridge, server and storage. 83 were ignored in that invocation, including
the two separately executed direct tests. All eight bridge account tests
passed. The injected worker-loss test exercised presentation and alert
cleanup. Stalled TLS interruption and registry failure also passed. The
original unexplained worker termination during enrollment remains **OPEN**.
No causal attribution from these tests.

Targeted offline Clippy including tests and the server pilot feature
completed with warnings, including long pilot functions and naming.
Workspace formatting remains unresolved with 53 existing differences.
No repository-wide formatting change.

## Desktop and voice

- Windows Qt 6.10.3 release test harness, offscreen. `liveDirectPair`
  passed in 23.110 seconds. The test invoked the profile launch callback,
  sent a request via QML, accepted from a separate controller, refreshed,
  finished setup and sent with Enter. The peer saw one unread and replied.
  The inbox showed both messages. Locking cleared the two presentations.
  Physical profile activation and two packaged interactive clients remain open.
- A desktop worker switched between two authenticated servers, confirmed
  independent server mute state and retained mute across lock and unlock.
  A second signed server omitted organization support. Flat channel creation
  and sending worked with zero layout requests. A local MLS search yielded
  one sentinel match and no increase in the independent HTTP request counter.
  Actual older binaries, broader privacy review, screen readers and physical
  keyboard interaction still require separate evidence.
- `liveInlineMedia` passed in 22.837 seconds with synthetic encrypted
  channel media. Playback started muted. Application mute prevented inline
  unmute and clearing it did not automatically enable sound. The suite also
  exercised image presentation and video cancellation. No microphone was
  opened. Physical device changes, input selection, capture, MLS signaling,
  WebRTC, TURN and working voice calls remain open. [ADR 0023](../adr/0023-ephemeral-mls-and-audio-boundaries.md)
  continues to gate encrypted typing. No fallback or typing history.
- An earlier disposable harness timed out after its Qt tests. The final
  fresh fixture passed in 228.88 seconds despite an early TLS connection
  close. Verified zero other database clients and stopped the private
  PostgreSQL instance. No test client or fixture listener left running.

## Package verification

**PASS for offscreen smoke only.** Both native builds passed four CTest
suites. Live tests above were invoked separately. All hashes below are
SHA-256 for the signed implementation revision.

| AMD64 artifact | SHA-256 |
| --- | --- |
| Local Windows release ZIP, 349 entries, CRC checked | `b7049ae8864d07a97b84d3aef53f433ad2ff3fed81f2a3d953d71a3317326823` |
| Windows Cords.exe, PE 0x8664 | `8f08afd77f0873abf494df2a438cb84251c9a7022c6111c7370f87cb38043fd1` |
| Forgejo artifact 753 ZIP | `f62310e8e4e57fecda4d09b797395d5ae5981a778a577362e10fa041f4fa27b5` |
| CI Linux tar.gz | `56f3ffa782f0c2dd1d3a53af23952e6108121635e086301a417a12a14d1f65d2` |
| Linux bin/Cords, ELF64 x86-64 | `12d60ce32ed29aa4f3fc1e0dd3e7ef27fd2cc73332c1c79600a8d28b01d55ac1` |

Windows restored the synthetic vault, media channel and one unread DM.
This used the SDK offscreen plugin and staged fonts. Session lock events
were unavailable (87). Packaging warned about VCINSTALLDIR and missing
DX compiler libraries. Clean Windows installation remains unverified.

[Forgejo run 95](https://pubcode.archuser.org/8etech/cords/actions/runs/95)
succeeded on `ghcr.io/catthehacker/ubuntu:act-22.04`, linux/amd64, job
3745 at 21:06:45 UTC. Verified ZIP CRC, embedded revision, tar checksum
and executable architecture. Ubuntu WSL showed the picker at 1180×760.
A network-isolated copy of the synthetic vault showed one unread DM,
cached channel history and Reconnect. No QML load errors observed.
FFmpeg dependencies resolved, XCB used staged distro libraries and
PipeWire symbols were unavailable. No physical Linux desktop or audio verdict.

## Remaining gates

**Incomplete.** Multi-device admission, removal and re-enrollment, ongoing
epoch changes, real membership-loss recovery, mutually authorized courier
cutover, simultaneous requests, broader contact policies and abuse controls
remain prerequisites for full direct messaging. DM updates currently use
explicit HTTPS refresh. Live WSS, alerts, mentions, attachment drafts and
delivery, replies, edits, reactions and media are outside this pilot.
No roadmap release checkbox changes.

**BLOCKED independently** where fixtures or approval are missing. Preserve
backend restart, integrated Windows provisioning, packaged interactive
administration, actual OS alerts and DND, clean systems, macOS, physical
ARM64, 64-bit Raspberry Pi OS, openSUSE ARM64 and earlier gated procedures.
Existing channel authorization, deployment, WSS, outgoing and attachment
lifecycle verdicts stand within their previous scopes.
