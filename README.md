# laravel-database-truncation

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/amjadiqbal/laravel-database-truncation/main/art/banner-dark.png">
  <img alt="A chalkboard: the users and posts tables wiped clean, countries kept with except(), and the migrations table boxed with DO NOT ERASE" src="https://raw.githubusercontent.com/amjadiqbal/laravel-database-truncation/main/art/banner-light.png">
</picture>

Test databases whose writes **really commit**, for [Laravel Rust](https://github.com/laravel/rust-framework).

[![crates.io](https://img.shields.io/crates/v/laravel-database-truncation.svg)](https://crates.io/crates/laravel-database-truncation)
[![docs.rs](https://docs.rs/laravel-database-truncation/badge.svg)](https://docs.rs/laravel-database-truncation)

Laravel Rust's `refresh_database()` runs every test inside a transaction that never commits. That is
fast, and right for most tests. It is wrong for a test whose rows must be seen by **another
connection**:

- a real server you spawn (WebSocket upgrades, browser tests),
- a queue worker or a second pool,
- `outside_transaction()` writes such as audit rows ([#1275](https://github.com/laravel/rust-framework/issues/1275)),
- tests of locking, isolation levels or rollback,
- tests hit by lost rows when a query is cancelled mid-checkout ([#1444](https://github.com/laravel/rust-framework/issues/1444), [#1446](https://github.com/laravel/rust-framework/issues/1446)).

This is [laravel/rust-framework#1478](https://github.com/laravel/rust-framework/issues/1478), and it is
what Laravel PHP's `DatabaseTruncation` trait is for. This crate gives you two ways:

| | `TestDatabase` | `Truncation` |
|---|---|---|
| What | A brand-new database for one test, dropped after | Laravel's `DatabaseTruncation`: one database, emptied before each test |
| Parallel tests | Yes, each has its own database | Take turns with `exclusive()` |
| Cost per test | `CREATE DATABASE` + migrations | One `TRUNCATE` batch |
| Drivers | PostgreSQL, MySQL, MariaDB, SQLite | PostgreSQL, MySQL, MariaDB, SQLite |

## Install

```sh
cargo add --dev laravel-database-truncation
```

Your app already enables a Laravel Rust database driver; nothing else to configure.

## A database of its own per test

```rust
use laravel::Application;
use laravel_database_truncation::TestDatabase;

#[tokio::test]
async fn the_worker_sees_the_order() -> laravel::Result<()> {
    let mut database = TestDatabase::from_env(); // based on DATABASE_URL, or SQLite
    let app = app::configure()                   // your app, *without* refresh_database()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_config(database.configure("app"))  // point the default connection at the new database
        .create();

    app.scope(async || {
        database
            .run(async || {
                // Created and migrated. Everything you write here commits, so a server,
                // worker or second connection sees it. Dropped afterwards, even on panic.
                Ok(())
            })
            .await
    })
    .await
}
```

On PostgreSQL and MySQL the database is called `<your database>_test_<pid>_<n>_<random>` and is
created through a second connection to your base URL, so the user needs permission to create
databases (as `refresh_database()` already requires). PostgreSQL drops it `WITH (FORCE)`. SQLite uses
a file in the temp directory.

`keep()` leaves the database in place (its name is printed) so you can inspect it.
`without_migrations()` skips the migrations.

## Laravel's DatabaseTruncation

```rust
use laravel_database_truncation::{Truncation, exclusive, truncate};

// inside app.scope, at the start of each test that shares the database:
let _turn = exclusive("app")?;   // tests on the same database run one at a time, across processes
truncate().await?;               // first time: run migrations; every time: empty all tables

// or, with Laravel's options:
Truncation::new()
    .connection("app")          // $connectionsToTruncate
    .except(["countries"])      // $exceptTables (migrations is always kept)
    .only(["orders", "users"])  // $tablesToTruncate
    .run()
    .await?;
```

Foreign key checks are turned off for the batch (`TRUNCATE … RESTART IDENTITY CASCADE` on PostgreSQL,
`FOREIGN_KEY_CHECKS = 0` on MySQL/MariaDB, `PRAGMA foreign_keys = OFF` on SQLite), and auto-increment
counters restart at 1.

**Safety net:** it refuses to truncate a database whose name doesn't contain `test` (SQLite files in
the temp directory and in-memory databases are fine). Call `allow_any_database()` to turn that off.

## Don't mix with refresh_database()

Build the application without `refresh_database()` for these tests (call your app's `configure()`
rather than `testing::configure()`): its uncommitted transaction would hide the commits again. Keep
`refresh_database()` for everything else; it is faster.

## Compatibility

| laravel-database-truncation | Laravel Rust | Rust |
|---|---|---|
| 0.1 | 0.5 | 1.99+ |

CI runs the tests on SQLite (Linux, macOS, Windows), PostgreSQL 18, MySQL 8.4 and MariaDB 11.4, and
installs the packaged crate into a fresh `laravel/rust` app.

## Licence

MIT. Not affiliated with or endorsed by Laravel.
