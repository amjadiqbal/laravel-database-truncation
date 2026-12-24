//! Per-driver SQL. Every identifier is quoted here; none comes from user input at run time other
//! than table names read back from the database's own catalog.

use laravel::db::Driver;

pub(crate) fn quote(driver: Driver, identifier: &str) -> String {
    match driver {
        Driver::MySql | Driver::MariaDb => format!("`{}`", identifier.replace('`', "``")),
        Driver::Postgres | Driver::Sqlite => format!("\"{}\"", identifier.replace('"', "\"\"")),
    }
}

/// Lists the base tables of the connection's current database (or, on PostgreSQL, every schema on
/// the search path). Each row has `schema` (may be empty) and `name`.
pub(crate) fn list_tables(driver: Driver) -> &'static str {
    match driver {
        Driver::Postgres => {
            "SELECT schemaname::text AS schema, tablename::text AS name FROM pg_catalog.pg_tables \
             WHERE schemaname = ANY (current_schemas(false)) ORDER BY schemaname, tablename"
        }
        Driver::MySql | Driver::MariaDb => {
            "SELECT '' AS `schema`, CAST(table_name AS CHAR) AS name FROM information_schema.tables \
             WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE' ORDER BY table_name"
        }
        Driver::Sqlite => {
            "SELECT '' AS schema, name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' ORDER BY name"
        }
    }
}

/// The name of the database the connection is using (for the safety check).
pub(crate) fn current_database(driver: Driver) -> &'static str {
    match driver {
        Driver::Postgres => "SELECT current_database()::text AS name",
        Driver::MySql | Driver::MariaDb => "SELECT CAST(DATABASE() AS CHAR) AS name",
        Driver::Sqlite => "SELECT file AS name FROM pragma_database_list WHERE name = 'main'",
    }
}

/// One batch that empties `tables` (already quoted, schema-qualified where needed), with foreign
/// key checks off for the duration, and resets auto-increment counters.
pub(crate) fn truncate_batch(driver: Driver, tables: &[String], sqlite_sequence: bool) -> String {
    match driver {
        Driver::Postgres => format!(
            "TRUNCATE TABLE {} RESTART IDENTITY CASCADE",
            tables.join(", ")
        ),
        Driver::MySql | Driver::MariaDb => {
            let mut sql = String::from("SET FOREIGN_KEY_CHECKS = 0");
            for table in tables {
                sql.push_str("; TRUNCATE TABLE ");
                sql.push_str(table);
            }
            sql.push_str("; SET FOREIGN_KEY_CHECKS = 1");
            sql
        }
        Driver::Sqlite => {
            let mut sql = String::from("PRAGMA foreign_keys = OFF");
            for table in tables {
                sql.push_str("; DELETE FROM ");
                sql.push_str(table);
            }
            if sqlite_sequence {
                sql.push_str("; DELETE FROM sqlite_sequence");
            }
            sql.push_str("; PRAGMA foreign_keys = ON");
            sql
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(quote(Driver::Postgres, "a\"b"), "\"a\"\"b\"");
        assert_eq!(quote(Driver::MySql, "a`b"), "`a``b`");
    }

    #[test]
    fn batches() {
        let t = vec!["\"a\"".to_owned(), "\"b\"".to_owned()];
        assert_eq!(
            truncate_batch(Driver::Postgres, &t, false),
            "TRUNCATE TABLE \"a\", \"b\" RESTART IDENTITY CASCADE"
        );
        let s = truncate_batch(Driver::Sqlite, &t, true);
        assert!(s.starts_with("PRAGMA foreign_keys = OFF; DELETE FROM \"a\""));
        assert!(s.contains("DELETE FROM sqlite_sequence"));
        let m = truncate_batch(Driver::MySql, &["`a`".to_owned()], false);
        assert_eq!(
            m,
            "SET FOREIGN_KEY_CHECKS = 0; TRUNCATE TABLE `a`; SET FOREIGN_KEY_CHECKS = 1"
        );
    }
}
