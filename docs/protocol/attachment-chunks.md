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
