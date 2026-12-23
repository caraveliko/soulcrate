use soulcrate_core::{CoreError, CoreResult};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

/// SQLite database handle backed by a `sqlx::SqlitePool` configured for WAL + FTS5.
#[derive(Debug, Clone)]
pub struct SqliteDb {
    pool: SqlitePool,
}

impl SqliteDb {
    /// Connects to a file-backed SQLite database in WAL mode and runs pending migrations.
    pub async fn connect(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent).await?;
        }

        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_millis(5000));

        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(options)
            .await
            .map_err(|e| CoreError::Database(e.to_string()))?;

        Self::apply_session_pragmas(&pool).await?;
        MIGRATOR
            .run(&pool)
            .await
            .map_err(|e| CoreError::Database(format!("migration failed: {e}")))?;

        Ok(Self { pool })
    }

    /// Connects to an isolated in-memory SQLite database (for unit/integration tests).
    pub async fn connect_in_memory() -> CoreResult<Self> {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")
            .map_err(|e| CoreError::Database(e.to_string()))?
            .foreign_keys(true)
            .busy_timeout(Duration::from_millis(5000));

        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .map_err(|e| CoreError::Database(e.to_string()))?;

        Self::apply_session_pragmas(&pool).await?;
        MIGRATOR
            .run(&pool)
            .await
            .map_err(|e| CoreError::Database(format!("migration failed: {e}")))?;

        Ok(Self { pool })
    }

    async fn apply_session_pragmas(pool: &SqlitePool) -> CoreResult<()> {
        for pragma in [
            "PRAGMA foreign_keys = ON;",
            "PRAGMA temp_store = MEMORY;",
            "PRAGMA cache_size = -64000;",
        ] {
            sqlx::query(pragma)
                .execute(pool)
                .await
                .map_err(|e| CoreError::Database(e.to_string()))?;
        }
        Ok(())
    }

    #[must_use]
    pub const fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}
