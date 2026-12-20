use super::{Client, MAX_TEXT, protection};
use anyhow::{Result, ensure};
use zeroize::Zeroizing;

impl Client {
    fn composer_context(&self, server: &str, route: &str, revision: &str) -> String {
        format!(
            "{}/composer-draft/{server}/{route}/{revision}/v1",
            self.installation
        )
    }

    /// Read the editor state for the selected conversation from the unlocked vault.
    /// # Errors
    /// Returns an error if the stored draft cannot be read or authenticated.
    pub async fn composer_draft(&self, route: &str) -> Result<Option<(String, Zeroizing<String>)>> {
        let server = &self.durable.server_id;
        let row: Option<(String, Vec<u8>)> = sqlx::query_as(
            "SELECT revision,sealed FROM composer_drafts WHERE server_id=?1 AND route_id=?2",
        )
        .bind(server)
        .bind(route)
        .fetch_optional(self.store.pool())
        .await?;
        row.map(|(revision, sealed)| {
            let plaintext = protection::open(
                &self.key,
                self.composer_context(server, route, &revision).as_bytes(),
                &sealed,
            )?;
            Ok((
                revision,
                Zeroizing::new(std::str::from_utf8(&plaintext)?.into()),
            ))
        })
        .transpose()
    }

    /// Save an editor revision to its pinned server and route. Empty text removes the draft.
    /// # Errors
    /// Rejects untracked server scopes, invalid identifiers and oversized text.
    pub async fn save_composer_draft(
        &self,
        server: &str,
        route: &str,
        revision: &str,
        text: &str,
    ) -> Result<()> {
        ensure!(
            !server.is_empty()
                && (server == self.durable.server_id || self.durable.servers.contains_key(server)),
            "Composer draft server is no longer tracked"
        );
        ensure!(
            text.len() <= MAX_TEXT,
            "Draft exceeds the message text limit"
        );
        let _: uuid::Uuid = route.parse()?;
        let _: uuid::Uuid = revision.parse()?;
        if text.is_empty() {
            sqlx::query("DELETE FROM composer_drafts WHERE server_id=?1 AND route_id=?2")
                .bind(server)
                .bind(route)
                .execute(self.store.pool())
                .await?;
        } else {
            let sealed = protection::seal(
                &self.key,
                self.composer_context(server, route, revision).as_bytes(),
                text.as_bytes(),
            )?;
            sqlx::query(
                "INSERT INTO composer_drafts(server_id,route_id,revision,sealed) VALUES (?1,?2,?3,?4)
                 ON CONFLICT(server_id,route_id) DO UPDATE SET revision=excluded.revision,sealed=excluded.sealed",
            )
            .bind(server)
            .bind(route)
            .bind(revision)
            .bind(sealed)
            .execute(self.store.pool())
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context as _;
    use cords_protocol::messaging::Message;
    use std::path::Path;
    use uuid::Uuid;

    #[tokio::test]
    async fn composer_draft_reopens_and_handoff_consumes_only_its_revision() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let second_vault = tempfile::tempdir()?;
        let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
        let passphrase = b"synthetic composer draft persistence test";
        let route = Uuid::now_v7().to_string();
        let first = Uuid::now_v7().to_string();
        let second = Uuid::now_v7().to_string();
        let caption = "Private attachment caption";
        let mut client =
            Client::open(directory.path(), &migrations, Some(passphrase), None).await?;
        client.durable.server_id = "first-server".into();
        client
            .save_composer_draft("first-server", &route, &first, caption)
            .await?;
        client.durable.server_id = "second-server".into();
        client
            .save_composer_draft("second-server", &route, &first, "Other server")
            .await?;
        client.durable.server_id = "first-server".into();
        client.persist(&[], &[]).await?;
        client.shutdown().await;

        let mut client =
            Client::open(directory.path(), &migrations, Some(passphrase), None).await?;
        let (revision, text) = client
            .composer_draft(&route)
            .await?
            .context("missing draft")?;
        assert_eq!(revision, first);
        assert_eq!(text.as_str(), caption);
        let sealed: Vec<u8> =
            sqlx::query_scalar("SELECT sealed FROM composer_drafts WHERE server_id='first-server'")
                .fetch_one(client.store.pool())
                .await?;
        assert!(
            !sealed
                .windows(caption.len())
                .any(|bytes| bytes == caption.as_bytes())
        );
        let mut isolated =
            Client::open(second_vault.path(), &migrations, Some(passphrase), None).await?;
        isolated.durable.server_id = "first-server".into();
        assert!(isolated.composer_draft(&route).await?.is_none());

        client
            .save_composer_draft("first-server", &route, &second, caption)
            .await?;
        client
            .persist_with_composer_handoff(&[], &[], Some((&route, &first)))
            .await?;
        assert_eq!(
            client
                .composer_draft(&route)
                .await?
                .context("new edit lost")?
                .0,
            second
        );
        let status = client.status();
        let staged = [(
            route.clone(),
            0,
            Message {
                schema_version: 1,
                message_id: Uuid::now_v7().to_string(),
                sender_account_id: status.account_id,
                sender_device_id: status.device_id,
                client_timestamp: 1,
                event_kind: "message.create".into(),
                attachments: Vec::new(),
                body: caption.into(),
            },
        )];
        sqlx::query("CREATE TRIGGER fail_draft_handoff BEFORE DELETE ON composer_drafts BEGIN SELECT RAISE(ABORT,'fixture rollback'); END")
            .execute(client.store.pool()).await?;
        assert!(
            client
                .persist_with_composer_handoff(&staged, &[], Some((&route, &second)))
                .await
                .is_err()
        );
        assert!(client.history(&route).await?.is_empty());
        assert!(client.composer_draft(&route).await?.is_some());
        sqlx::query("DROP TRIGGER fail_draft_handoff")
            .execute(client.store.pool())
            .await?;
        client
            .persist_with_composer_handoff(&staged, &[], Some((&route, &second)))
            .await?;
        assert_eq!(client.history(&route).await?.len(), 1);
        assert!(client.composer_draft(&route).await?.is_none());
        client.durable.server_id = "second-server".into();
        assert_eq!(
            client
                .composer_draft(&route)
                .await?
                .context("other scope lost")?
                .1
                .as_str(),
            "Other server"
        );
        Ok(())
    }
}
