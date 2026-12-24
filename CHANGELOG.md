# Changelog

## 0.1.0 — 2026-12-24

First release.

- `TestDatabase`: a new, migrated database per test (PostgreSQL, MySQL, MariaDB, SQLite), dropped afterwards even when the test fails or panics; `keep()`, `without_migrations()`.
- `Truncation` / `truncate()`: Laravel's `DatabaseTruncation` — migrate once per process, then empty every table except `migrations`, with foreign key checks off and auto-increment reset; `except`, `only`, `connection`, `without_migrations`.
- Safety check: refuses a database whose name doesn't contain `test` unless `allow_any_database()`.
- `exclusive(key)`: a cross-process turn for tests that share one database.
