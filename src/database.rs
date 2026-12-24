//! A brand-new database for one test.

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::FutureExt as _;
use laravel::config::database::ConnectionConfig;
use laravel::config::{Config, Env};
use laravel::db::{self, AssertSqlSafe};
use laravel::{Error, Result};

use crate::url::{self, Kind};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A database of its own for one test, whose writes commit and are visible to every connection.
///
/// On PostgreSQL and MySQL/MariaDB it runs `CREATE DATABASE` through a second, "admin" connection
/// to the base URL (so the user needs that privilege, as for `refresh_database()`), and drops the
/// database afterwards (`WITH (FORCE)` on PostgreSQL). On SQLite it uses a file in the temp
/// directory and deletes it. Each test gets a unique name, so tests still run in parallel.
///
/// 1. [`TestDatabase::from_env`] (or [`new`](Self::new)) picks the name. No I/O yet.
/// 2. [`configure`](Self::configure) goes into `with_config`: it points a connection at the new
///    database and makes it the default.
/// 3. Inside `app.scope`, [`run`](Self::run) creates and migrates the database, runs the test, and
///    drops the database, also when the test fails or panics.
#[derive(Debug)]
pub struct TestDatabase {
    kind: Kind,
    name: String,
    url: String,
    admin_url: String,
    connection: String,
    sqlite_path: Option<PathBuf>,
    migrate: bool,
    keep: bool,
}

impl TestDatabase {
    /// Base the test database on `DATABASE_URL`, or on SQLite when it isn't set.
    #[must_use]
    pub fn from_env() -> Self {
        Self::new(std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".into()))
    }

    /// Base the test database on this URL. Its database name becomes the prefix of the new one.
    ///
    /// # Panics
    ///
    /// Panics if the URL isn't a `postgres://`, `mysql://`, `mariadb://` or `sqlite:` URL.
    #[must_use]
    pub fn new(base_url: impl Into<String>) -> Self {
        let base_url = base_url.into();
        let kind = Kind::of(&base_url).unwrap_or_else(|| {
            panic!("laravel-database-truncation: unsupported database URL scheme")
        });
        let prefix = match kind {
            Kind::Sqlite => "laravel".to_owned(),
            Kind::Postgres | Kind::MySql => {
                url::sanitize(url::database_name(&base_url).unwrap_or("laravel"))
            }
        };
        let prefix: String = prefix.chars().take(30).collect();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = url::sanitize(&format!(
            "{prefix}_test_{}_{}_{nanos:x}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed),
        ));
        let (url, sqlite_path) = match kind {
            Kind::Sqlite => {
                let path = std::env::temp_dir()
                    .join("laravel-database-truncation")
                    .join(format!("{name}.sqlite"));
                let shown = path.to_string_lossy().replace('\\', "/");
                (format!("sqlite://{shown}?mode=rwc"), Some(path))
            }
            Kind::Postgres | Kind::MySql => (url::with_database(&base_url, &name), None),
        };
        Self {
            kind,
            name,
            url,
            admin_url: base_url,
            connection: "app".into(),
            sqlite_path,
            migrate: true,
            keep: false,
        }
    }

    /// Don't run the application's migrations after creating the database.
    #[must_use]
    pub fn without_migrations(mut self) -> Self {
        self.migrate = false;
        self
    }

    /// Leave the database in place after the test, to inspect it. Its name is printed.
    #[must_use]
    pub fn keep(mut self) -> Self {
        self.keep = true;
        self
    }

    /// The new database's name, such as `shop_test_4182_0_1a2b3c`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The URL of the new database.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The name of the connection that points at the new database (set by
    /// [`configure`](Self::configure)).
    #[must_use]
    pub fn connection(&self) -> &str {
        &self.connection
    }

    fn admin(&self) -> String {
        format!("{}__truncation_admin", self.connection)
    }

    /// A `with_config` callback that adds the connection `connection` for the new database and
    /// makes it the default. For PostgreSQL and MySQL it also adds `<connection>__truncation_admin`
    /// on the base URL, which creates and drops the database.
    ///
    /// Call this before [`run`](Self::run): `run` uses the connection name given here.
    pub fn configure(&mut self, connection: &str) -> impl FnOnce(&mut Config, &Env) + 'static {
        self.connection = connection.to_owned();
        let connection = self.connection.clone();
        let url = self.url.clone();
        let admin = (self.kind != Kind::Sqlite).then(|| (self.admin(), self.admin_url.clone()));
        move |config, _| {
            config.database.default.clone_from(&connection);
            config
                .database
                .add_connection(connection, ConnectionConfig::new(url));
            if let Some((name, url)) = admin {
                config
                    .database
                    .add_connection(name, ConnectionConfig::new(url));
            }
        }
    }

    /// Create the database and, unless [`without_migrations`](Self::without_migrations), run the
    /// application's migrations on it. Call inside `app.scope`.
    ///
    /// # Errors
    ///
    /// Fails if the database can't be created or a migration fails.
    pub async fn create(&self) -> Result<()> {
        match self.kind {
            Kind::Postgres => {
                let sql = format!("CREATE DATABASE \"{}\"", self.name);
                db::connection(&self.admin())?
                    .query(AssertSqlSafe(sql))
                    .unprepared()
                    .await?;
            }
            Kind::MySql => {
                let sql = format!("CREATE DATABASE `{}`", self.name);
                db::connection(&self.admin())?
                    .query(AssertSqlSafe(sql))
                    .unprepared()
                    .await?;
            }
            Kind::Sqlite => {
                if let Some(dir) = self.sqlite_path.as_ref().and_then(|p| p.parent()) {
                    std::fs::create_dir_all(dir).map_err(Error::from)?;
                }
            }
        }
        if self.migrate {
            db::using_connection(self.connection.clone(), db::migrate()).await?;
        }
        Ok(())
    }

    /// Close the connection's pools and drop the database (delete the file on SQLite).
    ///
    /// # Errors
    ///
    /// Fails if the drop statement fails or the file can't be removed.
    pub async fn drop_database(&self) -> Result<()> {
        if self.keep {
            eprintln!(
                "laravel-database-truncation: kept test database `{}`",
                self.name
            );
            return Ok(());
        }
        db::connection(&self.connection)?.close().await;
        match self.kind {
            Kind::Postgres => {
                let admin = db::connection(&self.admin())?;
                let sql = format!("DROP DATABASE IF EXISTS \"{}\" WITH (FORCE)", self.name);
                admin.query(AssertSqlSafe(sql)).unprepared().await?;
                admin.close().await;
            }
            Kind::MySql => {
                let admin = db::connection(&self.admin())?;
                let sql = format!("DROP DATABASE IF EXISTS `{}`", self.name);
                admin.query(AssertSqlSafe(sql)).unprepared().await?;
                admin.close().await;
            }
            Kind::Sqlite => {
                if let Some(path) = &self.sqlite_path {
                    for suffix in ["", "-wal", "-shm", "-journal"] {
                        let mut file = path.clone().into_os_string();
                        file.push(suffix);
                        remove_temp_file(&file).await;
                    }
                }
            }
        }
        Ok(())
    }

    /// Create (and migrate) the database, run `test`, then drop the database, even when `test`
    /// returns an error or panics. Call inside `app.scope`.
    ///
    /// # Errors
    ///
    /// Returns the test's error, or else an error from creating or dropping the database.
    ///
    /// # Panics
    ///
    /// Re-raises a panic from `test` after dropping the database.
    pub async fn run<T>(&self, test: impl AsyncFnOnce() -> Result<T>) -> Result<T> {
        if let Err(error) = self.create().await {
            let _ = self.drop_database().await;
            return Err(error);
        }
        let outcome = AssertUnwindSafe(test()).catch_unwind().await;
        let dropped = self.drop_database().await;
        match outcome {
            Ok(Ok(value)) => dropped.map(|()| value),
            Ok(Err(error)) => Err(error),
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }
}

/// Delete a temporary SQLite file. On Windows another open connection (one this crate didn't make)
/// can hold the file for a moment, so retry briefly, then leave it: it is in the temp directory.
async fn remove_temp_file(file: &std::ffi::OsStr) {
    for _ in 0..20 {
        match std::fs::remove_file(file) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => tokio_sleep(50).await,
        }
    }
}

async fn tokio_sleep(millis: u64) {
    // No runtime dependency of our own: a blocking sleep off the async thread is enough here.
    let _ = futures_util::future::ready(()).await;
    std::thread::sleep(std::time::Duration::from_millis(millis));
}
