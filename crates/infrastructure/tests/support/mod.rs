//! Shared safety helpers for destructive database integration tests.

#![allow(dead_code)]

/// Returns a PostgreSQL URL only when the parsed database name ends in `_test`.
///
/// Checking the whole URL is insufficient: a password or query parameter may
/// contain `_test` while the database itself is a development or production DB.
pub fn postgres_test_database_url(variable: &str) -> String {
    let url = std::env::var(variable).unwrap_or_else(|_| {
        panic!("{variable} 必须指向专用且可丢弃的 PostgreSQL 测试库（数据库名以 _test 结尾）")
    });
    let database = postgres_database_name(&url)
        .unwrap_or_else(|| panic!("{variable} 无法解析数据库名，拒绝执行破坏性测试: {url}"));
    assert!(
        database.ends_with("_test"),
        "拒绝在非测试数据库执行重置：数据库名 `{database}` 必须以 `_test` 结尾"
    );
    url
}

fn postgres_database_name(url: &str) -> Option<&str> {
    let (before_query, _) = url.split_once('?').unwrap_or((url, ""));
    let (_, path_and_fragment) = before_query.split_once("://")?;
    let path = path_and_fragment.rsplit_once('/')?.1;
    let path = path.split_once('#').map_or(path, |(path, _)| path);
    if path.is_empty() { None } else { Some(path) }
}

#[cfg(test)]
mod tests {
    use super::postgres_database_name;

    #[test]
    fn parses_database_name_instead_of_searching_the_url() {
        assert_eq!(
            postgres_database_name("postgres://user:pass@localhost:5432/jxc_test?sslmode=disable"),
            Some("jxc_test")
        );
        assert_eq!(
            postgres_database_name("postgres://user:jxc_test@localhost/jxc_dev"),
            Some("jxc_dev")
        );
        assert_eq!(
            postgres_database_name("postgres://user@localhost/jxc_test"),
            Some("jxc_test")
        );
        assert_eq!(postgres_database_name("postgres://user@localhost"), None);
    }
}
