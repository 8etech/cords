//! Public sizing and identifier binding for the encrypted attachment format.

pub const MAX_PLAINTEXT_BYTES: u64 = 100 * 1024 * 1024;
pub const PLAINTEXT_CHUNK_BYTES: u64 = 256 * 1024;
pub const AUTH_TAG_BYTES: u64 = 16;

/// Canonical binary identifiers from the authenticated server and upload route.
#[derive(Clone, Copy, Debug)]
pub struct AttachmentBinding {
    pub server_id: [u8; 32],
    pub route_id: [u8; 16],
    pub object_id: [u8; 16],
}

#[derive(Clone, Copy, Debug)]
pub struct ChunkLayout {
    plaintext_len: u64,
}

impl ChunkLayout {
    #[must_use]
    pub fn new(plaintext_len: u64) -> Option<Self> {
        (plaintext_len <= MAX_PLAINTEXT_BYTES).then_some(Self { plaintext_len })
    }

    #[must_use]
    pub fn plaintext_len(self) -> u64 {
        self.plaintext_len
    }

    #[must_use]
    pub fn chunk_count(self) -> u64 {
        // Authenticate the binding and length even for an empty file.
        self.plaintext_len.max(1).div_ceil(PLAINTEXT_CHUNK_BYTES)
    }

    #[must_use]
    pub fn plaintext_chunk_len(self, index: u64) -> Option<usize> {
        if index >= self.chunk_count() {
            return None;
        }
        usize::try_from(
            (self.plaintext_len - index * PLAINTEXT_CHUNK_BYTES).min(PLAINTEXT_CHUNK_BYTES),
        )
        .ok()
    }

    #[must_use]
    pub fn ciphertext_len(self) -> u64 {
        self.plaintext_len + self.chunk_count() * AUTH_TAG_BYTES
    }
}
