//! Public sizing and identifier binding for the encrypted attachment format.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const ATTACHMENT_FORMAT_V1: u16 = 1;
pub const ATTACHMENT_FEATURE: &str = "attachments-v1";
pub const ATTACHMENT_FEATURE_HEADER: &str = "cords-attachment-format";
pub const ATTACHMENT_FORMAT_HEADER_V1: &str = "1";
pub const MAX_PLAINTEXT_BYTES: u64 = 100 * 1024 * 1024;
pub const PLAINTEXT_CHUNK_BYTES: u64 = 256 * 1024;
pub const AUTH_TAG_BYTES: u64 = 16;

/// Request to reserve a transfer. This is identical for public and MLS routes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachmentUploadV1 {
    pub format: u16,
    pub server_id: String,
    pub route_id: Uuid,
    pub upload_id: Uuid,
    pub ciphertext_len: u64,
}

impl AttachmentUploadV1 {
    #[must_use]
    pub fn layout(&self) -> Option<ChunkLayout> {
        if self.format != ATTACHMENT_FORMAT_V1 || self.route_id.is_nil() || self.upload_id.is_nil()
        {
            return None;
        }
        ChunkLayout::from_ciphertext_len(self.ciphertext_len)
    }
}

/// Relay-visible metadata. The server assigns the object ID to the reservation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachmentManifestV1 {
    pub object_id: Uuid,
    pub upload: AttachmentUploadV1,
}

/// Opaque association for the event acceptance transaction. The relay must
/// match the reservation's route and uploader before accepting the event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachmentReferenceV1 {
    pub object_id: Uuid,
    pub server_id: String,
}

/// Authenticated by the enclosing message. On an MLS route the entire
/// descriptor is inside the MLS ciphertext.
#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachmentDescriptorV1 {
    pub format: u16,
    pub server_id: String,
    pub object_id: Uuid,
    pub ciphertext_len: u64,
    pub ciphertext_hash: [u8; 32],
    pub plaintext_len: u64,
    pub filename: String,
    pub media_type: String,
    pub stream_header: [u8; 16],
    pub attachment_key: [u8; 32],
}

impl std::fmt::Debug for AttachmentDescriptorV1 {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AttachmentDescriptorV1")
            .field("object_id", &self.object_id)
            .finish_non_exhaustive()
    }
}

impl AttachmentDescriptorV1 {
    /// Validate the descriptor against metadata obtained from the authenticated
    /// relay for the route whose message carried it.
    #[must_use]
    pub fn layout_for(
        &self,
        route_id: Uuid,
        manifest: &AttachmentManifestV1,
    ) -> Option<ChunkLayout> {
        let layout = manifest.upload.layout()?;
        if self.format != manifest.upload.format
            || self.server_id != manifest.upload.server_id
            || self.object_id.is_nil()
            || self.object_id != manifest.object_id
            || route_id != manifest.upload.route_id
            || self.ciphertext_len != manifest.upload.ciphertext_len
            || self.plaintext_len != layout.plaintext_len()
            || !valid_display_filename(&self.filename)
            || !valid_media_type(&self.media_type)
        {
            return None;
        }
        Some(layout)
    }
}

fn valid_display_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.trim() == name
        && !name.ends_with('.')
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        })
}

fn valid_media_type(media_type: &str) -> bool {
    let Some((kind, subtype)) = media_type.split_once('/') else {
        return false;
    };
    media_type.len() <= 127
        && [kind, subtype].into_iter().all(|token| {
            !token.is_empty()
                && token.bytes().all(|b| {
                    b.is_ascii_alphanumeric()
                        || matches!(
                            b,
                            b'!' | b'#' | b'$' | b'&' | b'^' | b'_' | b'.' | b'+' | b'-'
                        )
                })
        })
}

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
    pub fn from_ciphertext_len(ciphertext_len: u64) -> Option<Self> {
        let count = ciphertext_len.div_ceil(PLAINTEXT_CHUNK_BYTES + AUTH_TAG_BYTES);
        let layout = Self::new(ciphertext_len.checked_sub(count * AUTH_TAG_BYTES)?)?;
        (layout.ciphertext_len() == ciphertext_len).then_some(layout)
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

    #[must_use]
    pub fn ciphertext_chunk_len(self, index: u64) -> Option<usize> {
        self.plaintext_chunk_len(index)?
            .checked_add(usize::try_from(AUTH_TAG_BYTES).ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ciphertext_bounds_have_a_unique_layout() {
        for length in [
            0,
            1,
            PLAINTEXT_CHUNK_BYTES - 1,
            PLAINTEXT_CHUNK_BYTES,
            PLAINTEXT_CHUNK_BYTES + 1,
            MAX_PLAINTEXT_BYTES,
        ] {
            let layout = ChunkLayout::new(length).unwrap();
            let decoded = ChunkLayout::from_ciphertext_len(layout.ciphertext_len()).unwrap();
            assert_eq!(decoded.plaintext_len(), length);
            let chunk_sum: u64 = (0..decoded.chunk_count())
                .map(|index| u64::try_from(decoded.ciphertext_chunk_len(index).unwrap()).unwrap())
                .sum();
            assert_eq!(chunk_sum, layout.ciphertext_len());
        }
        for invalid in [
            0,
            AUTH_TAG_BYTES - 1,
            PLAINTEXT_CHUNK_BYTES + AUTH_TAG_BYTES + 1,
            PLAINTEXT_CHUNK_BYTES + 2 * AUTH_TAG_BYTES,
            ChunkLayout::new(MAX_PLAINTEXT_BYTES)
                .unwrap()
                .ciphertext_len()
                + 1,
            u64::MAX,
        ] {
            assert!(ChunkLayout::from_ciphertext_len(invalid).is_none());
        }
    }

    #[test]
    fn descriptor_is_bound_to_relay_metadata_and_validates_display_fields() {
        let route_id = Uuid::from_u128(1);
        let object_id = Uuid::from_u128(2);
        let manifest = AttachmentManifestV1 {
            object_id,
            upload: AttachmentUploadV1 {
                format: ATTACHMENT_FORMAT_V1,
                server_id: "fixture-server".into(),
                route_id,
                upload_id: Uuid::from_u128(3),
                ciphertext_len: AUTH_TAG_BYTES + 10,
            },
        };
        let mut descriptor = AttachmentDescriptorV1 {
            format: ATTACHMENT_FORMAT_V1,
            server_id: manifest.upload.server_id.clone(),
            object_id,
            ciphertext_len: manifest.upload.ciphertext_len,
            ciphertext_hash: [78; 32],
            plaintext_len: 10,
            filename: "résumé.txt".to_owned(),
            media_type: "text/plain".to_owned(),
            stream_header: [98; 16],
            attachment_key: [123; 32],
        };
        assert!(descriptor.layout_for(route_id, &manifest).is_some());
        let debug = format!("{descriptor:?}");
        for private in [
            "résumé.txt",
            "text/plain",
            "123",
            "attachment_key",
            "stream_header",
        ] {
            assert!(!debug.contains(private));
        }
        assert!(
            descriptor
                .layout_for(Uuid::from_u128(4), &manifest)
                .is_none()
        );
        descriptor.object_id = Uuid::from_u128(5);
        assert!(descriptor.layout_for(route_id, &manifest).is_none());
        descriptor.object_id = object_id;
        for unsafe_name in [
            "../secret",
            "..\\secret",
            "C:secret",
            ".",
            "x\n.txt",
            " padded ",
        ] {
            descriptor.filename = unsafe_name.to_owned();
            assert!(descriptor.layout_for(route_id, &manifest).is_none());
        }
        descriptor.filename = "ok.txt".to_owned();
        descriptor.media_type = "text/plain; charset=utf-8".to_owned();
        assert!(descriptor.layout_for(route_id, &manifest).is_none());
        descriptor.media_type = "text/plain".to_owned();
        descriptor.plaintext_len += 1;
        assert!(descriptor.layout_for(route_id, &manifest).is_none());
    }
}
