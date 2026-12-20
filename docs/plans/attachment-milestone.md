# Attachment milestone

Encrypted attachments remain a production release requirement under AGENTS.md
§3.1. Implement them as their own milestone under §§14, 16 and 21.2,
KEY-SYSTEM.md's attachment key and vault provisions, and CHECKPOINT.md §13.
The profile image store provides examples of bounded transfers and encrypted
local storage. Its public, content-addressed profile metadata has a different
authorization and disclosure model.

## Protocol and local cryptography

- Define a versioned encrypted descriptor in `cords-protocol` with object ID,
  ciphertext hash and length, plaintext length, filename, media type, stream
  header and attachment key. Negotiate support before sending descriptors.
  The server-visible manifest carries opaque object and route identifiers,
  format and ciphertext bounds. Keep protected metadata in the MLS event.
- In `cords-crypto`, use the existing XChaCha20-Poly1305 dependency with fresh
  per-object keys. Specify nonce construction, chunk order and finalization
  with test vectors before implementing the wire format. Authenticate object
  binding, chunk index and total length. Verify the complete ciphertext hash
  and authenticated decryption before publishing a downloaded file.
- Use the channel's current MLS application epoch to deliver the descriptor.
  Bind the upload and message finalization to current send authorization and
  the same channel ID. Reuse the existing pending-removal fence for publishing
  protected descriptors. Revocation cannot retract already downloaded content
  or keys. [ADR 0014](../adr/0014-public-channel-attachments.md) defines how
  public attachment descriptors use the device-signed public application event.

## Transfer and storage

- Add channel-scoped initiation, indexed chunk upload and authenticated
  retrieval to `cords-server-core` following AGENTS.md §16. Use an opaque
  server-generated object ID and idempotent chunk writes. Reject conflicting
  retries. Make incomplete uploads unavailable to recipients and make
  finalization retryable across server restart.
- Store metadata in PostgreSQL. Store ciphertext in the dedicated persistent
  blob directory behind the storage boundary. Keep object paths derived from
  validated server IDs and separate from client filenames. Document backup,
  restore, migration and consistency checks for metadata and blob storage.
- Re-evaluate current session and scoped route Read at every content request,
  including known-ID, range and resume requests. Apply existing encrypted
  route membership and enrollment history boundaries. Keep delivery behind
  the authenticated boundary and bound the maximum work under one check.
  Route Read policy must apply equally to public and encrypted objects.
- Reserve quota before accepting bytes. Enforce the 100 MiB limit in
  AGENTS.md §13 and document ciphertext overhead, account and server quotas,
  concurrent transfer limits and expiry. Collect abandoned uploads and
  unreferenced blobs with a retryable, race-safe cleanup job.

## Native workflow and acceptance

- Implement streaming transfer operations in `cords-client-core` and expose
  typed progress, cancellation, retry and recovery through the Qt bridge.
  Keep tokens, attachment keys and decrypted bytes inside Rust-owned storage
  until the user explicitly saves a verified download. Seal resumable local
  state using the existing vault protections. Use private temporary files and
  atomic destination publication. Sanitize display names and require explicit
  handling of existing paths.
- Verify ciphertext and metadata disclosure at the relay, corrupted or
  truncated blobs, duplicated and reordered chunks, interrupted upload and
  download, stale sessions, known IDs, range/resume authorization, role
  revocation, MLS epoch transitions, quota exhaustion and cleanup races.
  Exercise multiple files and Unicode filenames, packaged native cancellation
  and retry, process loss and server restart. Run public authorization tests
  when public attachment semantics are approved.
- Keep fixed-revision package, automation and sanitized result receipts.
  Release evidence must include server boundary, cryptographic and packaged
  native results. Track execution in the acceptance reports.

### Local draft ownership

The native composer in the encrypted vault persists caption text with an
authenticated server, channel and edit revision. Text and existing sealed
attachment stages share that conversation scope. The durable outbox
handoff consumes the submitted text revision in the same SQLite
transaction as the outgoing record and attachment ownership. An edited
caption remains a separate draft even when its text matches the submitted
version. Session and minimal cache policies retain the limits in
`AGENTS.md` §20.3 when those policies are exposed.

| State | Required local behavior |
|---|---|
| Unsubmitted draft | Keep sealed ciphertext in the originating vault, server and channel until the user removes it or submits it. Removal discards the stage and requests reservation cancellation. An unreachable reservation expires at the server. |
| Cancelled transfer before handoff | Keep the draft. A user retry checks current authorization and can replay the original immutable ciphertext. |
| Pending or uncertain outgoing message | Keep stage ownership with the durable outgoing record. Reconcile the original envelope and idempotency key. A later refusal alone does not prove an earlier ambiguous attempt failed. |
| Accepted | Reclaim the local stage when the relay receipt is recorded. Preserve the sealed transcript. |
| Definitively rejected | Reclaim encrypted staging atomically with the rejection. Preserve the failed transcript. To try the content again, select the original file for a new submission under current policy and MLS state. |
| Older vault reopening | Reclaim owned stages whose authenticated outgoing state is already definitively rejected. Preserve all unrelated drafts and ambiguous operations. |

The desktop account lane remains the single owner of MLS and the outbox.
An active attachment transport uses an authenticated snapshot of its
originating server. A transfer finishing after navigation hands back a
typed result to the account lane. Closing a vault cancels and drains that
transfer before releasing the vault. The desktop admits one active upload
or download per account worker.

The fixed-revision Linux run verified public and MLS retrieval by two
independent recipients, background upload with unrelated messaging, and
reclamation after repeated definitive rejection. The report records which
native filesystem and transfer lifecycle checks still gate acceptance.
[Linux native attachment remediation](../reports/linux-native-attachment-remediation.md)

The pinned Linux candidate also passed the separate-vault switch and forced
upload and download exit procedures. Native outgoing interruption checks
verified draft preservation and exactly one accepted event or attachment
association, as applicable. Record publication, active permission changes,
and packaged server-restart recovery separately before closing the Linux gate.

On Linux filesystems that support anonymous file creation, verified downloads
can be published directly from the open file with a no-clobber hard link. An
exit before publication leaves no named file. The portable fallback retains
the private verified-copy and no-clobber steps. An abrupt exit during that
fallback can leave the private named file in the selected folder.

## Channel lifecycle boundary

Accepted ADR 0006 specifies immutable channel IDs and confidentiality, durable
identity tombstones, retirement and authenticated succession. The server keeps
the retired identity, and a client may retain previously received history in a
read-only sealed archive. A successor has a fresh ID and empty history, with
fresh MLS state if encrypted. An encrypted-to-public successor requires
explicit acknowledgement before sending. Permanent deletion of channel
identity is outside this model. Attachment retention and orphan reclamation
must preserve those identity and archive semantics.
