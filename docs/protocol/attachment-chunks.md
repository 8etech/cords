# Encrypted attachment chunks v1

This construction implements the client-side chunk protection in AGENTS.md
§14. It uses XChaCha20-Poly1305 with a fresh random 32-byte key and an independent
random 16-byte stream header per object. The key and stream header belong in
the protected descriptor. For a retry, resend the original ciphertext bytes.
Recreating an encrypted stream requires a new key and stream header.

The plaintext limit is 100 MiB. Each chunk holds 256 KiB of plaintext except the
final chunk, which holds the remainder. An empty object has one zero-byte
plaintext chunk to authenticate the object binding. Each ciphertext chunk
includes the 16-byte authentication tag. Chunk indexes start at zero.

The XChaCha20 nonce is the stream header followed by the unsigned 64-bit
big-endian chunk index. Associated data is the following concatenation.

| Field | Encoding |
|---|---|
| Domain | ASCII `CORDS-ATTACHMENT-CHUNK-V1` |
| Server ID | 32 raw digest bytes from the verified server identity |
| Route ID | 16 UUID bytes in network order |
| Object ID | 16 UUID bytes in network order |
| Total plaintext length | Unsigned 64-bit big-endian bytes |
| Chunk index | Unsigned 64-bit big-endian bytes |

The receiver checks the ciphertext and plaintext layout, authenticates the
chunk at its expected index and stages the plaintext privately. The transfer
must verify the complete ciphertext SHA-256 over all chunks in index order,
the declared total plaintext length and the expected chunk count before
publishing a download. The protected MLS event authenticates the rest of the
descriptor, including the display name and media type.

The interoperability test uses the ascending key bytes `00` through `1f`, the
ascending stream header bytes `00` through `0f`, server bytes all `01`, route
bytes all `02`, object bytes all `03`, index zero and plaintext `cords`. The
libsodium ciphertext and appended tag are
`0b4757ee33b7f24e13850f12fca564d91778821619`.

## Wire metadata

`AttachmentUploadV1` reserves a transfer with format version 1, the route UUID,
a client-generated upload UUID for retry, and the total ciphertext length.
The relay derives a unique bounded chunk layout from that length and assigns an
object UUID in `AttachmentManifestV1`. It carries no filename, media type,
plaintext hash, or decryption material.

`AttachmentDescriptorV1` carries the object UUID, format, ciphertext and
plaintext lengths, the ciphertext SHA-256, the display filename, media type,
stream header, and attachment key. Clients validate it against the authenticated
route and manifest before opening the stream. A display filename never serves
as a filesystem path. Cryptographic binding to the verified server, route, and
object prevents successful opening under a different association.

`AttachmentReferenceV1` carries only an object UUID. Event acceptance must
associate it transactionally with a complete reservation on the same route,
owned by the authenticated uploader. The server needs the opaque reference to
apply eligibility and retention at retrieval time. On MLS routes the descriptor
is protected by the MLS message, independently of the relay-visible reference.

## Local relay blob storage

The local storage implementation derives each chunk path from the server
object UUID and a bounded numeric chunk index. It writes and synchronizes a
temporary file before publishing the chunk without replacement. An exact
retry succeeds, and a conflicting retry preserves the first complete chunk.
Reads allocate at most one chunk plus a byte to detect oversized storage.

The storage interface receives an already authorized reservation and layout.
The HTTP service must hold the relevant authorization and reservation state
around each operation. Only the transaction that associates a complete upload
with an accepted event makes it eligible for recipient retrieval. Cleanup
must serialize deletion against upload, finalization, and association.

## Authenticated transfers

The server advertises `attachments-v1` in signed discovery when transfer
storage is enabled. The client requires that declaration from its pinned
server before staging or retrieving attachments. A transfer or attachment
event requires exactly one `Cords-Attachment-Format: 1` request header.
Missing, unknown and repeated versions fail with HTTP 426 and
`CORDS_ATTACHMENT_FORMAT_REQUIRED`.

Protocol-v1 text envelopes keep their existing representation. A legacy
history request gets the contiguous text prefix before its first attachment
event and then an explicit upgrade error at that boundary. Continuing that
channel history requires an attachment-capable client. Other text-only
streams retain protocol-v1 compatibility. The relay preserves signed public
envelopes and MLS event order, including across mixed-client operation.

Upload requests, descriptors and opaque references include the pinned server
ID. This closes a gap in the provisional attachment format where a reservation
request could be replayed against another endpoint using a colliding route ID.
Provisional staged descriptors lacking this binding must be restaged. The
chunk nonce and associated data construction are unchanged.

| Operation | HTTP route |
|---|---|
| Reserve or recover by upload UUID | POST `/api/v1/attachments` |
| Submit immutable ciphertext | PUT `/api/v1/attachments/{object}/{index}` |
| Seal a complete reservation | POST `/api/v1/attachments/{object}/finalize` |
| Cancel an unassociated reservation | DELETE `/api/v1/attachments/{object}` |
| Read associated metadata | GET `/api/v1/attachments/{object}` |
| Read associated ciphertext | GET `/api/v1/attachments/{object}/{index}` |

Reservations expire after 24 hours. The relay reserves ciphertext capacity
under a global advisory lock before allocating the object. Limits are eight
active reservations and 1 GiB of reserved or retained bytes per account, and
20 GiB of reserved or retained bytes per server. Cancellation and expiry
release reserved bytes when reclamation completes. The cleanup loop locks
each eligible reservation, removes its files, and then commits deletion of
its metadata. An interrupted deletion can repeat safely. Live event
associations exclude a reservation from cleanup.

The quota is logical ciphertext capacity, including the per-chunk tags. It
charges the complete reservation before any bytes arrive and continues to
charge sealed and associated objects. Filesystem allocation units, directory
entries, temporary writes, PostgreSQL storage and backups are outside this
calculation. Configure sufficient physical headroom for those costs.

The client commits encrypted chunks and vault-sealed transfer metadata to
SQLite before uploading. Recovery reopens the same reservation and replays
the original authenticated ciphertext. The accepted message transaction in
the vault removes its local staging record. Failed sends retain it for
explicit handling. Download verification writes only to private staging
until both the per-chunk checks and complete ciphertext digest succeed.

The server keeps ciphertext beneath `attachment-blobs` in its persistent data
directory. Back up that directory and PostgreSQL from a consistent stopped
deployment or coordinated snapshot. Restore both before starting the
server, and verify referenced ciphertext with a client holding the original
descriptor. Restoring only the database cannot restore attachment bytes.
