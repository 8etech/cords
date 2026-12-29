# ADR 0024. Mutual courier direct pair pilot

Scoped implementation decision under ADR 0007 C5b and C5c. Development
only. Preserve existing channel authorization, KDFs, MLS, identity,
desktop boundaries and signed formats. No activation of C5d.

## Negotiation and representation

An explicitly built development courier advertises `dm-pair-pilot-v1`
in signed discovery. Default builds omit the feature and reject all
pilot requests. Require authenticated active membership and current
ViewServer policy on both devices. Directory display names are self
assertions. Require root-authorized device records and their verified
MLS bindings. Start only with one active device per account. Additional
devices, replacement credentials and lost eligibility suspend delivery,
never copy secrets or silently establish another group. Fail closed for
unknown capabilities. No dispatch to channel endpoints.

Use authenticated HTTPS GET /api/v1/direct for a bounded list of scopes,
GET /api/v1/direct/{id} for a transcript and POST /api/v1/direct for one
Signed<Frame>. A transcript has scope, two contacts in initiator order
and frames in server acceptance order. Use the existing JSON transport
and Statement Ed25519 device signatures over ASCII CORDS-DIRECT-PAIR-V1
followed by messaging::canonical(Frame). Lock with the independent vector
in test-vectors/direct-pair-v1.json. Reject unknown fields.

- Frame contains scope, sender (device ID), previous (empty initially,
  otherwise base64url SHA-256 of canonical preceding Signed<Frame>),
  and action. Scope contains id (canonical UUIDv7), server (pinned ID),
  first and second endpoints. Each contains account, device and binding
  (hash of canonical signed MLS binding). Group ID is ASCII dm/ plus id,
  independent of the server. Scope is immutable throughout this pilot.
- Action is externally tagged snake_case. The initiator sends unit
  request with no text. Only the recipient may accept with a dedicated
  base64url TLS-serialized MLS KeyPackage. Only the initiator may reply
  with welcome containing the serialized MLS Welcome. These three
  records form one chain. Verify both MLS leaves, epoch one and exact
  keys independently before application use. Never accept MLS commits
  as application data or silently trust a third leaf.
- Subsequent message actions carry existing EventUpload with route_kind
  dm, route_id equal to id, mls.application ciphertext of the existing
  Message schema 1, message.create only. Bind event_id and message_id.
  Each sender chains from Welcome then its own preceding message so
  concurrent sends do not force ratchet rewind. Local accepted prefix
  and exact signed retry matching detect rewriting and duplicates.
  An untrusted courier can withhold, partition or interleave traffic.
- Unit close by either party is terminal and binds the request hash.
  Includes decline. Same wire operation for termination after local
  blocking. No reason or block policy on the wire. Block immediately
  in the local vault, suppress further access and retain history.
  Unblocking cannot undo close. Default explicit Requests only.
  Open policy, multi-device consent, media and calls remain gated.
- Limit to 16 routes per account on one courier, one lifetime route
  per pair there, 64 messages per route, 4096 UTF-8 bytes per text,
  32 KiB per encoded application or handshake payload. Reserve close
  capacity. Reject excess without eviction. Serialize creation and
  updates. Limit whole responses with the existing HTTP ceiling.
  The courier sees account, device, routing, consent, timing, sizes
  and closure. No plaintext, typing, read receipts or presence events.

## Continuity and rollback

Use the selected shared server explicitly. A missing courier suspends
traffic. Keep account-global vault state independent of the active
server snapshot. Do not auto-discover via third-party probes or send
the same pair to another server. A future change needs mutual authenticated
authorization bound to the current transcript, next relay, generation
and MLS context with durable cutover and recovery. No migration inference
from a shared membership. No file or history transfer.

Use additive PostgreSQL storage. Seal local records, outbox and MLS
snapshot atomically in the existing vault. Use isolated development
vaults and matching migration sets only. The SQLite migration fences
old SQLx readers. Back up both stores, keys and matching binaries before
deployment. Rehearse upgrades on copies. After use, disable new traffic
and repair forward with the current sealed state, never rewind heads,
outbox, MLS or consent. Older clients still use ordinary channel routes
against a compatible server. No production upgrade authorized.
