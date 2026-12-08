use std::{
    error::Error,
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use sqlx::{
    migrate::Migrator,
    sqlite::{
        SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous,
    },
    Row, SqlitePool,
};
use tokio::sync::OnceCell;

use super::{storage, valid_release, valid_site};

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

type CatalogError = Box<dyn Error + Send + Sync>;

#[derive(Clone, Debug)]
pub(super) struct ProjectRecord {
    pub(super) slug: String,
    pub(super) display_name: Option<String>,
    pub(super) description: Option<String>,
    pub(super) created_at_unix_ms: i64,
    pub(super) updated_at_unix_ms: i64,
}

#[derive(Clone)]
pub(super) struct Catalog {
    pool: SqlitePool,
    migrated: Arc<OnceCell<()>>,
}

impl Catalog {
    pub(super) fn new(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        prepare_database_file(&path)?;

        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));

        Ok(Self {
            pool: SqlitePoolOptions::new()
                .max_connections(4)
                .connect_lazy_with(options),
            migrated: Arc::new(OnceCell::new()),
        })
    }

    pub(super) async fn open(path: impl Into<PathBuf>) -> Result<Self, CatalogError> {
        let catalog = Self::new(path)?;
        catalog.ensure_ready().await?;
        Ok(catalog)
    }

    async fn ensure_ready(&self) -> Result<(), CatalogError> {
        self.migrated
            .get_or_try_init(|| async { MIGRATOR.run(&self.pool).await })
            .await?;
        Ok(())
    }

    pub(super) async fn close(&self) {
        self.pool.close().await;
    }

    /// Imports valid on-disk sites without moving or rewriting any release.
    /// Existing metadata is preserved; newly discovered legacy sites receive
    /// their catalog creation timestamp at first reconciliation.
    pub(super) async fn reconcile_filesystem(
        &self,
        root: &Path,
    ) -> Result<usize, CatalogError> {
        self.ensure_ready().await?;

        let mut discovered = Vec::new();
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }

            let Some(slug) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !valid_site(&slug) {
                continue;
            }

            let site_path = entry.path();
            let releases_path = site_path.join("releases");
            let releases_metadata = match fs::symlink_metadata(&releases_path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            if !releases_metadata.file_type().is_dir() {
                continue;
            }

            let mut has_complete_release = false;
            for release_entry in fs::read_dir(&releases_path)? {
                let release_entry = release_entry?;
                if !release_entry.file_type()?.is_dir() {
                    continue;
                }
                let Some(id) = release_entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if valid_release(&id) && storage::release_is_complete(&site_path, &id) {
                    has_complete_release = true;
                    break;
                }
            }

            if has_complete_release {
                discovered.push(slug);
            }
        }

        if discovered.is_empty() {
            return Ok(0);
        }

        let now = unix_time_ms();
        let mut transaction = self.pool.begin().await?;
        let mut inserted = 0usize;
        for slug in discovered {
            let result = sqlx::query(
                "INSERT INTO projects (slug, created_at_unix_ms, updated_at_unix_ms) \
                 VALUES (?1, ?2, ?2) ON CONFLICT(slug) DO NOTHING",
            )
            .bind(slug)
            .bind(now)
            .execute(&mut *transaction)
            .await?;
            inserted += result.rows_affected() as usize;
        }
        transaction.commit().await?;
        Ok(inserted)
    }

    pub(super) async fn touch_site(&self, slug: &str) -> Result<(), CatalogError> {
        self.ensure_ready().await?;
        let now = unix_time_ms();
        sqlx::query(
            "INSERT INTO projects (slug, created_at_unix_ms, updated_at_unix_ms) \
             VALUES (?1, ?2, ?2) \
             ON CONFLICT(slug) DO UPDATE SET \
             updated_at_unix_ms = MAX(projects.updated_at_unix_ms, excluded.updated_at_unix_ms)",
        )
        .bind(slug)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(super) async fn list_projects(
        &self,
        cursor: Option<&str>,
        limit: i64,
    ) -> Result<Vec<ProjectRecord>, CatalogError> {
        self.ensure_ready().await?;
        let rows = sqlx::query(
            "SELECT slug, display_name, description, created_at_unix_ms, updated_at_unix_ms \
             FROM projects \
             WHERE (?1 IS NULL OR slug > ?1) \
             ORDER BY slug ASC LIMIT ?2",
        )
        .bind(cursor)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(project_from_row).collect()
    }

    pub(super) async fn get_project(
        &self,
        slug: &str,
    ) -> Result<Option<ProjectRecord>, CatalogError> {
        self.ensure_ready().await?;
        let row = sqlx::query(
            "SELECT slug, display_name, description, created_at_unix_ms, updated_at_unix_ms \
             FROM projects WHERE slug = ?1",
        )
        .bind(slug)
        .fetch_optional(&self.pool)
        .await?;

        row.map(project_from_row).transpose()
    }

    pub(super) async fn update_project(
        &self,
        slug: &str,
        display_name: Option<Option<String>>,
        description: Option<Option<String>>,
    ) -> Result<Option<ProjectRecord>, CatalogError> {
        self.ensure_ready().await?;
        let Some(current) = self.get_project(slug).await? else {
            return Ok(None);
        };

        let display_name = display_name.unwrap_or(current.display_name);
        let description = description.unwrap_or(current.description);
        let updated_at = unix_time_ms().max(current.updated_at_unix_ms);

        sqlx::query(
            "UPDATE projects SET display_name = ?1, description = ?2, updated_at_unix_ms = ?3 \
             WHERE slug = ?4",
        )
        .bind(display_name)
        .bind(description)
        .bind(updated_at)
        .bind(slug)
        .execute(&self.pool)
        .await?;

        self.get_project(slug).await
    }
}

fn project_from_row(row: sqlx::sqlite::SqliteRow) -> Result<ProjectRecord, sqlx::Error> {
    Ok(ProjectRecord {
        slug: row.try_get("slug")?,
        display_name: row.try_get("display_name")?,
        description: row.try_get("description")?,
        created_at_unix_ms: row.try_get("created_at_unix_ms")?,
        updated_at_unix_ms: row.try_get("updated_at_unix_ms")?,
    })
}

fn unix_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

fn prepare_database_file(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => set_private_permissions(path),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "catalog database path must be a regular file, not a symlink or special file",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }

            match options.open(path) {
                Ok(file) => {
                    drop(file);
                    Ok(())
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    prepare_database_file(path)
                }
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn set_private_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn set_private_permissions(_path: &Path) -> io::Result<()> {
    Ok(())
}
