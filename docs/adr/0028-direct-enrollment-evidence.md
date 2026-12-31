# ADR 0028. Enrollment evidence after a courier move

Development decision extending ADRs 0026 and 0027. Independent review open.
Keep the production gate closed. No new identity authority or MLS mechanism.

## Joining with retained public evidence

Only matched pilot builds with signed dm-lineage-v1 support Add after a
unanimous move. Preserve the original root installation for each account.
Before preparing an offer on the new installation, transfer the conversation
ID and evidence privately from the original device over the existing
independently verified linking path. Require explicit user action. The
evidence is a JSON object containing the current scope and an ordered list
of retired Transcripts (scope, two public contacts and signed frames).
Bound the transfer to 512 KiB and eight retired segments. Never upload
this bundle to a courier. It exposes relationship, device, attachment
reference and timing metadata and old ciphertext to the linked device.
It contains no decrypted messages, file keys, MLS provider or root secret.
Only transfer to your own verified installation.

Verify each complete segment including sender signatures, immutable anchor
authorizations, fresh courier, exact current device chain, epoch and
activation. Reconstruct successive root-authorized additions and revocations.
Check continuity of the linked roster at each handoff and confirm the
current segment on the selected courier. A new installation cannot decrypt
historical vote proofs. It relies on the original signer's binding to the
accepted prefix, signed unanimous decisions, independent public checks and
the MLS Welcome for current membership. A dishonest anchor can withhold
history or equivocate. This is not a transparency or consensus protocol.

Use the existing canonical hash of the flattened prior signed frames as
the optional ancestry field in the public offer and the device-signed Add.
Require it exactly for moved conversations. The signed Add also covers the
current segment prefix through previous, the new device and its one-use
package. Existing members compare the digest with locally accepted state.
The new leaf verifies it against the privately transferred proof before
installing a Welcome. A courier cannot validate private history. It must
check current membership, registered bindings, authenticated generation
chain at admission, roster eligibility, author and current epoch as before.
No exception to the local authorization chain on a new courier. A server
missing an intervening generation must still refuse admission.

Save evidence with the pending package in the vault. Do not replace an
outstanding offer. Advance only after the matching signed receipt and
exact MLS roster. Skip every earlier application. Old segments missing
anchor evidence and oversized bundles cannot use this enrollment path.
Preserve reading existing conversations. Never infer a missing binding.

## Recovery and resource boundaries

The sealed pending record and advanced provider precede every network
write. Retry identical bytes after ambiguity. A signed withdrawal can
release an unacknowledged vote even if that vote never arrived. No vote,
timeout, missing directory entry or unavailable signer can substitute for
a signed decision. An outstanding activation cannot turn into a withdrawal.
Retain the original anchors and all existing membership and attachment
checks. No new trust in the server's page hash. A client can skip signature
checks only for a prefix already authenticated and retained in its vault,
after matching the complete prefix and both pinned contact bindings.

## Storage, compatibility and validation

Require matching pilot builds and SQLite reader fence
202612310002_lineage. A generation gap at an unrelated new server remains
a hard stop. No PostgreSQL schema change. Keep the 4 MiB row constraint,
16 routes per account, four waiting requests, 16 frames per page and the
eight-move limit. Continuity and unanimous segments on updated couriers
allow up to 256 application or change records. Legacy agreements retain
64. Budget six further removal slots and reserve 48 KiB each before the
8192-byte terminal reserve. Count actual serialized bytes. Keep the
40,000-byte canonical record cap and independent attachment quotas.
The limit applies to new submissions. It never truncates an accepted prefix.
Retrying an ambiguous submission at a concurrent quota boundary may
still require intervention. Old readers cannot process moved additions
or larger segments. Do not mix them with upgraded installations.

The [framing vector](../../test-vectors/direct-lineage-v1.json) extends
the first opaque Add example in direct-devices-v1 with the digest of a
one-element array containing that file's initial signed request. It uses
independent canonical CBOR and Ed25519 encoding. This sample only checks
framing. See the [exercise and review notes](../reports/direct-hardening.md)
for authenticated live transitions.
