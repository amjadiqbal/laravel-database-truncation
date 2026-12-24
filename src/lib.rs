//! Committed-visibility test databases for [Laravel Rust](https://github.com/laravel/rust-framework).
//!
//! `refresh_database()` runs each test inside a transaction that never commits. That is fast, but
//! rows a test writes are invisible to any other connection: a spawned server, a queue worker, a
//! second pool, `outside_transaction()`, or a test of locking and rollback. This crate gives those
//! tests a database whose writes really commit, in two ways:
//!
//! - [`TestDatabase`]: a brand-new database for one test (`CREATE DATABASE` on PostgreSQL and
//!   MySQL/MariaDB, a temporary file on SQLite), migrated, and dropped when the test ends. Tests
//!   still run in parallel.
//! - [`Truncation`] / [`truncate`]: Laravel PHP's `DatabaseTruncation` trait. Run the migrations
//!   once, then empty every table (except `migrations`) before each test. Use [`exclusive`] so
//!   tests that share the database take turns.
//!
//! ```no_run
//! use laravel::Application;
//! use laravel_database_truncation::TestDatabase;
//!
//! # async fn demo() -> laravel::Result<()> {
//! let mut database = TestDatabase::from_env();
//! let app = Application::configure()
//!     .for_testing(env!("CARGO_MANIFEST_DIR"))
//!     .with_config(database.configure("app"))
//!     .create();
//!
//! app.scope(async || {
//!     database
//!         .run(async || {
//!             // Migrated, committed, visible to every connection.
//!             Ok(())
//!         })
//!         .await
//! })
//! .await
//! # }
//! ```
//!
//! Don't enable `refresh_database()` on an application that uses this crate: its transaction
//! would hide the commits again.
#![cfg_attr(docsrs, feature(doc_cfg))]

mod database;
mod sql;
mod truncation;
mod url;

pub use database::TestDatabase;
pub use truncation::{Exclusive, Truncation, exclusive, truncate};
