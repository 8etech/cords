//! Fixed authenticated chunks and complete ciphertext verification.
//! Plaintext returned here must stay in private staging until verification.

use chacha20poly1305::{
    KeyInit as _, XChaCha20Poly1305, XNonce,
    aead::{Aead as _, Payload},
};
use cords_protocol::attachments::{AUTH_TAG_BYTES, AttachmentBinding, ChunkLayout};
use rand_core::{OsRng, RngCore as _};
use sha2::{Digest as _, Sha256};
use std::fmt;
use zeroize::Zeroizing;

const DOMAIN: &[u8] = b"CORDS-ATTACHMENT-CHUNK-V1";

#[derive(Debug, thiserror::Error)]
#[error("invalid or unauthenticated attachment chunk")]
pub struct AttachmentError;

pub struct AttachmentSecrets {
    pub key: Zeroizing<[u8; 32]>,
    pub stream_header: [u8; 16],
}

impl fmt::Debug for AttachmentSecrets {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AttachmentSecrets")
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct AttachmentEncryptor {
    binding: AttachmentBinding,
    layout: ChunkLayout,
    secrets: AttachmentSecrets,
    next_chunk: u64,
    ciphertext_hash: Sha256,
}

#[derive(Debug)]
pub struct SealedAttachment {
    pub secrets: AttachmentSecrets,
    pub ciphertext_hash: [u8; 32],
}

impl AttachmentEncryptor {
    #[must_use]
    pub fn new(binding: AttachmentBinding, layout: ChunkLayout) -> Self {
        let key = crate::protection::random_key();
        let mut stream_header = [0; 16];
        OsRng.fill_bytes(&mut stream_header);
        Self {
            binding,
            layout,
            secrets: AttachmentSecrets { key, stream_header },
            next_chunk: 0,
            ciphertext_hash: Sha256::new(),
        }
    }

    /// Encrypt the next chunk. Resumable transfer must retry the resulting
    /// ciphertext bytes. A replacement stream starts with new key material.
    ///
    /// # Errors
    /// Returns an error for a wrong chunk size or an exhausted stream.
    pub fn seal_next(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, AttachmentError> {
        let index = self.next_chunk;
        if self.layout.plaintext_chunk_len(index) != Some(plaintext.len()) {
            return Err(AttachmentError);
        }
        let (nonce, aad) =
            chunk_parameters(self.binding, self.layout, self.secrets.stream_header, index);
        let ciphertext = XChaCha20Poly1305::new((&*self.secrets.key).into())
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| AttachmentError)?;
        self.next_chunk += 1;
        self.ciphertext_hash.update(&ciphertext);
        Ok(ciphertext)
    }

    /// # Errors
    /// Returns an error if any chunk is still missing.
    pub fn finish(self) -> Result<SealedAttachment, AttachmentError> {
        if self.next_chunk == self.layout.chunk_count() {
            Ok(SealedAttachment {
                secrets: self.secrets,
                ciphertext_hash: self.ciphertext_hash.finalize().into(),
            })
        } else {
            Err(AttachmentError)
        }
    }
}

#[derive(Debug)]
pub struct AttachmentVerifier<'a> {
    binding: AttachmentBinding,
    layout: ChunkLayout,
    secrets: &'a AttachmentSecrets,
    expected_ciphertext_hash: [u8; 32],
    next_chunk: u64,
    ciphertext_hash: Sha256,
}

impl<'a> AttachmentVerifier<'a> {
    #[must_use]
    pub fn new(
        binding: AttachmentBinding,
        layout: ChunkLayout,
        secrets: &'a AttachmentSecrets,
        expected_ciphertext_hash: [u8; 32],
    ) -> Self {
        Self {
            binding,
            layout,
            secrets,
            expected_ciphertext_hash,
            next_chunk: 0,
            ciphertext_hash: Sha256::new(),
        }
    }

    /// Open the next authenticated chunk for private staging.
    ///
    /// # Errors
    /// Returns an error when the next chunk is invalid or fails authentication.
    pub fn open_next(&mut self, ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, AttachmentError> {
        let plaintext = open_chunk(
            self.binding,
            self.layout,
            self.secrets,
            self.next_chunk,
            ciphertext,
        )?;
        self.next_chunk += 1;
        self.ciphertext_hash.update(ciphertext);
        Ok(plaintext)
    }

    /// Complete verification before publishing any staged plaintext.
    ///
    /// # Errors
    /// Returns an error when the stream is incomplete or the digest differs.
    pub fn finish(self) -> Result<(), AttachmentError> {
        let actual: [u8; 32] = self.ciphertext_hash.finalize().into();
        if self.next_chunk != self.layout.chunk_count() || actual != self.expected_ciphertext_hash {
            return Err(AttachmentError);
        }
        Ok(())
    }
}

fn open_chunk(
    binding: AttachmentBinding,
    layout: ChunkLayout,
    secrets: &AttachmentSecrets,
    index: u64,
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, AttachmentError> {
    let plaintext_len = layout.plaintext_chunk_len(index).ok_or(AttachmentError)?;
    let tag_len = usize::try_from(AUTH_TAG_BYTES).map_err(|_| AttachmentError)?;
    if ciphertext.len() != plaintext_len + tag_len {
        return Err(AttachmentError);
    }
    let (nonce, aad) = chunk_parameters(binding, layout, secrets.stream_header, index);
    XChaCha20Poly1305::new((&*secrets.key).into())
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| AttachmentError)
}

fn chunk_parameters(
    binding: AttachmentBinding,
    layout: ChunkLayout,
    stream_header: [u8; 16],
    index: u64,
) -> (XNonce, Vec<u8>) {
    let mut nonce = [0; 24];
    nonce[..16].copy_from_slice(&stream_header);
    nonce[16..].copy_from_slice(&index.to_be_bytes());
    let mut aad = Vec::with_capacity(DOMAIN.len() + 80);
    aad.extend_from_slice(DOMAIN);
    aad.extend_from_slice(&binding.server_id);
    aad.extend_from_slice(&binding.route_id);
    aad.extend_from_slice(&binding.object_id);
    aad.extend_from_slice(&layout.plaintext_len().to_be_bytes());
    aad.extend_from_slice(&index.to_be_bytes());
    (nonce.into(), aad)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cords_protocol::attachments::{MAX_PLAINTEXT_BYTES, PLAINTEXT_CHUNK_BYTES};

    const BINDING: AttachmentBinding = AttachmentBinding {
        server_id: [1; 32],
        route_id: [2; 16],
        object_id: [3; 16],
    };

    #[test]
    fn libsodium_interoperability_vector() -> Result<(), AttachmentError> {
        let layout = ChunkLayout::new(5).ok_or(AttachmentError)?;
        let mut encryptor = AttachmentEncryptor {
            binding: BINDING,
            layout,
            secrets: AttachmentSecrets {
                key: Zeroizing::new(std::array::from_fn(|i| u8::try_from(i).unwrap())),
                stream_header: std::array::from_fn(|i| u8::try_from(i).unwrap()),
            },
            next_chunk: 0,
            ciphertext_hash: Sha256::new(),
        };
        let expected = [
            0x0b, 0x47, 0x57, 0xee, 0x33, 0xb7, 0xf2, 0x4e, 0x13, 0x85, 0x0f, 0x12, 0xfc, 0xa5,
            0x64, 0xd9, 0x17, 0x78, 0x82, 0x16, 0x19,
        ];
        assert_eq!(encryptor.seal_next(b"cords")?, expected);
        let sealed = encryptor.finish()?;
        let mut verifier =
            AttachmentVerifier::new(BINDING, layout, &sealed.secrets, sealed.ciphertext_hash);
        assert_eq!(verifier.open_next(&expected)?.as_slice(), b"cords");
        verifier.finish()?;
        Ok(())
    }

    #[test]
    fn authenticates_order_binding_length_and_empty_input() -> Result<(), AttachmentError> {
        assert!(ChunkLayout::new(MAX_PLAINTEXT_BYTES + 1).is_none());
        let empty = ChunkLayout::new(0).ok_or(AttachmentError)?;
        assert!(AttachmentEncryptor::new(BINDING, empty).finish().is_err());
        let mut stream = AttachmentEncryptor::new(BINDING, empty);
        let ciphertext = stream.seal_next(&[])?;
        assert!(stream.seal_next(&[]).is_err());
        let secrets = stream.finish()?.secrets;
        assert!(open_chunk(BINDING, empty, &secrets, 0, &ciphertext)?.is_empty());

        let layout = ChunkLayout::new(2 * PLAINTEXT_CHUNK_BYTES).ok_or(AttachmentError)?;
        let chunk = vec![4; layout.plaintext_chunk_len(0).ok_or(AttachmentError)?];
        let mut stream = AttachmentEncryptor::new(BINDING, layout);
        let first = stream.seal_next(&chunk)?;
        let second = stream.seal_next(&chunk)?;
        let sealed = stream.finish()?;
        let secrets = sealed.secrets;
        assert_eq!(
            open_chunk(BINDING, layout, &secrets, 1, &second)?.as_slice(),
            chunk
        );
        assert!(open_chunk(BINDING, layout, &secrets, 0, &second).is_err());
        let wrong_object = AttachmentBinding {
            object_id: [5; 16],
            ..BINDING
        };
        assert!(open_chunk(wrong_object, layout, &secrets, 0, &first).is_err());
        let wrong_server = AttachmentBinding {
            server_id: [7; 32],
            ..BINDING
        };
        assert!(open_chunk(wrong_server, layout, &secrets, 0, &first).is_err());
        let wrong_route = AttachmentBinding {
            route_id: [8; 16],
            ..BINDING
        };
        assert!(open_chunk(wrong_route, layout, &secrets, 0, &first).is_err());
        let wrong_size = ChunkLayout::new(2 * PLAINTEXT_CHUNK_BYTES - 1).ok_or(AttachmentError)?;
        assert!(open_chunk(BINDING, wrong_size, &secrets, 0, &first).is_err());
        assert!(open_chunk(BINDING, layout, &secrets, 0, &first[1..]).is_err());

        let mut verifier =
            AttachmentVerifier::new(BINDING, layout, &secrets, sealed.ciphertext_hash);
        assert!(verifier.open_next(&second).is_err());
        verifier.open_next(&first)?;
        assert!(verifier.finish().is_err());
        let mut verifier = AttachmentVerifier::new(BINDING, layout, &secrets, [0; 32]);
        verifier.open_next(&first)?;
        verifier.open_next(&second)?;
        assert!(verifier.finish().is_err());
        Ok(())
    }
}
