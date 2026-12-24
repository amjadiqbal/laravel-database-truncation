#![allow(missing_docs)]
//! Integration tests. SQLite by default; set DATABASE_URL to a PostgreSQL or MySQL server (the
//! user must be allowed to create databases) to run the same tests there.

use laravel::Application;
use laravel::config::database::ConnectionConfig;
use laravel::db::{self, AssertSqlSafe};
use laravel_database_truncation::{TestDatabase, Truncation, exclusive, truncate};

laravel::db::migrations!(fn migrations = "tests/migrations");

/// An app whose default connection `app` is the test database, plus a second connection `other`
/// to the same database, standing in for a server or worker with pools of its own.
fn app(database: &mut TestDatabase) -> Application {
    let url = database.url().to_owned();
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_migrations(migrations())
        .with_config(database.configure("app"))
        .with_config(move |config, _| {
            config
                .database
                .add_connection("other", ConnectionConfig::new(url));
        })
        .create()
}

async fn count(connection: &str, table: &'static str) -> laravel::Result<i64> {
    let sql = format!("SELECT COUNT(*) AS n FROM {table}");
    let row = db::connection(connection)?
        .query(AssertSqlSafe(sql))
        .select_one()
        .await?
        .expect("a count row");
    row.try_get::<i64>("n")
}

async fn insert(sql: &'static str) -> laravel::Result<()> {
    db::default_connection()?.query(sql).statement().await?;
    Ok(())
}

#[tokio::test]
async fn writes_commit_and_another_connection_sees_them() -> laravel::Result<()> {
    let mut database = TestDatabase::from_env();
    let app = app(&mut database);
    app.scope(async || {
        database
            .run(async || {
                insert("INSERT INTO users (name) VALUES ('Ada')").await?;
                assert_eq!(
                    count("other", "users").await?,
                    1,
                    "committed, so visible elsewhere"
                );
                Ok(())
            })
            .await
    })
    .await
}

#[tokio::test]
async fn truncation_empties_tables_resets_ids_and_keeps_migrations() -> laravel::Result<()> {
    let mut database = TestDatabase::from_env();
    let app = app(&mut database);
    app.scope(async || {
        database
            .run(async || {
                insert("INSERT INTO users (name) VALUES ('Ada')").await?;
                insert("INSERT INTO posts (user_id, title) VALUES (1, 'Hello')").await?;
                insert("INSERT INTO countries (code) VALUES ('PK')").await?;

                let emptied = Truncation::new().except(["countries"]).run().await?;
                assert_eq!(emptied, 2, "users and posts, despite the foreign key");
                assert_eq!(count("other", "users").await?, 0);
                assert_eq!(count("other", "posts").await?, 0);
                assert_eq!(count("other", "countries").await?, 1, "kept by except()");
                assert_eq!(
                    count("other", "migrations").await?,
                    1,
                    "migrations always kept"
                );

                insert("INSERT INTO users (name) VALUES ('Grace')").await?;
                let row = db::default_connection()?
                    .query("SELECT id FROM users")
                    .select_one()
                    .await?
                    .expect("a row");
                assert_eq!(row.try_get::<i64>("id")?, 1, "auto-increment was reset");

                assert_eq!(Truncation::new().only(["countries"]).run().await?, 1);
                assert_eq!(count("other", "countries").await?, 0);
                assert_eq!(count("other", "users").await?, 1, "only() left users alone");

                assert_eq!(truncate().await?, 3);
                Ok(())
            })
            .await
    })
    .await
}

#[tokio::test]
async fn shared_database_migrates_once_then_truncates() -> laravel::Result<()> {
    // The Laravel DatabaseTruncation flow: one database for many tests, taking turns.
    let mut database = TestDatabase::from_env().without_migrations();
    let app = app(&mut database);
    app.scope(async || {
        database
            .run(async || {
                let _turn = exclusive(database.name())?;
                assert_eq!(
                    truncate().await?,
                    3,
                    "first run migrated the empty database"
                );
                insert("INSERT INTO users (name) VALUES ('Ada')").await?;
                assert_eq!(truncate().await?, 3, "second run only truncates");
                assert_eq!(
                    count("other", "migrations").await?,
                    1,
                    "migrated exactly once"
                );
                assert_eq!(count("other", "users").await?, 0);
                Ok(())
            })
            .await
    })
    .await
}

#[tokio::test]
async fn refuses_a_database_that_is_not_a_test_database() -> laravel::Result<()> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    std::fs::create_dir_all(&dir).map_err(laravel::Error::from)?;
    let file = dir.join("production.sqlite");
    let url = format!(
        "sqlite://{}?mode=rwc",
        file.to_string_lossy().replace('\\', "/")
    );
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_config(move |config, _| {
            config.database.default = "live".into();
            config
                .database
                .add_connection("live", ConnectionConfig::new(url));
        })
        .create();
    let result = app
        .scope(async || Truncation::new().without_migrations().run().await)
        .await;
    let error = result.expect_err("must refuse");
    assert!(error.to_string().contains("refuses to truncate"), "{error}");
    let _ = std::fs::remove_file(file);
    Ok(())
}

#[tokio::test]
async fn the_database_is_dropped_even_when_the_test_fails() -> laravel::Result<()> {
    let mut database = TestDatabase::from_env();
    let app = app(&mut database);
    let name = database.name().to_owned();
    app.scope(async || {
        let failed = database
            .run(async || -> laravel::Result<()> { Err(laravel::Error::msg("boom")) })
            .await;
        assert!(failed.is_err());
        Ok::<_, laravel::Error>(())
    })
    .await?;

    let url = std::env::var("DATABASE_URL").unwrap_or_default();
    if url.starts_with("postgres") || url.starts_with("mysql") || url.starts_with("mariadb") {
        let sql = if url.starts_with("postgres") {
            format!("SELECT COUNT(*) AS n FROM pg_database WHERE datname = '{name}'")
        } else {
            format!(
                "SELECT COUNT(*) AS n FROM information_schema.schemata WHERE schema_name = '{name}'"
            )
        };
        // The admin pools were closed; a fresh app reaches the server again.
        let mut probe = TestDatabase::new(url.clone());
        let probe_admin = format!("{}__truncation_admin", "probe");
        let app = Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_config(probe.configure("probe"))
            .create();
        app.scope(async || {
            let row = db::connection(&probe_admin)?
                .query(AssertSqlSafe(sql))
                .select_one()
                .await?
                .expect("a row");
            assert_eq!(row.try_get::<i64>("n")?, 0, "database `{name}` was dropped");
            Ok::<_, laravel::Error>(())
        })
        .await?;
    } else {
        let file = std::env::temp_dir()
            .join("laravel-database-truncation")
            .join(format!("{name}.sqlite"));
        if !cfg!(windows) {
            assert!(!file.exists(), "{} was deleted", file.display());
        }
    }
    Ok(())
}

#[test]
fn names_are_unique_and_marked_as_tests() {
    let a = TestDatabase::new("postgres://u:p@localhost/shop");
    let b = TestDatabase::new("postgres://u:p@localhost/shop");
    assert_ne!(a.name(), b.name());
    assert!(a.name().starts_with("shop_test_"));
    assert!(a.url().starts_with("postgres://u:p@localhost/shop_test_"));
    let s = TestDatabase::new("sqlite::memory:");
    assert!(s.url().starts_with("sqlite://") && s.url().ends_with("?mode=rwc"));
}
