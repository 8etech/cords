# ADR 0025. Direct synchronization and consent

Development only under ADRs 0007 and 0024. Keep existing signatures and
the independent direct-pair-v1 vector. No production activation.

After a committed append, use the existing targeted DeviceAccessChanged
notice for the other endpoint. The existing reauthorized WSS frame is
route.advanced with empty route and zero sequence. No direct IDs, contact,
type, text, counts or read receipts. A notification is a hint. On connection,
activity and bounded periodic repair, check HTTPS for the corresponding
authenticated server only. Keep manual refresh and explicit delivery retry.
Failure of one thread must not silence unrelated conversations.

Signed discovery feature dm-pair-heads-v1 adds authenticated GET
/api/v1/direct/heads, a JSON list of at most 16 [Scope, frame count] pairs
under the same authorization as the inbox. Counts are scheduling hints
only. Skip unchanged lengths during background work. Full pulls verify
the complete authenticated prefix and new frames as before. Never mark
delivery accepted based on a count. Manual refresh rechecks equal counts.

Two crossing requests serialize through the existing pair uniqueness rule.
An unacknowledged request with no accepted prefix or text can be replaced
only by a verified incoming request on the same courier with exactly
reversed endpoints. Persist replacement atomically. Never infer acceptance.
Close remains terminal even after unblock. No automatic recreation.

Reserve capacity by bounding unanswered requests separately from the
overall pilot limit. Preserve the hard transcript and storage ceilings
until paginated authenticated history and resource accounting are ready.
No destructive data migration. Repair forward from current sealed state.

## One replacement courier in the two-device pilot

Scoped development extension of ADR 0024 under the C5d contract. No
production C5d activation. Require signed dm-pair-cutover-v1 discovery
at the replacement and the exact same two root-signed device certificates. The active MLS
binding is server-specific. Verify both destination bindings and bind them
into both approvals. Retain the group's original leaf keys independently
of these new delivery credentials.
This experiment supports one change, generation zero to one. Users agree
on a shared destination independently and explicitly select it on both
installations. Never probe other servers for the contact automatically.

The destination scope changes only the server ID and MLS binding hashes. Its first two signed
Frame actions are cutover strings with empty previous, one per endpoint
in either order. Use ADR 0024 signing bytes and bounds, locked by
test-vectors/direct-cutover-v1.json (opaque framing fixture). Each string
is a base64url MLS application ciphertext from the original group. Its
plaintext is canonical CBOR of the array ["cords.dm.cutover", 1,
old scope, new scope, SHA-256(canonical complete old signed frame list)
as base64url, MLS epoch]. Require exact bytes and authenticated peer.
Application chains start from the second approval. A new courier sees
the pre-existing conversation ID and consent timing. It receives no
earlier messages, key material or old server identifier in clear.

Require a ready route, no pending outbox, matching local transcript and
no block. Seal the old prefix, new scope, ratchet and exact approval before
posting. This freezes old sends even on crash or lost acknowledgement.
The destination may stage an approval but never implicitly move a client.
Before both approvals verify, fail closed. Reject missing ancestry,
a second change, credential substitution and conflicting transcripts.
A withheld message, mismatched destination, failed second approval or
loss of access during handoff can stall delivery indefinitely. There is
no abort, forced fallback or rollback. Preserve local history. Use only
isolated matching development builds and repair forward.

## Account-local MLS providers

New direct setups use a separate OpenMLS provider per conversation with
the device's certified MLS signer and empty initial storage. No channel
state is copied. Seal provider snapshots, original verified contacts,
prior frames, draft and pending records in the existing account vault.
Pre-extension established groups remain on their current server and
cannot be moved. A SQLite migration fences older SQLx readers and
a sealed-state consistency check rejects missing providers on moved or
new action-capable established routes. No plaintext conversation count. Keep matching binaries and
vault backups. Never replay stale snapshots to recover a failed move.

## Device transition boundary

Reuse existing DeviceAuthorization, MlsBinding and DeviceRevocation
statements, their domains and the existing OpenMLS provider. Test one
linear chain per account, up to four simultaneous leaves per account.
Every accepted change must extend the current account head and advance
the exact group by one epoch. Verify every leaf and key before installing
the candidate. Fail closed on gaps, conflicting evidence, stale commits,
unrelated roots and reusing a revoked ID. Enroll a replacement with a
fresh ID, signing key, MLS credential and single-use KeyPackage. A Welcome
grants no pre-add epochs. Keep the surviving peers' history unchanged.

The local transition validator cannot supply a rootless installation,
fork evidence store, policy authorization or courier commit lease.
Those remain prerequisites to offering multi-device operation over
the network. No new authority or wire format is granted by these tests.
Until they are integrated, deny delivery on additional devices.

## Direct message actions

On matching development builds only, signed discovery dm-pair-actions-v1
allows the signed initial unit action request_actions. Its framing uses
the existing Frame domain and test-vectors/direct-actions-v1.json.
Acceptance signs its predecessor as usual. Original request routes remain
text only, including after a move. A move preserves the original agreement.
Clients predating this decision cannot read these new routes.

Use the existing message.action.v1 schema inside MLS application frames,
including reply posts without mentions, author edits and reaction sets.
Never parse ordinary text as an action. Limit the encoded body to the
existing 4096 byte ceiling. Bind to a preceding visible post in this
conversation. Ignore unknown targets and unauthorized edits in projection.
Keep authenticated records immutable. Use the channel change reducer in
accepted sequence order. Search only the resulting visible local text.
No extra event kind or reply metadata in courier headers. Edits and
reaction updates do not increment the unread post count.
