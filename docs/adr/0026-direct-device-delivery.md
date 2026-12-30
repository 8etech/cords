# ADR 0026. Linked devices in the development courier

Scope ADRs 0024 and 0025 to matching development clients. No production
activation. Preserve the original domains, owner proofs, policy checks and
independent MLS groups. The new signed discovery capability dm-pair-devices-v1
allows request_devices in the original signed Frame. It includes action
support. Legacy initial requests stay restricted. Preserve the initial
two endpoints as anchors. Do not combine device changes with courier
moves until the entire current roster can authenticate the new bindings.

The new installation generates its own device key. Compare its complete
public key and the account fingerprint independently on the trusted
installation. The root signs the next existing DeviceAuthorization. No
server-assisted approval or root copy. The linked installation verifies
the certificate and seals only its device private key, with a null root.
Root operations fail there. The account registry still permits one local
installation per account per profile. Keep matching binaries and migration
sets. No automatic upgrade of pending requests.

Use a dedicated single-use KeyPackage for an explicit conversation ID.
Transfer only the public package and contact to the original device of
the same account over a user-verified path. Enrollment requires current
membership, ViewServer, exact registered authorization and MLS binding.
Use existing device-signed frames. Add contains contact, package, commit
and welcome. Remove contains the signed root revocation and commit.
Binary fields use existing base64url and bounded MLS framing. Changes
extend the hash of the complete accepted prefix. Only the original
device for the affected account can submit. Serialize under the existing
pair locks. Require matching persisted revocation before removal.
Clients recompute linear generation chains and verify the complete MLS
leaf set after every change in a disposable provider. No automatic root
fork resolution. Newly joined devices skip all earlier applications.

Each change starts a fresh per-sender chain anchored at the change.
Only current devices may fetch or append. Stop application writes if
a current leaf loses eligibility until cryptographic exclusion. Never
infer delivery from an HTTP conflict. Reconcile a competing signed prefix
before abandoning a staged commit. Preserve sealed state across retry.
WSS invalidations contain no device list. The courier sees membership
changes, active certificates, ciphertext, sizes and timing. No old
plaintext or private key material is transferred.

## Wire limits and compatibility

The signing domain and canonical CBOR rules remain those of ADR 0024.
The [independent vectors](../../test-vectors/direct-devices-v1.json)
exercise the new initial request and both change encodings. The nested
objects in the latter two are deliberately opaque framing samples.
Only the full device and MLS checks can establish their validity.
Bound each change to 40,000 canonical bytes. Each consumes one of the
64 application slots. Keep a separate slot for closure. Restrict network
operation to the existing linear authorization model, three linked
leaves per anchor, one authority per account and matching builds.
Device additions are explicit per group. Do not use this path for root
succession, concurrent root custody, or repair of missing generations.
The new SQLite migration is a reader fence for sealed issuance, offers,
membership, pending frames and private reply or edit drafts.

## Courier changes

Allow up to eight successive changes to distinct, previously unused
servers for groups without device changes. Continue ADR 0025's encrypted
control array with its second integer equal to the next generation, the
immediately previous and proposed scopes, the hash of the flattened
signed history across all complete segments in order and MLS epoch one.
Generation one stays byte compatible. Verify the complete local
ancestry when moving. A pending send or unsubmitted local file draft
blocks migration. Skip retired couriers during synchronization. No
historical frames are sent to the destination. Neither a network
timeout nor a failed verification proves that an approval did not
reach the other party. Only retry the same sealed approval or wait
for the same peer and destination. No unilateral rollback.

## DM files

Require dm-pair-files-v1 in signed development discovery alongside
the ordinary attachment capability. Reuse V1 descriptors and binding,
object reservation, chunk encryption, quota, cancellation, finalization,
manifest and authenticated download. Carry up to eight ordered existing
attachment references on an application frame. Verify them against
the decrypted descriptors. Never expose filenames or keys to the
courier. References reveal server, object IDs, count and association.

Migration 202612300001_direct_blobs keeps the channel foreign keys,
adds a mutually exclusive direct pair foreign key and uses a separate
one-based frame ordinal. Reject colliding channel IDs. Bind sealed,
unexpired objects of the same device and pair inside the signed frame
transaction. Recheck the active roster for every transfer and exclude
pre-enrollment frames on direct reads. Closure disables retrieval on
that segment. Never use older cleanup binaries with this schema.
Do not deploy over production stores.

An accepted descriptor always names the original pinned courier.
Select that server to retrieve its object after a move. No automatic
re-upload, relocation, retention or remote erasure. Historical access
still depends on the original server, its local eligibility checks and
the ciphertext remaining available. A move does not notify the former
courier about subsequent closure or revocations elsewhere.
