// A fresh laravel/rust app's test of the packaged crate: its own migrations, a second connection.
use laravel::config::database::ConnectionConfig;
use laravel::db;
use laravel_database_truncation::{TestDatabase, truncate};

#[tokio::test]
async fn a_fresh_app_gets_a_committed_database_of_its_own() -> laravel::Result<()> {
    let mut database = TestDatabase::from_env();
    let url = database.url().to_owned();
    let app = app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_config(database.configure("app"))
        .with_config(move |config, _| {
            config.database.add_connection("other", ConnectionConfig::new(url));
        })
        .create();
    app.scope(async || {
        database
            .run(async || {
                db::default_connection()?
                    .query("INSERT INTO users (name, email, password) VALUES ('Ada', 'ada@example.com', 'x')")
                    .statement()
                    .await?;
                let seen = users_seen_by_other().await?;
                assert_eq!(seen, 1, "the skeleton's users table, committed and visible elsewhere");
                let emptied = truncate().await?;
                assert!(emptied >= 3, "users, sessions, cache, jobs... ({emptied})");
                let seen = users_seen_by_other().await?;
                assert_eq!(seen, 0);
                Ok(())
            })
            .await
    })
    .await
}

async fn users_seen_by_other() -> laravel::Result<i64> {
    let row = db::connection("other")?
        .query("SELECT COUNT(*) AS n FROM users")
        .select_one()
        .await?
        .expect("a count row");
    row.try_get::<i64>("n")
}
