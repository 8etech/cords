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

struct AttachmentTransport {
    http: reqwest::Client,
    origin: String,
    server: String,
    token: Zeroizing<String>,
}

impl AttachmentTransport {
    fn request(&self, method: reqwest::Method, suffix: &str) -> reqwest::RequestBuilder {
        self.http
            .request(
                method,
                format!("{}/api/v1/attachments{suffix}", self.origin),
            )
            .bearer_auth(self.token.as_str())
    }

    fn binding(&self, manifest: &AttachmentManifestV1) -> Result<AttachmentBinding> {
        attachment_binding(&self.server, manifest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reopening_reclaims_only_definitive_rejections_after_interrupted_cleanup() -> Result<()>
    {
        let directory = tempfile::tempdir()?;
        let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
        let password = b"synthetic attachment reclamation vault";
        let mut client = Client::open(directory.path(), &migrations, Some(password), None).await?;
        client.durable.server_id = "synthetic-server".into();
        let route = Uuid::now_v7();
        let mut retained = Vec::new();
        for state in [
            OutgoingState::Rejected,
            OutgoingState::Pending,
            OutgoingState::Uncertain,
        ] {
            let object = Uuid::now_v7();
            let descriptor = AttachmentDescriptorV1 {
                format: ATTACHMENT_FORMAT_V1,
                server_id: client.durable.server_id.clone(),
                object_id: object,
                ciphertext_len: 17,
                ciphertext_hash: [0; 32],
                plaintext_len: 0,
                filename: "synthetic.txt".into(),
                media_type: "text/plain".into(),
                stream_header: [0; 16],
                attachment_key: [0; 32],
            };
            let stage = StagedAttachment {
                manifest: AttachmentManifestV1 {
                    object_id: object,
                    upload: AttachmentUploadV1 {
                        format: ATTACHMENT_FORMAT_V1,
                        server_id: client.durable.server_id.clone(),
                        route_id: route,
                        upload_id: Uuid::now_v7(),
                        ciphertext_len: 17,
                    },
                },
                descriptor: descriptor.clone(),
            };
            let sealed = protection::seal(
                &client.key,
                client.staging_context(object).as_bytes(),
                &Zeroizing::new(serde_json::to_vec(&stage)?),
            )?;
            sqlx::query("INSERT INTO attachment_staging(server_id,object_id,sealed_metadata) VALUES (?1,?2,?3)")
                .bind(&client.durable.server_id).bind(object.to_string()).bind(sealed)
                .execute(client.store.pool()).await?;
            let message = Message {
                schema_version: 1,
                message_id: id(),
                sender_account_id: client.status().account_id,
                sender_device_id: client.status().device_id,
                client_timestamp: now()?,
                event_kind: "message.create".into(),
                body: "synthetic outgoing".into(),
                attachments: vec![descriptor],
            };
            client
                .persist(&[(route.to_string(), 0, message.clone())], &[])
                .await?;
            let key = client.outgoing_key(&route.to_string(), &message.message_id);
            client.durable.outgoing.insert(key, state);
            if state != OutgoingState::Rejected {
                retained.push(object);
            }
        }
        // The older transaction committed the rejected state without deleting
        // the staging row. Simulate also interrupting the recovery transaction.
        client.persist(&[], &[]).await?;
        sqlx::query(
            "CREATE TRIGGER interrupt_reclamation BEFORE DELETE ON attachment_staging
                     BEGIN SELECT RAISE(ABORT,'injected reclamation failure'); END",
        )
        .execute(client.store.pool())
        .await?;
        assert!(client.reclaim_rejected_attachment_stages().await.is_err());
        assert_eq!(client.staged_attachment_ids().await?.len(), 3);
        sqlx::query("DROP TRIGGER interrupt_reclamation")
            .execute(client.store.pool())
            .await?;
        client.shutdown().await;
        let client = Client::open(directory.path(), &migrations, Some(password), None).await?;
        assert_eq!(client.staged_attachment_ids().await?, retained);
        assert!(client.attachment_drafts(route).await?.is_empty());
        assert_eq!(client.history(&route.to_string()).await?.len(), 3);
        Ok(())
    }
}

/// Authenticated transfer limited to previously validated draft objects.
pub struct PreparedAttachmentUpload {
    transport: AttachmentTransport,
    store: SqliteStore,
    stages: Vec<StagedAttachment>,
}

/// Authenticated download bound to an attachment in one cached message.
pub struct PreparedAttachmentDownload {
    transport: AttachmentTransport,
    route: Uuid,
    descriptor: AttachmentDescriptorV1,
}

impl std::fmt::Debug for PreparedAttachmentUpload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedAttachmentUpload")
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for PreparedAttachmentDownload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedAttachmentDownload")
            .finish_non_exhaustive()
    }
}

impl Client {
    async fn attachment_transport(&mut self) -> Result<AttachmentTransport> {
        self.require_attachment_support()?;
        self.ensure_session().await?;
        let session = self.durable.session.as_ref().context("not authenticated")?;
        Ok(AttachmentTransport {
            http: self.active_http().clone(),
            origin: self.durable.origin.clone(),
            server: self.durable.server_id.clone(),
            token: Zeroizing::new(session.token.clone()),
        })
    }

    /// Prepare a bounded upload without lending mutable account or MLS state.
    ///
    /// # Errors
    /// Fails if any object is absent, owned by an outgoing record, or outside the route.
    pub async fn prepare_attachment_upload(
        &mut self,
        route: Uuid,
        objects: &[Uuid],
    ) -> Result<PreparedAttachmentUpload> {
        ensure!(
            !objects.is_empty() && objects.len() <= 8,
            "Choose one to eight attachments"
        );
        let transport = self.attachment_transport().await?;
        let mut stages = Vec::with_capacity(objects.len());
        for (index, object) in objects.iter().enumerate() {
            ensure!(!objects[..index].contains(object), "Repeated attachment ID");
            let stage = self.read_attachment_stage(*object, true).await?;
            ensure!(
                stage.manifest.upload.route_id == route,
                "Attachment belongs to another draft"
            );
            stages.push(stage);
        }
        Ok(PreparedAttachmentUpload {
            transport,
            store: self.store.clone(),
            stages,
        })
    }

    /// Resolve an authenticated descriptor without lending mutable vault state to the transfer.
    ///
    /// # Errors
    /// Fails if the session is unavailable or the message does not contain the requested attachment.
    pub async fn prepare_attachment_download(
        &mut self,
        route: &str,
        message: &str,
        object: Uuid,
    ) -> Result<PreparedAttachmentDownload> {
        let message = if let Some(t) = self.conversations().into_iter().find(|t| t.id == route) {
            t.messages
                .iter()
                .find(|m| m.message_id == message)
                .context("Missing direct message")?
                .clone()
        } else {
            self.cached_message(route, message).await?
        };
        let descriptor = message
            .attachments
            .into_iter()
            .find(|file| file.object_id == object)
            .context("Attachment is unavailable on this message")?;
        ensure!(
            descriptor.server_id == self.durable.server_id,
            "Select the original file courier"
        );
        Ok(PreparedAttachmentDownload {
            transport: self.attachment_transport().await?,
            route: route.parse()?,
            descriptor,
        })
    }

    pub(super) async fn has_staged_route(&self, server: &str, route: &str) -> Result<bool> {
        let stages:Vec<(String,Vec<u8>)>=sqlx::query_as("SELECT object_id,sealed_metadata FROM attachment_staging WHERE server_id=?1 AND owned=0")
            .bind(server).fetch_all(self.store.pool()).await?;
        for (object, sealed) in stages {
            let stage: StagedAttachment = serde_json::from_slice(&protection::open(
                &self.key,
                format!(
                    "{}/attachment-stage/{server}/{object}/v1",
                    self.installation
                )
                .as_bytes(),
                &sealed,
            )?)?;
            if stage.manifest.upload.route_id.to_string() == route {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(super) async fn update_attachment_stages(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        server: &str,
        route: &str,
        message: &Message,
        terminal: bool,
    ) -> Result<()> {
        for descriptor in &message.attachments {
            let object = descriptor.object_id.to_string();
            let Some(sealed): Option<Vec<u8>> = sqlx::query_scalar(
                "SELECT sealed_metadata FROM attachment_staging WHERE server_id=?1 AND object_id=?2",
            )
            .bind(server)
            .bind(&object)
            .fetch_optional(&mut **tx)
            .await? else {
                continue;
            };
            let stage: StagedAttachment = serde_json::from_slice(&protection::open(
                &self.key,
                format!(
                    "{}/attachment-stage/{server}/{object}/v1",
                    self.installation
                )
                .as_bytes(),
                &sealed,
            )?)?;
            if stage.manifest.upload.route_id.to_string() != route
                || stage.descriptor != *descriptor
            {
                continue;
            }
            let query = if terminal {
                "DELETE FROM attachment_staging WHERE server_id=?1 AND object_id=?2 AND owned=1"
            } else {
                "UPDATE attachment_staging SET owned=1 WHERE server_id=?1 AND object_id=?2"
            };
            sqlx::query(query)
                .bind(server)
                .bind(object)
                .execute(&mut **tx)
                .await?;
        }
        Ok(())
    }

    /// Clean stages stranded by older clients, using authenticated vault state.
    pub(super) async fn reclaim_rejected_attachment_stages(&self) -> Result<()> {
        let mut rejected = self
            .durable
            .outgoing
            .iter()
            .filter_map(|(key, state)| (*state == OutgoingState::Rejected).then_some(key))
            .peekable();
        if rejected.peek().is_none() {
            return Ok(());
        }
        let owned: i64 =
            sqlx::query_scalar("SELECT count(*) FROM attachment_staging WHERE owned=1")
                .fetch_one(self.store.pool())
                .await?;
        if owned == 0 {
            return Ok(());
        }
        let mut tx = self.store.pool().begin().await?;
        for key in rejected {
            let Some((server, rest)) = key.split_once('/') else {
                continue;
            };
            let Some((route, id)) = rest.split_once('/') else {
                continue;
            };
            let Some(sealed): Option<Vec<u8>> = sqlx::query_scalar(
                "SELECT sealed FROM message_cache WHERE server_id=?1 AND route_id=?2 AND message_id=?3",
            )
            .bind(server)
            .bind(route)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await? else {
                continue;
            };
            let message = self.open_cached_message(server, route, id, &sealed)?;
            self.update_attachment_stages(&mut tx, server, route, &message, true)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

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
        let stage = self.read_attachment_stage(object, false).await?;
        let transport = self.attachment_transport().await?;
        transport
            .resume_stage(&self.store, stage, &mut progress)
            .await
    }

    async fn read_attachment_stage(
        &self,
        object: Uuid,
        draft_only: bool,
    ) -> Result<StagedAttachment> {
        let sealed: Vec<u8> = sqlx::query_scalar(
            "SELECT sealed_metadata FROM attachment_staging
             WHERE server_id=?1 AND object_id=?2 AND (?3=0 OR owned=0)",
        )
        .bind(&self.durable.server_id)
        .bind(object.to_string())
        .bind(draft_only)
        .fetch_one(self.store.pool())
        .await?;
        let stage: StagedAttachment = serde_json::from_slice(&protection::open(
            &self.key,
            self.staging_context(object).as_bytes(),
            &sealed,
        )?)?;
        ensure!(
            stage.manifest.object_id == object,
            "attachment reservation changed"
        );
        Ok(stage)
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
        staging: impl Write,
        progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        self.attachment_transport()
            .await?
            .download(route, descriptor, staging, progress)
            .await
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
        let message = if let Some(t) = self.conversations().into_iter().find(|t| t.id == route) {
            t.messages
                .iter()
                .find(|m| m.message_id == message)
                .context("Missing direct message")?
                .clone()
        } else {
            self.cached_message(route, message).await?
        };
        let descriptor = message
            .attachments
            .iter()
            .find(|file| file.object_id == object)
            .context("Attachment is unavailable on this message")?;
        self.download_attachment_with_progress(route.parse()?, descriptor, staging, progress)
            .await
    }

    fn attachment_binding(&self, manifest: &AttachmentManifestV1) -> Result<AttachmentBinding> {
        attachment_binding(&self.durable.server_id, manifest)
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

fn attachment_binding(server: &str, manifest: &AttachmentManifestV1) -> Result<AttachmentBinding> {
    ensure!(
        manifest.upload.server_id == server,
        "attachment server binding mismatch"
    );
    Ok(AttachmentBinding {
        server_id: decode(server)?
            .try_into()
            .ok()
            .context("invalid server ID")?,
        route_id: *manifest.upload.route_id.as_bytes(),
        object_id: *manifest.object_id.as_bytes(),
    })
}

impl PreparedAttachmentDownload {
    /// Declared size from the authenticated message, before any network I/O.
    #[must_use]
    pub fn plaintext_len(&self) -> u64 {
        self.descriptor.plaintext_len
    }

    /// Verify the complete attachment into an unpublished local stream.
    ///
    /// # Errors
    /// Fails if the session expires, access is lost, or the bytes cannot be verified.
    pub async fn verify(self, staging: impl Write, progress: impl FnMut(u64, u64)) -> Result<()> {
        self.transport
            .download(self.route, &self.descriptor, staging, progress)
            .await
    }
}

impl PreparedAttachmentUpload {
    /// Complete each upload and return the validated descriptors in draft order.
    ///
    /// # Errors
    /// Fails if authorization changes or the encrypted staging cannot be verified.
    pub async fn upload(
        self,
        mut progress: impl FnMut(usize, u64, u64),
    ) -> Result<Vec<AttachmentDescriptorV1>> {
        let mut attachments = Vec::with_capacity(self.stages.len());
        for (index, stage) in self.stages.into_iter().enumerate() {
            progress(index + 1, 0, 0);
            attachments.push(
                self.transport
                    .resume_stage(&self.store, stage, &mut |done, total| {
                        progress(index + 1, done, total);
                    })
                    .await?,
            );
        }
        Ok(attachments)
    }
}

impl AttachmentTransport {
    async fn resume_stage(
        &self,
        store: &SqliteStore,
        stage: StagedAttachment,
        progress: &mut impl FnMut(u64, u64),
    ) -> Result<AttachmentDescriptorV1> {
        let manifest: AttachmentManifestV1 = Client::response(
            self.request(reqwest::Method::POST, "")
                .json(&stage.manifest.upload)
                .send()
                .await?,
        )
        .await?;
        ensure!(manifest == stage.manifest, "attachment reservation changed");
        let layout = stage
            .descriptor
            .layout_for(manifest.upload.route_id, &manifest)
            .context("invalid attachment stage")?;
        let secrets = AttachmentSecrets {
            key: Zeroizing::new(stage.descriptor.attachment_key),
            stream_header: stage.descriptor.stream_header,
        };
        let mut verifier = AttachmentVerifier::new(
            self.binding(&manifest)?,
            layout,
            &secrets,
            stage.descriptor.ciphertext_hash,
        );
        let id = manifest.object_id.to_string();
        progress(0, layout.chunk_count());
        for index in 0..layout.chunk_count() {
            let ciphertext: Vec<u8> = sqlx::query_scalar("SELECT ciphertext FROM attachment_staged_chunks WHERE server_id=?1 AND object_id=?2 AND chunk_index=?3")
                .bind(&self.server).bind(&id).bind(i64::try_from(index)?).fetch_one(store.pool()).await?;
            verifier.open_next(&ciphertext)?;
            self.request(reqwest::Method::PUT, &format!("/{id}/{index}"))
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(ciphertext)
                .send()
                .await?
                .error_for_status()?;
            progress(index + 1, layout.chunk_count());
        }
        verifier.finish()?;
        self.request(reqwest::Method::POST, &format!("/{id}/finalize"))
            .send()
            .await?
            .error_for_status()?;
        Ok(stage.descriptor)
    }

    async fn download(
        &self,
        route: Uuid,
        descriptor: &AttachmentDescriptorV1,
        mut staging: impl Write,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        let manifest: AttachmentManifestV1 = Client::response(
            self.request(reqwest::Method::GET, &format!("/{}", descriptor.object_id))
                .send()
                .await?,
        )
        .await?;
        let layout = descriptor
            .layout_for(route, &manifest)
            .context("attachment association mismatch")?;
        let secrets = AttachmentSecrets {
            key: Zeroizing::new(descriptor.attachment_key),
            stream_header: descriptor.stream_header,
        };
        let mut verifier = AttachmentVerifier::new(
            self.binding(&manifest)?,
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
                .request(
                    reqwest::Method::GET,
                    &format!("/{}/{index}", manifest.object_id),
                )
                .send()
                .await?
                .error_for_status()?;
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
}
