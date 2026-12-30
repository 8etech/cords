# Direct delivery on linked devices

30 December 2026. **Development only. Production acceptance withheld.**

Application `6731ee2add3e6732cddc1f9823c8e158e7032fcf` (tree `5c808dc4d415b45171decd9415ac723c9422d3ad`) follows application
`8ae10ebead7716a967809c69c9f1f55839aa0b47` and [previous evidence](direct-synchronization.md)
at `101ae8409713e97bcb0cc37b841f99e665c353bb`.
[ADR 0026](../adr/0026-direct-device-delivery.md) extends ADRs 0024 and 0025.
Prior channel messaging, authorization, attachments, WSS and deployment verdicts stand.

## Compatibility and use

Use matched development builds, disposable profiles and a server with
`cords-server-core/direct-pilot`. Default deployments omit direct handlers.
Enable attachment storage on the courier. Check signed discovery for
`dm-pair-devices-v1` and, with attachments, `dm-pair-files-v1`.
Create a new conversation. Earlier agreements retain their capabilities.
Install matching SQLx migrations, including PostgreSQL
`202612300001_direct_blobs.sql` and SQLite `202612300001_device_delivery.sql`.
Preserve the current vault and database. Old cleanup binaries do not understand
the new associations. Do not downgrade or rewind MLS state.

1. Set `CORDS_DIRECT_DEVELOPMENT=1` on the development clients for the linking
   controls. In a separate profile choose **Link this device instead** during
   account creation. Keep the new installation open.
2. On the original device open **Direct messages → Devices → Authorize device**.
   Compare the full new public key and account ID independently. Transfer the
   public authorization back privately. Finish the new vault with a local
   password and nickname. Join and authenticate to the same courier.
3. On the linked device use **Prepare invitation** with the conversation ID
   from the original installation. Return the public package through a
   verified path. On the original installation choose **Add to conversation**.
   Review and confirm. These transfers expose relationship metadata.
   The linked vault receives no root private key or older message keys.
4. **Revoke linked device** revokes access on this server and commits removal
   in this group. Repeat removal for other groups. This does not erase local
   copies or revoke access on an unrelated server.

## Independent network evidence

Private disposable PostgreSQL, authenticated loopback HTTPS and WSS,
independent synthetic vaults, no production accounts. The explicitly selected
`desktop::direct::` suite passed all six cases in 78.83 s.

- `direct_linked_network` staged competing adds on two accounts. An injected
  pre-append failure preserved one proposal. The other succeeded with a dropped
  response and woke the linked recipient over WSS. After restart the winner
  retried the saved frame. The stale attempt failed, reconciled the accepted
  prefix and re-proposed against the new epoch. Four devices converged.
  Newly enrolled devices saw zero earlier posts. Concurrent sends by siblings
  arrived on the other account. After removal the revoked device could neither
  refresh nor send. A fresh generation received only the next post.
- `direct_device_epochs` separately verified cryptographic exclusion using
  isolated OpenMLS providers. Network denial alone cannot prove exclusion.
  Other controls covered crossed requests, device eligibility, request
  limits and revocation.
- `direct_pair_tls` kept the same conversation and five posts across two
  successive mutually approved moves using three couriers. Lost approval
  response, restart and exact retry, waiting with sends paused, rejected
  unsolicited destination, stale return attempts, blocking and reopening
  the vault were exercised. The first replacement held only the new segment.
  An unsent file draft blocked moving until explicitly cancelled. After
  the second move the client refused to fetch the old file from the
  replacement. Selecting the original courier retrieved all eight bytes
  without moving back.
- Two staged files and an explicitly saved reply survived restart.
  Dropping live upload and download futures after chunk one preserved the
  draft and left only partial private output respectively. The test discarded
  partial output and retried both transfers.
  A lost message receipt left the files owned by the pending submission.
  Retry reconciled a single association, cleared staging and verified
  300,001 bytes and 5 bytes exactly. The server transcript lacked the
  synthetic filename and body markers. Submitting the saved reply cleared
  its context. The UI also offers explicit save and resume for edits.

One earlier sibling-send run failed with HTTP 503. The isolated database
logged a deadlock at 18:35:58 EST. Both transactions tried to upgrade
a shared lock on the policy singleton. Direct messages and file operations
now take the policy loader's final lock after session validation. This
serializes access to that row. An additional concurrent run of the linked
case and the six channel attachment controls passed 7/7 in 101.94 s.
The fixture recorded no new deadlocks during either final run. This is
functional evidence. Sustained throughput remains unmeasured.

## Native verification

- Windows 11 AMD64, Qt 6.10.3 Release. Four local CTest checks passed.
  The separate offscreen `ControllerTest::liveDirectPair` passed in 76.936 s.
  It drove profile initiation, acceptance, setup, incoming delivery,
  unread state, reply, local search and reaction in Qt. A third controller
  linked an independent rootless vault, enrolled, started with empty history
  and sent to the owner. The owner staged a clipboard PNG and a text file,
  then sent with Enter. The linked client saved matching bytes. The window
  rendered the PNG before exclusion and locking. No manual refresh was needed.
  Device operations and file paths were driven through the typed controller.
  This does not certify the interactive OS chooser or every dialog.
- Earlier attempts exposed a reaction control timing issue and a completed
  preview checked against the background channel. Wait for the active
  delegate and validate the focused DM again on completion. A bridge
  regression checks stale focus. Final offscreen fixture checks passed
  with two associated objects and no sentinel body or filename in frames.
- The locally built Windows ZIP contains 262 verified entries including the
  migration and AMD64 executable. Offscreen startup of the installed binary
  with the SDK available restored two unread direct posts and the channel
  view. A second launch with only the offscreen plugin supplied separately,
  Qt import overrides cleared and only Windows on PATH restored the same
  count, cached history, disabled offline retrieval and Reconnect after
  fixture shutdown. Session-lock events reported error 87 offscreen.
  Packaging warned about DXC, DXIL and Visual Studio discovery. This is
  a development machine with the runtime installed.
  The Windows client build preceded server-only scope and lock checks and additional
  integration assertions. Its client sources match this revision.
- Local locked regression runs passed 49 client, 5 crypto, 4 identity,
  31 protocol, 17 server, 4 storage and 18 bridge library cases including
  the final bridge rerun. The general run skipped 87 opt-in cases. Separate
  runs passed eight account cases and six live channel attachment controls
  covering quota, revocation, cleanup, capability absence, foreign bindings
  and transfer. Clippy finished with warnings. Changed Rust formatting
  and Git whitespace checks passed. Both default and direct-pilot server
  configurations passed locked offline cargo check. The Windows controller
  suite reported 28 passes and 12 opt-in skips including the separately
  exercised DM test. After exit we cleaned 23 test registry directories
  listed by Qt's temporary-directory warnings. The disposable database
  stopped after the last connection closed.

| Local Windows AMD64 artifact | SHA-256 |
| --- | --- |
| direct-release-devices-4.zip | `858cb2082ab4d4c616ed95fc615c9b4565f8cf40fec0ce00c20c58d8d28f4b1c` |
| Cords.exe | `29e1661a807919e7502914559359356093b7388bc422fa5468dd839eca8db2e4` |

[Forgejo run 97](https://pubcode.archuser.org/8etech/cords/actions/runs/97)
failed before checkout and produced no Linux package. The AMD64 runner started
`ghcr.io/catthehacker/ubuntu:act-22.04` but could not resolve
`code.forgejo.org` when fetching the v4 artifact uploader before the first step.

[Forgejo run 98](https://pubcode.archuser.org/8etech/cords/actions/runs/98)
passed all four checks on the same runner image and published artifact 755.
The source record matched signed revision
`62c44c6a64c8f0f5579f22a2efe3fc8a7f79ce23`, which changes only the
roadmap and this report from the application commit. Verified ZIP CRCs,
published tar checksum, ELF x86-64 architecture and the byte digest of
the SQLite migration. No runner or DNS changes.

| Linux AMD64 development artifact | SHA-256 |
| --- | --- |
| CI linux-98-755.zip | `6815c7b5b544f8421e15d210320315720eeb3fda53be6b97c1d57a993a2f0cec` |
| CI verified-98.tar.gz (local name) | `1523fe27f940f565fd16ff86bc065041812fb4c6c73e3c196e0f95ab7c2feb0e` |
| Linux bin/Cords | `923471b3721cdc27ae53c91c6fb4e46589217025d94f0a54415befa8e043777c` |

An isolated Ubuntu WSL network namespace with private D-Bus, offscreen
Qt and a copy of the Windows synthetic vault restored two unread DMs,
cached channel content, disabled file retrieval and Reconnect. PipeWire
was missing, OS lock events were unavailable and the XCB dependency
check used staged libraries. This verifies offline packaged startup only.
Interactive Linux and Windows desktop acceptance remain separate.

## Limits and next gates

- Use one issuing installation per account and one local vault per account
  per profile. Enrollment is explicit per conversation. Missing generations,
  forked issuance, anchor loss and concurrent root custody have no automatic
  repair. A pending application from an obsolete epoch can remain unresolved.
  Never silently resend plaintext under a changed roster.
- Moves require the two original devices, matching transcript and destination,
  no pending submission or staged files, and no device changes. Eight distinct
  moves are the bound. Two were tested. Retry the same saved approval on the
  chosen courier or wait for the peer. If the destination stays unavailable,
  the histories differ or the approvals name different destinations,
  sending can remain paused indefinitely. No unilateral cancellation, fallback
  or return. Simultaneous revocation and cutover, full courier outage recovery
  and migration of linked rosters remain open.
- Old objects depend on the original pinned courier, retention and eligibility.
  Search and reading positions remain local. Keep four pending requests,
  sixteen routes and 64 application or roster frames per segment. Pagination,
  sustained storage and abuse controls, richer contact organization and
  mentions remain open. DM video and audio rendering, native cancellation
  controls and interactive platform acceptance need further evidence.
- The existing native synthetic input, disconnect and muted speaker
  lifecycle checks passed. Courier continuity is incomplete. The voice
  pilot stays gated under [ADR 0023](../adr/0023-ephemeral-mls-and-audio-boundaries.md). No new
  call signaling, microphone capture, TURN or bidirectional audio verdict.
  Encrypted typing stays disabled. Backend restart, OS notifications,
  integrated Windows deployment, the original worker termination, macOS,
  physical ARM64, Raspberry Pi OS and openSUSE ARM64 remain independent gates.
