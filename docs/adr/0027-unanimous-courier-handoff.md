# ADR 0027. Unanimous courier handoff in development

Scope ADRs 0024–0026 to matching pilot builds. Keep C5d production activation
off. This decision is a development experiment pending independent review.
No new identity authority, key, signature domain or MLS group. Keep the two
original anchors. An endpoint on a new courier is a delivery credential.
It never replaces an existing group leaf.

## Safety and liveness review

A timeout cannot distinguish an absent write from a lost response. Two
independent destinations cannot safely infer each other's decisions.
For device-enabled groups elect the original initiator as the only opener
and finalizer. A proposal is reversible before the final decision.
A signed activation and signed withdrawal are mutually exclusive. Save
the exact pending frame in the same vault transaction as the candidate
provider before POST. Never permit a second decision with a pending first
one. Require explicit selection of the new shared server on each installation.
A device signs at most one destination for a prefix until a signed withdrawal.
Never rely on a courier's statement of rejection. No activation by elapsed time.

- An opener with a clean outbox and no staged files verifies every current
  certificate and destination binding. It posts an encrypted proposal and
  suspends its sends. Others keep their current route until explicitly
  voting. A non-opener checks the signed proposal and decrypts it against
  its own full accepted history before freezing. A competing destination
  without that opener, divergent prefix, missing device or changed
  certificate fails before the voter changes its route. Previously unseen
  sends or commits force cancellation and synchronization.
- Every remaining active MLS leaf must independently consent. The initiator
  may explicitly withdraw the tentative proposal before activation, even
  with missing votes. Only a verified withdrawal releases a frozen route.
  Retain evidence and burn that destination. Restore the source *route*
  while keeping advanced provider state. An active move is irreversible.
- A final activation requires the entire verified vote set and fresh
  destination eligibility. A revoked linked device stalls activation.
  Withdraw, reconcile revocation and commit exclusion on the source.
  Never infer a removal from a directory omission. Revocation known only
  elsewhere cannot be detected during a partition. Offline voters must
  reconnect. Losing the destination before proof delivery or losing an
  anchor may still stall the conversation. A source outage is tolerable
  only with identical complete local prefixes and all participants present.
- Assume honest, non-cloned signers with intact storage. A withholding
  courier can deny progress. A compromised signer can equivocate.
  No distributed consensus, automatic repair, or global revocation claim.

## Wire and storage

Signed discovery dm-unanimous-v1. Use ADR 0024 Signed<Frame>, canonical
CBOR, device signatures and existing MLS application messages. New actions
are handoff {epoch, links, proof}, vote(ciphertext), activate and withdraw.
Links are the current additional destination Contacts sorted by device ID,
without cards. Scope binds both original endpoints at the destination.
Handoff has empty previous. Vote and withdraw reference the signed opening
digest. Activate references the complete ordered consent prefix digest.
Only the first endpoint opens and decides. Each other active device votes
once. No application, attachment or roster changes before activation.
The MLS plaintext is canonical ["cords.dm.unanimous", generation,
old scope, new scope, SHA-256 of all prior signed records, current epoch,
ordered linked endpoints]. Digests use existing base64url. Verify exact
bytes and MLS sender, revalidate the complete roster and replay all prior
membership changes for epoch and leaf validation. Never give a newly
enrolled device pre-join keys. Carry no old frames to the replacement.

Fence older SQLite readers. Keep the PostgreSQL 4 MiB segment constraint
and bounded routes. Never downgrade or rewind an active vault. Signed
withdrawal does not delete any old files. Historical descriptors remain
pinned to their origin. A former courier cannot infer closure or revocation
on a successor. Sending it successor details would disclose new relationships.
No automatic cross-server notices or erasure claims. Use existing account
revocation on every affected server. Retrieval requires current origin
authorization. Local blocking still hides the conversation.

## Reader and failure boundaries

New matching clients use request_continuity on a courier advertising
both device delivery and unanimous handoff. It has the same consent
sequence as request_devices. Only these new agreements can mention the
other account explicitly on a reply. Validate the account ID inside MLS.
Private favorites and mention labels are local. No new OS alert path.
Device-enabled older groups may opt into a new handoff with matching
clients. Older text or action groups stay readable. Existing cutover
records are still read under ADR 0025. Do not issue new legacy cutovers
from these clients. Do not mix old clients into an upgraded pilot.

After a move, allow verified removals but reject new Add operations.
A fresh Welcome cannot prove the prior chain by itself. A destination
without intervening authorization and revocation records cannot enroll
a later device generation. Never resolve that gap by accepting the latest
certificate in isolation. A pending final decision with uncertain delivery
permits only exact retry and verified readback. If admission is later lost
or the courier withholds evidence this may still stall. Block remains a
local stop and best-effort signed closure. Do not interpret it as withdrawal.

The [framing samples](../../test-vectors/direct-unanimous-v1.json) use
independent CBOR and Ed25519 encoding. The MLS fields in the samples are
opaque placeholders. The TLS tests exercise real OpenMLS state.

## History and coordination

Signed dm-pages-v1 enables GET /api/v1/direct/{id}/pages/{after}.
After is the number of already accepted segment frames. Reauthorize
each request. Return after, total, prefix (hash of the canonical signed
prefix array) and a segment with scope, contacts and up to 16 next frames.
Fix the upper count on the first response. Defer later appends to the next
sync. Check every offset, count, scope, prefix and page length. Verify the
assembled signed records and process MLS in a candidate provider before
replacing state. A count or prefix supplied by the server alone authenticates
nothing. Keep original full reads for older peers and proposal preflight.

Charge the actual serialized JSON frame list against 4 MiB per segment,
reserving 8192 bytes for closure. Keep 64 application or change records,
16 routes, eight completed moves and eight cancelled destinations per
conversation. Attachments still use independent shared quotas. UI pages
contain at most 24 projected posts. This bounds network and view work.
PostgreSQL still reads the segment and the client retains full sealed
history. Neither storage nor signature checking is constant cost.

Courier transactions never write policy. Hold a shared policy lock for
the current actor and all contact decisions to commit, with no upgrade.
Existing policy writers keep exclusive access. Retain membership, account,
pair, quota and object locks. Session preflight remains separate. Recheck
current admission per operation. No cross-request authorization cache.
