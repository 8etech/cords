use super::*;
use cords_crypto::attachments::{AttachmentEncryptor, AttachmentSecrets, AttachmentVerifier};
use cords_protocol::attachments::{
    ATTACHMENT_FORMAT_V1, AttachmentBinding, AttachmentDescriptorV1, AttachmentManifestV1,
    AttachmentUploadV1, ChunkLayout,
};
use std::io::{Read, Write};
use uuid::Uuid;

impl Client {
    /// Reserve a new upload or recover the manifest for the same request ID.
    ///
    /// # Errors
    /// Fails on authorization, transport, or inconsistent manifest metadata.
    pub async fn reserve_attachment(
        &mut self,
        upload: &AttachmentUploadV1,
    ) -> Result<AttachmentManifestV1> {
        self.ensure_session().await?;
        let manifest: AttachmentManifestV1 = self.post("/api/v1/attachments", upload, true).await?;
        ensure!(
            &manifest.upload == upload && !manifest.object_id.is_nil(),
            "inconsistent attachment reservation"
        );
        Ok(manifest)
    }

    /// Submit an immutable ciphertext chunk. Resume by replaying identical bytes.
    ///
    /// # Errors
    /// Fails on invalid size, transport, authorization, or a conflicting retry.
    pub async fn submit_attachment_chunk(
        &mut self,
        manifest: &AttachmentManifestV1,
        index: u64,
        bytes: Vec<u8>,
    ) -> Result<()> {
        ensure!(
            manifest
                .upload
                .layout()
                .and_then(|layout| layout.ciphertext_chunk_len(index))
                == Some(bytes.len()),
            "invalid attachment chunk"
        );
        self.attachment_request(
            reqwest::Method::PUT,
            &format!("/{}/{index}", manifest.object_id),
            Some(bytes),
        )
        .await?;
        Ok(())
    }

    /// # Errors
    /// Fails if the reservation is incomplete, unavailable, or unauthorized.
    pub async fn seal_attachment(&mut self, object: Uuid) -> Result<()> {
        self.attachment_request(reqwest::Method::POST, &format!("/{object}/finalize"), None)
            .await?;
        Ok(())
    }

    /// # Errors
    /// Fails if the reservation is unavailable, associated, or unauthorized.
    pub async fn cancel_attachment(&mut self, object: Uuid) -> Result<()> {
        self.attachment_request(reqwest::Method::DELETE, &format!("/{object}"), None)
            .await?;
        Ok(())
    }

    /// Stream a new file to a new reservation and seal it before returning the descriptor.
    ///
    /// # Errors
    /// Fails on invalid metadata, size, input, cryptography or transfer failure.
    pub async fn upload_attachment(
        &mut self,
        route: Uuid,
        plaintext_len: u64,
        filename: String,
        media_type: String,
        mut source: impl Read,
    ) -> Result<AttachmentDescriptorV1> {
        let layout = ChunkLayout::new(plaintext_len).context("attachment exceeds size limit")?;
        let manifest = self
            .reserve_attachment(&AttachmentUploadV1 {
                format: ATTACHMENT_FORMAT_V1,
                route_id: route,
                upload_id: Uuid::now_v7(),
                ciphertext_len: layout.ciphertext_len(),
            })
            .await?;
        let mut encryptor = AttachmentEncryptor::new(self.attachment_binding(&manifest)?, layout);
        for index in 0..layout.chunk_count() {
            let mut plaintext = Zeroizing::new(vec![
                0;
                layout
                    .plaintext_chunk_len(index)
                    .context("invalid chunk")?
            ]);
            source.read_exact(&mut plaintext)?;
            self.submit_attachment_chunk(&manifest, index, encryptor.seal_next(&plaintext)?)
                .await?;
        }
        ensure!(source.read(&mut [0])? == 0, "attachment length changed");
        let sealed = encryptor.finish()?;
        let descriptor = AttachmentDescriptorV1 {
            format: ATTACHMENT_FORMAT_V1,
            object_id: manifest.object_id,
            ciphertext_len: layout.ciphertext_len(),
            ciphertext_hash: sealed.ciphertext_hash,
            plaintext_len,
            filename,
            media_type,
            stream_header: sealed.secrets.stream_header,
            attachment_key: *sealed.secrets.key,
        };
        descriptor
            .layout_for(route, &manifest)
            .context("invalid attachment metadata")?;
        self.seal_attachment(manifest.object_id).await?;
        Ok(descriptor)
    }

    /// Verify an attachment into private staging. Publish the staged bytes only
    /// after success. The descriptor must come from an authenticated message.
    ///
    /// # Errors
    /// Fails on authorization, transfer, staging, or any authentication mismatch.
    pub async fn download_attachment(
        &mut self,
        route: Uuid,
        descriptor: &AttachmentDescriptorV1,
        mut staging: impl Write,
    ) -> Result<()> {
        self.ensure_session().await?;
        let manifest: AttachmentManifestV1 = self
            .get(&format!("/api/v1/attachments/{}", descriptor.object_id))
            .await?;
        let layout = descriptor
            .layout_for(route, &manifest)
            .context("attachment association mismatch")?;
        let secrets = AttachmentSecrets {
            key: Zeroizing::new(descriptor.attachment_key),
            stream_header: descriptor.stream_header,
        };
        let mut verifier = AttachmentVerifier::new(
            self.attachment_binding(&manifest)?,
            layout,
            &secrets,
            descriptor.ciphertext_hash,
        );
        for index in 0..layout.chunk_count() {
            let expected = layout
                .ciphertext_chunk_len(index)
                .context("invalid chunk")?;
            let mut response = self
                .attachment_request(
                    reqwest::Method::GET,
                    &format!("/{}/{index}", manifest.object_id),
                    None,
                )
                .await?;
            let mut ciphertext = Vec::with_capacity(expected);
            while let Some(part) = response.chunk().await? {
                ensure!(
                    part.len() <= expected - ciphertext.len(),
                    "oversized attachment chunk"
                );
                ciphertext.extend_from_slice(&part);
            }
            staging.write_all(&verifier.open_next(&ciphertext)?)?;
        }
        verifier.finish()?;
        staging.flush()?;
        Ok(())
    }

    fn attachment_binding(&self, manifest: &AttachmentManifestV1) -> Result<AttachmentBinding> {
        Ok(AttachmentBinding {
            server_id: decode(&self.durable.server_id)?
                .try_into()
                .ok()
                .context("invalid server ID")?,
            route_id: *manifest.upload.route_id.as_bytes(),
            object_id: *manifest.object_id.as_bytes(),
        })
    }

    async fn attachment_request(
        &mut self,
        method: reqwest::Method,
        suffix: &str,
        body: Option<Vec<u8>>,
    ) -> Result<reqwest::Response> {
        self.ensure_session().await?;
        let session = self.durable.session.as_ref().context("not authenticated")?;
        let mut request = self
            .http
            .request(
                method,
                format!("{}/api/v1/attachments{suffix}", self.durable.origin),
            )
            .bearer_auth(&session.token);
        if let Some(body) = body {
            request = request
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(body);
        }
        Ok(request.send().await?.error_for_status()?)
    }
}
