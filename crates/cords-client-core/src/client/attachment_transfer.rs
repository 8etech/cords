use super::*;
use cords_crypto::attachments::{AttachmentEncryptor, AttachmentSecrets, AttachmentVerifier};
use cords_protocol::attachments::{
    ATTACHMENT_FORMAT_V1, AttachmentBinding, AttachmentDescriptorV1, AttachmentManifestV1,
    AttachmentUploadV1, ChunkLayout,
};
use std::io::{Read, Write};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
struct StagedAttachment {
    manifest: AttachmentManifestV1,
    descriptor: AttachmentDescriptorV1,
}

impl Client {
    /// Whether the active server advertised attachment support in pinned discovery.
    #[must_use]
    pub fn supports_attachments(&self) -> bool {
        self.durable
            .server_features
            .get(&self.durable.server_id)
            .is_some_and(|features| {
                features
                    .iter()
                    .any(|feature| feature == cords_protocol::attachments::ATTACHMENT_FEATURE)
            })
    }

    pub(super) fn require_attachment_support(&self) -> Result<()> {
        ensure!(
            self.supports_attachments(),
            "CORDS_ATTACHMENT_FORMAT_REQUIRED"
        );
        Ok(())
    }
    /// Reserve a new upload or recover the manifest for the same request ID.
    ///
    /// # Errors
    /// Fails on authorization, transport, or inconsistent manifest metadata.
    pub async fn reserve_attachment(
        &mut self,
        upload: &AttachmentUploadV1,
    ) -> Result<AttachmentManifestV1> {
        self.require_attachment_support()?;
        ensure!(
            upload.server_id == self.durable.server_id,
            "attachment server binding mismatch"
        );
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
        self.discard_attachment_staging(object).await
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
        source: impl Read,
    ) -> Result<AttachmentDescriptorV1> {
        let object = self
            .stage_attachment(route, plaintext_len, filename, media_type, source)
            .await?;
        self.resume_attachment(object).await
    }

    /// Create restart-safe local ciphertext and sealed metadata for a new reservation.
    ///
    /// # Errors
    /// Fails if reservation, local storage, encryption or input validation fails.
    pub async fn stage_attachment(
        &mut self,
        route: Uuid,
        plaintext_len: u64,
        filename: String,
        media_type: String,
        mut source: impl Read,
    ) -> Result<Uuid> {
        let layout = ChunkLayout::new(plaintext_len).context("attachment exceeds size limit")?;
        let staged_count: i64 = sqlx::query_scalar("SELECT count(*) FROM attachment_staging")
            .fetch_one(self.store.pool())
            .await?;
        ensure!(staged_count < 8, "local attachment staging limit reached");
        let manifest = self
            .reserve_attachment(&AttachmentUploadV1 {
                format: ATTACHMENT_FORMAT_V1,
                server_id: self.durable.server_id.clone(),
                route_id: route,
                upload_id: Uuid::now_v7(),
                ciphertext_len: layout.ciphertext_len(),
            })
            .await?;
        let mut encryptor = AttachmentEncryptor::new(self.attachment_binding(&manifest)?, layout);
        let server = &self.durable.server_id;
        let object = manifest.object_id.to_string();
        let mut tx = self.store.pool().begin().await?;
        sqlx::query(
            "INSERT INTO attachment_staging(server_id,object_id,sealed_metadata) VALUES (?1,?2,x'')",
        )
            .bind(server)
            .bind(&object)
            .execute(&mut *tx)
            .await?;
        for index in 0..layout.chunk_count() {
            let mut plaintext = Zeroizing::new(vec![
                0;
                layout
                    .plaintext_chunk_len(index)
                    .context("invalid chunk")?
            ]);
            source.read_exact(&mut plaintext)?;
            sqlx::query("INSERT INTO attachment_staged_chunks VALUES (?1,?2,?3,?4)")
                .bind(server)
                .bind(&object)
                .bind(i64::try_from(index)?)
                .bind(encryptor.seal_next(&plaintext)?)
                .execute(&mut *tx)
                .await?;
        }
        ensure!(source.read(&mut [0])? == 0, "attachment length changed");
        let sealed = encryptor.finish()?;
        let descriptor = AttachmentDescriptorV1 {
            format: ATTACHMENT_FORMAT_V1,
            server_id: manifest.upload.server_id.clone(),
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
        let id = manifest.object_id;
        let metadata = Zeroizing::new(serde_json::to_vec(&StagedAttachment {
            manifest,
            descriptor,
        })?);
        let sealed = protection::seal(&self.key, self.staging_context(id).as_bytes(), &metadata)?;
        sqlx::query(
            "UPDATE attachment_staging SET sealed_metadata=?3 WHERE server_id=?1 AND object_id=?2",
        )
        .bind(server)
        .bind(&object)
        .bind(sealed)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Enumerate recoverable stages scoped to the active pinned server and vault.
    ///
    /// # Errors
    /// Fails if the vault cannot read its transfer records.
    pub async fn staged_attachment_ids(&self) -> Result<Vec<Uuid>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT object_id FROM attachment_staging WHERE server_id=?1 ORDER BY object_id",
        )
        .bind(&self.durable.server_id)
        .fetch_all(self.store.pool())
        .await?;
        ids.into_iter()
            .map(|id| Ok(Uuid::parse_str(&id)?))
            .collect()
    }

    /// List unsubmitted attachments for the given route in the active server and vault.
    ///
    /// # Errors
    /// Fails if local staging metadata cannot be read or authenticated.
    pub async fn attachment_drafts(&self, route: Uuid) -> Result<Vec<(Uuid, String)>> {
        let rows: Vec<(String, Vec<u8>)> = sqlx::query_as(
            "SELECT object_id,sealed_metadata FROM attachment_staging
             WHERE server_id=?1 AND owned=0 ORDER BY object_id",
        )
        .bind(&self.durable.server_id)
        .fetch_all(self.store.pool())
        .await?;
        let mut drafts = Vec::new();
        for (object, sealed) in rows {
            let object = object.parse()?;
            let stage: StagedAttachment = serde_json::from_slice(&protection::open(
                &self.key,
                self.staging_context(object).as_bytes(),
                &sealed,
            )?)?;
            if stage.manifest.upload.route_id == route {
                drafts.push((object, stage.descriptor.filename));
            }
        }
        Ok(drafts)
    }

    /// Resume an upload with byte-identical ciphertext and a fresh authorization check.
    ///
    /// # Errors
    /// Fails if the stage, reservation or ciphertext is invalid, expired, or denied.
    pub async fn resume_attachment(&mut self, object: Uuid) -> Result<AttachmentDescriptorV1> {
        self.resume_attachment_with_progress(object, |_, _| {})
            .await
    }

    /// Replay a staged object and report the number of submitted chunks.
    ///
    /// # Errors
    /// Fails on invalid local state, denied access, or failed transfer.
    pub async fn resume_attachment_with_progress(
        &mut self,
        object: Uuid,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<AttachmentDescriptorV1> {
        let id = object.to_string();
        let sealed: Vec<u8> = sqlx::query_scalar(
            "SELECT sealed_metadata FROM attachment_staging WHERE server_id=?1 AND object_id=?2",
        )
        .bind(&self.durable.server_id)
        .bind(&id)
        .fetch_one(self.store.pool())
        .await?;
        let stage: StagedAttachment = serde_json::from_slice(&protection::open(
            &self.key,
            self.staging_context(object).as_bytes(),
            &sealed,
        )?)?;
        let manifest = self.reserve_attachment(&stage.manifest.upload).await?;
        ensure!(
            manifest == stage.manifest && object == manifest.object_id,
            "attachment reservation changed"
        );
        let layout = stage
            .descriptor
            .layout_for(manifest.upload.route_id, &manifest)
            .context("invalid attachment stage")?;
        let secrets = AttachmentSecrets {
            key: Zeroizing::new(stage.descriptor.attachment_key),
            stream_header: stage.descriptor.stream_header,
        };
        let mut verifier = AttachmentVerifier::new(
            self.attachment_binding(&manifest)?,
            layout,
            &secrets,
            stage.descriptor.ciphertext_hash,
        );
        progress(0, layout.chunk_count());
        for index in 0..layout.chunk_count() {
            let ciphertext: Vec<u8> = sqlx::query_scalar("SELECT ciphertext FROM attachment_staged_chunks WHERE server_id=?1 AND object_id=?2 AND chunk_index=?3")
                .bind(&self.durable.server_id).bind(&id).bind(i64::try_from(index)?).fetch_one(self.store.pool()).await?;
            verifier.open_next(&ciphertext)?;
            self.submit_attachment_chunk(&manifest, index, ciphertext)
                .await?;
            progress(index + 1, layout.chunk_count());
        }
        verifier.finish()?;
        self.seal_attachment(object).await?;
        Ok(stage.descriptor)
    }

    /// Discard local staging. A remote reservation has its own expiry and cleanup.
    ///
    /// # Errors
    /// Fails if the local vault cannot update transfer state.
    pub async fn discard_attachment_staging(&self, object: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM attachment_staging WHERE server_id=?1 AND object_id=?2")
            .bind(&self.durable.server_id)
            .bind(object.to_string())
            .execute(self.store.pool())
            .await?;
        Ok(())
    }

    fn staging_context(&self, object: Uuid) -> String {
        format!(
            "{}/attachment-stage/{}/{object}/v1",
            self.installation, self.durable.server_id
        )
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
        staging: impl Write,
    ) -> Result<()> {
        self.download_attachment_with_progress(route, descriptor, staging, |_, _| {})
            .await
    }

    async fn download_attachment_with_progress(
        &mut self,
        route: Uuid,
        descriptor: &AttachmentDescriptorV1,
        mut staging: impl Write,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        self.require_attachment_support()?;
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
        progress(0, layout.chunk_count());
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
            progress(index + 1, layout.chunk_count());
        }
        verifier.finish()?;
        staging.flush()?;
        Ok(())
    }

    /// Read the protected descriptor from the active vault and verify the
    /// corresponding object into a caller-owned private staging stream.
    ///
    /// # Errors
    /// Fails on a missing message, invalid association, denial, or corrupt bytes.
    pub async fn download_message_attachment(
        &mut self,
        route: &str,
        message: &str,
        object: Uuid,
        staging: impl Write,
    ) -> Result<()> {
        self.download_message_attachment_with_progress(route, message, object, staging, |_, _| {})
            .await
    }

    /// Save verified content into private staging with per-chunk progress.
    ///
    /// # Errors
    /// Fails on a missing message, invalid association, denial, or corrupt bytes.
    pub async fn download_message_attachment_with_progress(
        &mut self,
        route: &str,
        message: &str,
        object: Uuid,
        staging: impl Write,
        progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        let message = self.cached_message(route, message).await?;
        let descriptor = message
            .attachments
            .iter()
            .find(|file| file.object_id == object)
            .context("Attachment is unavailable on this message")?;
        self.download_attachment_with_progress(route.parse()?, descriptor, staging, progress)
            .await
    }

    fn attachment_binding(&self, manifest: &AttachmentManifestV1) -> Result<AttachmentBinding> {
        ensure!(
            manifest.upload.server_id == self.durable.server_id,
            "attachment server binding mismatch"
        );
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
        self.require_attachment_support()?;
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
