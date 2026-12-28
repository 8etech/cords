//! Phase 0 `PostgreSQL` and `SQLite` lifecycle adapters.

use sqlx::{PgPool, SqlitePool, migrate::Migrator};
use std::path::Path;
use thiserror::Error;

#[derive(Clone, Debug)]
pub struct PostgresStore {
    pool: PgPool,
}

impl PostgresStore {
    /// Use an existing pool, including a separately scoped integration database.
    #[must_use]
    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }
    /// Database adapter access for transactional server repositories.
    #[must_use]
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
    /// Connect to `PostgreSQL`.
    ///
    /// # Errors
    /// Returns [`StorageError`] if the database cannot be reached.
    pub async fn connect(url: &str) -> Result<Self, StorageError> {
        Ok(Self {
            pool: PgPool::connect(url).await?,
        })
    }

    /// Apply all migrations in `path`.
    ///
    /// # Errors
    /// Returns [`StorageError`] if migrations cannot be loaded or applied.
    pub async fn migrate(&self, path: &Path) -> Result<(), StorageError> {
        let migrator = Migrator::new(path).await?;
        let mut connection = self.pool.acquire().await?;
        // SQLx 0.8 may return before releasing its session advisory lock on
        // migration failure. Never return that connection to the pool. Mark it
        // before awaiting so cancellation also closes the session and its locks.
        connection.close_on_drop();
        let result = migrator.run_direct(&mut *connection).await;
        let closed = connection.close().await;
        result?;
        closed?;
        Ok(())
    }

    /// Verify the current schema version rather than merely the table's existence.
    ///
    /// # Errors
    /// Returns [`StorageError`] if the schema is absent or inaccessible.
    pub async fn require_current(&self) -> Result<(), StorageError> {
        let version: Option<i64> =
            sqlx::query_scalar("SELECT version FROM cords_schema_metadata WHERE singleton = TRUE AND EXISTS (SELECT 1 FROM channel_layout WHERE singleton)")
                .fetch_optional(&self.pool)
                .await?;
        if !matches!(version, Some(22 | 23)) {
            return Err(StorageError::SchemaVersion);
        }
        Ok(())
    }

    /// Record a one-way upgrade before advertising new encrypted event kinds.
    /// A server that can only read schema 22 must not reopen activated history.
    ///
    /// # Errors
    /// Returns an error for missing migrations or inconsistent version state.
    pub async fn require_action_readers(&self, enable: bool) -> Result<bool, StorageError> {
        if enable {
            sqlx::query("UPDATE cords_schema_metadata SET action_readers_required=TRUE, version=23 WHERE singleton AND version=22 AND NOT action_readers_required")
                .execute(&self.pool).await?;
        }
        match sqlx::query_as::<_, (i64, bool)>(
            "SELECT version, action_readers_required FROM cords_schema_metadata WHERE singleton",
        )
        .fetch_one(&self.pool)
        .await?
        {
            (22, false) if !enable => Ok(false),
            (23, true) => Ok(true),
            _ => Err(StorageError::SchemaVersion),
        }
    }

    /// Read the identity already bound to this database.
    ///
    /// # Errors
    /// Returns an error when persistent state cannot be read.
    pub async fn server_identity(&self) -> Result<Option<String>, StorageError> {
        Ok(
            sqlx::query_scalar(
                "SELECT server_id FROM cords_server_identity WHERE singleton = TRUE",
            )
            .fetch_optional(&self.pool)
            .await?,
        )
    }

    /// Bind a database once, refusing replacement of an established identity.
    ///
    /// # Errors
    /// Returns an error on storage failure or identity mismatch.
    pub async fn bind_server_identity(&self, server_id: &str) -> Result<(), StorageError> {
        let mut transaction = self.pool.begin().await?;
        sqlx::query("INSERT INTO cords_server_identity(singleton, server_id) VALUES(TRUE, $1) ON CONFLICT(singleton) DO NOTHING")
            .bind(server_id).execute(&mut *transaction).await?;
        let existing: String = sqlx::query_scalar(
            "SELECT server_id FROM cords_server_identity WHERE singleton = TRUE FOR UPDATE",
        )
        .fetch_one(&mut *transaction)
        .await?;
        if existing != server_id {
            return Err(StorageError::ServerIdentityMismatch);
        }
        transaction.commit().await?;
        Ok(())
    }

    /// Check the database connection.
    ///
    /// # Errors
    /// Returns [`StorageError`] if the database is unavailable.
    pub async fn health(&self) -> Result<(), StorageError> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct SqliteStore {
    pool: SqlitePool,
}

impl SqliteStore {
    /// Access the `SQLite` transaction adapter for atomic client units of work.
    #[must_use]
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
    /// Open `SQLite`.
    ///
    /// # Errors
    /// Returns [`StorageError`] if the database cannot be opened.
    pub async fn connect(url: &str) -> Result<Self, StorageError> {
        Ok(Self {
            pool: sqlx::sqlite::SqlitePoolOptions::new()
                .max_connections(1)
                .connect_with(
                    url.parse::<sqlx::sqlite::SqliteConnectOptions>()?
                        .synchronous(sqlx::sqlite::SqliteSynchronous::Full)
                        .foreign_keys(true),
                )
                .await?,
        })
    }

    /// Apply all migrations in `path`.
    ///
    /// # Errors
    /// Returns [`StorageError`] if migrations cannot be loaded or applied.
    pub async fn migrate(&self, path: &Path) -> Result<(), StorageError> {
        use sqlx::migrate::{Migrate as _, Migration};

        let mut migrator = Migrator::new(path).await?;
        let mut connection = self.pool.acquire().await?;
        connection.ensure_migrations_table().await?;
        let applied: std::collections::BTreeMap<_, _> = connection
            .list_applied_migrations()
            .await?
            .into_iter()
            .map(|entry| (entry.version, entry.checksum))
            .collect();
        for migration in migrator.migrations.to_mut() {
            let lf = migration.sql.replace("\r\n", "\n");
            // Git on Windows historically checked migrations out using CRLF.
            // Keep the stored checksum and accept only the exact newline
            // variant. SQLx still rejects every other modification.
            let canonical = Migration::new(
                migration.version,
                migration.description.clone(),
                migration.migration_type,
                lf.into(),
                migration.no_tx,
            );
            *migration = canonical;
            if let Some(prior) = applied.get(&migration.version)
                && prior != &migration.checksum
                && !migration.sql.contains('\r')
            {
                let crlf = Migration::new(
                    migration.version,
                    migration.description.clone(),
                    migration.migration_type,
                    migration.sql.replace('\n', "\r\n").into(),
                    migration.no_tx,
                );
                if &crlf.checksum == prior {
                    migration.checksum = crlf.checksum;
                }
            }
        }
        migrator.run_direct(&mut *connection).await?;
        Ok(())
    }

    /// Check the database connection.
    ///
    /// # Errors
    /// Returns [`StorageError`] if the database is unavailable.
    pub async fn health(&self) -> Result<(), StorageError> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database schema is not supported; run the packaged migrations before serving")]
    SchemaVersion,
    #[error(
        "server signing identity does not match this database; restore the matching persistent key"
    )]
    ServerIdentityMismatch,
    #[error("database operation failed")]
    Database(#[from] sqlx::Error),
    #[error("database migration failed")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("migration directory could not be read")]
    MigrationSource(#[from] std::io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_packaged_migrations_accept_only_the_exact_windows_newline_variant()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let database = directory.path().join("cords.db");
        let store =
            SqliteStore::connect(&format!("sqlite://{}?mode=rwc", database.display())).await?;
        let migration = directory.path().join("1_fixture.sql");
        let sql =
            "CREATE TABLE fixture (id INTEGER PRIMARY KEY);\nINSERT INTO fixture VALUES (42);\n";
        std::fs::write(&migration, sql.replace('\n', "\r\n"))?;
        Migrator::new(directory.path())
            .await?
            .run(store.pool())
            .await?;
        let digest: Vec<u8> =
            sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version=1")
                .fetch_one(store.pool())
                .await?;
        std::fs::write(&migration, sql)?;
        store.migrate(directory.path()).await?;
        let current: Vec<u8> =
            sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version=1")
                .fetch_one(store.pool())
                .await?;
        assert_eq!(digest, current);
        let id: i64 = sqlx::query_scalar("SELECT id FROM fixture")
            .fetch_one(store.pool())
            .await?;
        assert_eq!(id, 42);
        std::fs::write(&migration, sql.replace("42", "43"))?;
        assert!(matches!(
            store.migrate(directory.path()).await,
            Err(StorageError::Migration(
                sqlx::migrate::MigrateError::VersionMismatch(1)
            ))
        ));
        Ok(())
    }

    #[tokio::test]
    async fn sqlite_migration_and_health_are_functional() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let database = directory.path().join("cords.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let store = SqliteStore::connect(&url).await?;
        let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
        store.migrate(&migrations).await?;
        store.health().await?;
        Ok(())
    }

    // Opaque bytes deliberately test database preservation only. Actual sealed
    // vault/MLS continuity is exercised separately by client-core regressions.
    #[tokio::test]
    async fn sqlite_legacy_fixture_survives_failed_migration_retry_and_repeated_startup()
    -> Result<(), Box<dyn std::error::Error>> {
        const MESSAGE: &[u8] = b"opaque sealed message fixture";
        const STATE: &[u8] = b"opaque sealed state fixture";
        const ENVELOPE: &[u8] = b"opaque relay envelope fixture";
        let directory = tempfile::tempdir()?;
        let staged = directory.path().join("migrations");
        std::fs::create_dir(&staged)?;
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
        for name in ["202609290001_phase_0.sql", "202609300001_client.sql"] {
            std::fs::copy(source.join(name), staged.join(name))?;
        }
        let database = directory.path().join("legacy.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let store = SqliteStore::connect(&url).await?;
        store.migrate(&staged).await?;
        sqlx::query("INSERT INTO client_state(singleton,sealed) VALUES(1,?1)")
            .bind(STATE)
            .execute(store.pool())
            .await?;
        sqlx::query("INSERT INTO message_cache(route_id,message_id,sequence,sealed) VALUES('route-original','message-original',17,?1)")
            .bind(MESSAGE).execute(store.pool()).await?;
        sqlx::query("INSERT INTO ciphertext_cache(route_id,sequence,envelope) VALUES('route-original',17,?1)")
            .bind(ENVELOPE).execute(store.pool()).await?;

        let next = "202610100001_multiserver.sql";
        let migration = std::fs::read_to_string(source.join(next))?;
        // Fail after the migration's destructive table replacement and version
        // update. SQLx must roll the whole transaction back, not lose old rows.
        std::fs::write(
            staged.join(next),
            format!("{migration}\nSELECT * FROM cords_c0_missing_table;\n"),
        )?;
        assert!(store.migrate(&staged).await.is_err());
        let version: i64 = sqlx::query_scalar("SELECT version FROM cords_schema_metadata")
            .fetch_one(store.pool())
            .await?;
        assert_eq!(version, 2);
        let legacy: (String, String, i64, Vec<u8>) =
            sqlx::query_as("SELECT route_id,message_id,sequence,sealed FROM message_cache")
                .fetch_one(store.pool())
                .await?;
        assert_eq!(
            legacy,
            (
                "route-original".into(),
                "message-original".into(),
                17,
                MESSAGE.to_vec()
            )
        );
        let applied: i64 =
            sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE version=202610100001")
                .fetch_one(store.pool())
                .await?;
        assert_eq!(applied, 0);
        store.pool().close().await;

        std::fs::write(staged.join(next), migration)?;
        for _ in 0..2 {
            let store = SqliteStore::connect(&url).await?;
            store.migrate(&staged).await?;
            store.migrate(&staged).await?;
            let version: i64 = sqlx::query_scalar("SELECT version FROM cords_schema_metadata")
                .fetch_one(store.pool())
                .await?;
            assert_eq!(version, 3);
            let message: (String, String, String, i64, Vec<u8>) = sqlx::query_as(
                "SELECT server_id,route_id,message_id,sequence,sealed FROM message_cache",
            )
            .fetch_one(store.pool())
            .await?;
            // Empty server namespace is the genuine schema migration result.
            // Client-core must rekey it under the original pin at vault unlock.
            assert_eq!(
                message,
                (
                    String::new(),
                    "route-original".into(),
                    "message-original".into(),
                    17,
                    MESSAGE.to_vec()
                )
            );
            let envelope: (String, String, i64, Vec<u8>) =
                sqlx::query_as("SELECT server_id,route_id,sequence,envelope FROM ciphertext_cache")
                    .fetch_one(store.pool())
                    .await?;
            assert_eq!(
                envelope,
                (
                    String::new(),
                    "route-original".into(),
                    17,
                    ENVELOPE.to_vec()
                )
            );
            let state: Vec<u8> = sqlx::query_scalar("SELECT sealed FROM client_state")
                .fetch_one(store.pool())
                .await?;
            assert_eq!(state, STATE);
            store.pool().close().await;
        }

        Ok(())
    }

    #[tokio::test]
    async fn sqlite_upgraded_fixture_rejects_older_migration_set()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let database = directory.path().join("upgraded.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
        let store = SqliteStore::connect(&url).await?;
        store.migrate(&source).await?;
        let upgraded_version: i64 = sqlx::query_scalar("SELECT version FROM cords_schema_metadata")
            .fetch_one(store.pool())
            .await?;
        assert!(upgraded_version >= 3);
        // An older migration set must reject this isolated upgraded fixture;
        // it cannot silently downgrade its schema.
        let older = directory.path().join("older-migrations");
        std::fs::create_dir(&older)?;
        for name in ["202609290001_phase_0.sql", "202609300001_client.sql"] {
            std::fs::copy(source.join(name), older.join(name))?;
        }
        assert!(matches!(
            store.migrate(&older).await,
            Err(StorageError::Migration(
                sqlx::migrate::MigrateError::VersionMissing(202_610_100_001)
            ))
        ));
        let version: i64 = sqlx::query_scalar("SELECT version FROM cords_schema_metadata")
            .fetch_one(store.pool())
            .await?;
        assert_eq!(version, upgraded_version);
        store.pool().close().await;
        Ok(())
    }
}
