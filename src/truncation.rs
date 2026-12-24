//! Laravel's `DatabaseTruncation`: migrate once, then empty every table before each test.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use laravel::db::{self, AssertSqlSafe, Connection, Driver};
use laravel::{Error, Result};

use crate::sql;

/// Which (connection, database) pairs this process has already migrated.
fn migrated() -> &'static Mutex<HashSet<String>> {
    static MIGRATED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    MIGRATED.get_or_init(Mutex::default)
}

/// Empties the tables of a database between tests, as Laravel PHP's `DatabaseTruncation` does.
///
/// The first run in a process migrates the database (pending migrations only), then every run
/// truncates every base table except `migrations`, with foreign key checks off, and resets
/// auto-increment counters. Unlike `refresh_database()`, nothing runs in a transaction, so every
/// connection, server and worker sees the test's rows.
///
/// ```no_run
/// # async fn demo() -> laravel::Result<()> {
/// use laravel_database_truncation::Truncation;
///
/// let _turn = laravel_database_truncation::exclusive("app")?; // tests sharing one database take turns
/// Truncation::new().except(["countries"]).run().await?;
/// # Ok(()) }
/// ```
///
/// As a safety net, it refuses to touch a database whose name doesn't contain `test` (an SQLite
/// in-memory or temporary database is fine), unless you call [`allow_any_database`].
///
/// [`allow_any_database`]: Truncation::allow_any_database
#[derive(Clone, Debug, Default)]
#[must_use]
pub struct Truncation {
    connection: Option<String>,
    except: Vec<String>,
    only: Option<Vec<String>>,
    skip_migrations: bool,
    allow_any: bool,
}

impl Truncation {
    /// Truncate the default connection's tables, after migrating it once.
    pub fn new() -> Self {
        Self::default()
    }

    /// Use this named connection instead of the default one (Laravel's `$connectionsToTruncate`).
    pub fn connection(mut self, name: impl Into<String>) -> Self {
        self.connection = Some(name.into());
        self
    }

    /// Keep these tables' rows (Laravel's `$exceptTables`). `migrations` is always kept.
    pub fn except<S: Into<String>>(mut self, tables: impl IntoIterator<Item = S>) -> Self {
        self.except.extend(tables.into_iter().map(Into::into));
        self
    }

    /// Truncate only these tables (Laravel's `$tablesToTruncate`).
    pub fn only<S: Into<String>>(mut self, tables: impl IntoIterator<Item = S>) -> Self {
        self.only
            .get_or_insert_with(Vec::new)
            .extend(tables.into_iter().map(Into::into));
        self
    }

    /// Don't run migrations first; the schema is already there.
    pub fn without_migrations(mut self) -> Self {
        self.skip_migrations = true;
        self
    }

    /// Turn off the check that the database name contains `test`.
    pub fn allow_any_database(mut self) -> Self {
        self.allow_any = true;
        self
    }

    /// Migrate (the first time in this process) and truncate. Returns how many tables were
    /// emptied.
    ///
    /// # Errors
    ///
    /// Fails if the connection can't be resolved, the safety check refuses the database, or a
    /// migration or statement fails.
    pub async fn run(&self) -> Result<usize> {
        let connection = match &self.connection {
            Some(name) => db::connection(name)?,
            None => db::default_connection()?,
        };
        let driver = connection.driver();
        let database = current_database(&connection).await?;
        if !self.allow_any && !looks_like_a_test_database(driver, &database) {
            return Err(Error::msg(format!(
                "laravel-database-truncation refuses to truncate `{database}`: its name doesn't contain \
                 `test`. Point the test at a test database, or call `allow_any_database()`."
            )));
        }

        if !self.skip_migrations {
            let key = format!("{}\u{0}{database}", connection.name());
            let first = migrated()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key.clone());
            if first {
                let result = match &self.connection {
                    Some(name) => db::using_connection(name.clone(), db::migrate()).await,
                    None => db::migrate().await,
                };
                if let Err(error) = result {
                    migrated()
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&key);
                    return Err(error);
                }
            }
        }

        let tables = tables(&connection).await?;
        let sqlite_sequence = driver == Driver::Sqlite && has_sqlite_sequence(&connection).await?;
        let chosen: Vec<String> = tables
            .iter()
            .filter(|(_, name)| name != "migrations")
            .filter(|(_, name)| !self.except.iter().any(|kept| kept == name))
            .filter(|(_, name)| {
                self.only
                    .as_ref()
                    .is_none_or(|only| only.iter().any(|t| t == name))
            })
            .map(|(schema, name)| {
                if schema.is_empty() {
                    sql::quote(driver, name)
                } else {
                    format!(
                        "{}.{}",
                        sql::quote(driver, schema),
                        sql::quote(driver, name)
                    )
                }
            })
            .collect();
        if chosen.is_empty() {
            return Ok(0);
        }
        let batch = sql::truncate_batch(driver, &chosen, sqlite_sequence);
        connection.query(AssertSqlSafe(batch)).unprepared().await?;
        Ok(chosen.len())
    }
}

/// Truncate the default connection's tables with the defaults of [`Truncation`].
///
/// # Errors
///
/// See [`Truncation::run`].
pub async fn truncate() -> Result<usize> {
    Truncation::new().run().await
}

async fn current_database(connection: &Connection) -> Result<String> {
    let row = connection
        .query(sql::current_database(connection.driver()))
        .use_write_connection()
        .select_one()
        .await?;
    Ok(row
        .map(|row| row.try_get::<Option<String>>("name"))
        .transpose()?
        .flatten()
        .unwrap_or_default())
}

fn looks_like_a_test_database(driver: Driver, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.contains("test") {
        return true;
    }
    // SQLite in memory reports an empty file name; a file in the temp directory is disposable.
    driver == Driver::Sqlite
        && (lower.is_empty()
            || PathBuf::from(name).starts_with(std::env::temp_dir())
            || fs::canonicalize(std::env::temp_dir())
                .is_ok_and(|tmp| PathBuf::from(name).starts_with(tmp)))
}

async fn tables(connection: &Connection) -> Result<Vec<(String, String)>> {
    let rows = connection
        .query(sql::list_tables(connection.driver()))
        .use_write_connection()
        .select()
        .await?;
    rows.iter()
        .map(|row| {
            Ok((
                row.try_get::<String>("schema")?,
                row.try_get::<String>("name")?,
            ))
        })
        .collect()
}

async fn has_sqlite_sequence(connection: &Connection) -> Result<bool> {
    let row = connection
        .query("SELECT COUNT(*) AS n FROM sqlite_master WHERE name = 'sqlite_sequence'")
        .use_write_connection()
        .select_one()
        .await?;
    Ok(row
        .map(|row| row.try_get::<i64>("n"))
        .transpose()?
        .unwrap_or(0)
        > 0)
}

/// A turn on a shared test database. Tests holding the same key, in this process or another,
/// run one at a time; dropping it ends the turn.
#[derive(Debug)]
pub struct Exclusive {
    _file: File,
}

/// Wait for a turn on the shared database named `key` (any string; use the connection or database
/// name). Cargo runs tests in parallel, and truncating a database another test is using breaks
/// that test, so take a turn before calling [`Truncation::run`].
///
/// This blocks the thread while it waits, which is fine in `#[tokio::test]` and `#[laravel::test]`.
///
/// # Errors
///
/// Fails if the lock file in the temp directory can't be created or locked.
pub fn exclusive(key: &str) -> Result<Exclusive> {
    let dir = std::env::temp_dir().join("laravel-database-truncation");
    fs::create_dir_all(&dir).map_err(Error::from)?;
    let path = dir.join(format!("{}.lock", crate::url::sanitize(key)));
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(Error::from)?;
    file.lock().map_err(Error::from)?;
    Ok(Exclusive { _file: file })
}
