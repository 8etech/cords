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
  or keys. Require an explicit product and protocol decision for attachment
  key distribution on public channels before enabling public attachment
  posting. ADR 0006's plaintext exception covers public messages.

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
  native results. This plan provides no attachment implementation or pass.

## Channel lifecycle boundary

Accepted ADR 0006 specifies immutable channel IDs and confidentiality, durable
identity tombstones, retirement and authenticated succession. The server keeps
the retired identity, and a client may retain previously received history in a
read-only sealed archive. A successor has a fresh ID and empty history, with
fresh MLS state if encrypted. An encrypted-to-public successor requires
explicit acknowledgement before sending. Permanent deletion of channel
identity is outside this model. Attachment retention and orphan reclamation
must preserve those identity and archive semantics.
