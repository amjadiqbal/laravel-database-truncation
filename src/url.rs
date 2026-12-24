//! Just enough database-URL handling to swap the database name. No credentials are logged.

/// Which kind of server a URL points at.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    Postgres,
    MySql,
    Sqlite,
}

impl Kind {
    pub(crate) fn of(url: &str) -> Option<Self> {
        let scheme = url.split(':').next()?.to_ascii_lowercase();
        match scheme.as_str() {
            "postgres" | "postgresql" => Some(Self::Postgres),
            "mysql" | "mariadb" => Some(Self::MySql),
            "sqlite" => Some(Self::Sqlite),
            _ => None,
        }
    }
}

/// Split a server URL into (before the database name, the name, the query string with `?`).
fn split(url: &str) -> (&str, &str, &str) {
    let authority_start = url.find("://").map_or(0, |i| i + 3);
    let (body, query) = match url.find('?') {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, ""),
    };
    match body[authority_start..].find('/') {
        Some(slash) => {
            let at = authority_start + slash;
            (&body[..at], &body[at + 1..], query)
        }
        None => (body, "", query),
    }
}

/// The database name in a PostgreSQL or MySQL URL, if it has one.
pub(crate) fn database_name(url: &str) -> Option<&str> {
    let (_, name, _) = split(url);
    (!name.is_empty()).then_some(name)
}

/// The same URL with another database name.
pub(crate) fn with_database(url: &str, name: &str) -> String {
    let (base, _, query) = split(url);
    format!("{base}/{name}{query}")
}

/// A name that is safe to put inside identifier quotes on every driver: ASCII letters, digits and
/// underscores, at most 63 bytes (PostgreSQL's limit; MySQL allows 64).
pub(crate) fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    cleaned.chars().take(63).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(Kind::of("postgres://u:p@h/db"), Some(Kind::Postgres));
        assert_eq!(Kind::of("postgresql://h/db"), Some(Kind::Postgres));
        assert_eq!(Kind::of("mysql://h/db"), Some(Kind::MySql));
        assert_eq!(Kind::of("mariadb://h/db"), Some(Kind::MySql));
        assert_eq!(Kind::of("sqlite::memory:"), Some(Kind::Sqlite));
        assert_eq!(Kind::of("redis://h"), None);
    }

    #[test]
    fn swaps_the_name_and_keeps_the_rest() {
        assert_eq!(
            with_database("postgres://u:p@h:5432/app?sslmode=disable", "app_test_1"),
            "postgres://u:p@h:5432/app_test_1?sslmode=disable"
        );
        assert_eq!(
            with_database("mysql://root@h:3306", "x"),
            "mysql://root@h:3306/x"
        );
        assert_eq!(
            with_database("mysql://root@h:3306/", "x"),
            "mysql://root@h:3306/x"
        );
        assert_eq!(database_name("postgres://u:p@h/app?x=1"), Some("app"));
        assert_eq!(database_name("postgres://u:p@h"), None);
        // A password with a slash-free '@' still splits at the host.
        assert_eq!(database_name("mysql://u:p%40x@h/shop"), Some("shop"));
    }

    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize("My-App.db"), "my_app_db");
        assert_eq!(sanitize(&"a".repeat(100)).len(), 63);
    }
}
