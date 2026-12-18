//! SQLite → PostgreSQL 离线迁移 CLI。
//!
//! 源库始终以只读方式打开；目标库先执行 v2 迁移，再在单个事务内按外键
//! 依赖顺序批量复制双端共有表。SQLite 的定点整数会按 PG 列精度还原为
//! 十进制值，UUID 原样保留；重复执行依赖主键冲突跳过。

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    str::FromStr,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use jxc_application::Migrator;
use jxc_infrastructure::{
    PgMigrator,
    generation::{ensure_postgres_generation, ensure_sqlite_generation},
};
use rust_decimal::Decimal;
use serde_json::Value as JsonValue;
use sqlx::{
    AssertSqlSafe, PgConnection, PgPool, Postgres, QueryBuilder, Row, Sqlite, SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteRow},
};
use uuid::Uuid;

const USAGE: &str = "用法：jxc-server.exe migrate-to-pg --database <jxc.db> --database-url <postgres://...> [--batch-size 500]";
const EXCLUDED_TABLES: [&str; 2] = ["_sqlx_migrations", "_jxc_schema_generation"];

#[derive(Debug, Clone)]
struct ColumnMeta {
    name: String,
    data_type: String,
    numeric_scale: Option<i32>,
}

#[derive(Debug, Clone)]
struct TableMeta {
    columns: Vec<ColumnMeta>,
}

#[derive(Debug, Clone, Copy)]
pub struct MigrationSummary {
    pub tables: usize,
    pub rows: u64,
}

pub async fn run(arguments: &[String]) -> Result<()> {
    let mut database = None;
    let mut database_url = None;
    let mut batch_size = 500usize;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--database" => {
                database = Some(PathBuf::from(argument_value(
                    arguments,
                    &mut index,
                    "--database",
                )?));
            }
            "--database-url" => {
                database_url = Some(argument_value(arguments, &mut index, "--database-url")?);
            }
            "--batch-size" => {
                let value = argument_value(arguments, &mut index, "--batch-size")?;
                batch_size = value.parse().context("--batch-size 必须是正整数")?;
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => bail!("未知迁移参数：{other}\n{USAGE}"),
        }
        index += 1;
    }
    let database = database.context(USAGE)?;
    let database_url = database_url.context(USAGE)?;
    if batch_size == 0 || batch_size > 10_000 {
        bail!("--batch-size 必须在 1–10000 之间");
    }
    let summary = migrate_database(&database, database_url, batch_size).await?;
    println!(
        "迁移完成：{} 张表，写入/确认 {} 行（重复执行不会产生重复数据）",
        summary.tables, summary.rows
    );
    Ok(())
}

pub async fn migrate_database(
    database: &Path,
    database_url: &str,
    batch_size: usize,
) -> Result<MigrationSummary> {
    if !database.is_file() {
        bail!("源 SQLite 数据库不存在：{}", database.display());
    }
    let source_options = SqliteConnectOptions::new()
        .filename(database)
        .create_if_missing(false)
        .read_only(true)
        .busy_timeout(Duration::from_secs(30));
    let source = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(source_options)
        .await
        .with_context(|| format!("无法只读打开源数据库：{}", database.display()))?;
    let quick_check: String = sqlx::query_scalar("PRAGMA quick_check")
        .fetch_one(&source)
        .await
        .context("无法校验源数据库完整性")?;
    if quick_check != "ok" {
        bail!("源数据库完整性检查失败：{quick_check}");
    }
    ensure_sqlite_generation(&source)
        .await
        .context("源 SQLite 不是可迁移的 v2 数据库")?;

    let target = PgPool::connect(database_url)
        .await
        .context("无法连接目标 PostgreSQL")?;
    PgMigrator(target.clone())
        .migrate()
        .await
        .context("目标 PostgreSQL v2 迁移失败")?;
    ensure_postgres_generation(&target)
        .await
        .context("目标 PostgreSQL 不是 v2 数据库")?;

    let source_tables = load_source_tables(&source).await?;
    let target_tables = load_target_tables(&target).await?;
    for table in source_tables.difference(&target_tables) {
        let rows = count_source_rows(&source, table).await?;
        if rows > 0 {
            bail!(
                "源库表 {table} 有 {rows} 行，但 PostgreSQL 没有对应表；请先人工映射，拒绝静默丢数据"
            );
        }
    }

    let mut tables = BTreeMap::new();
    for table in source_tables.intersection(&target_tables) {
        let pg_columns = load_target_columns(&target, table).await?;
        let sqlite_columns = load_source_columns(&source, table).await?;
        let columns: Vec<_> = pg_columns
            .into_iter()
            .filter(|column| sqlite_columns.contains(&column.name))
            .collect();
        if columns.is_empty() {
            bail!("表 {table} 在双端没有可用公共列");
        }
        let primary_keys: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM information_schema.table_constraints tc \
             JOIN information_schema.key_column_usage kcu \
               ON kcu.constraint_catalog=tc.constraint_catalog \
              AND kcu.constraint_schema=tc.constraint_schema \
              AND kcu.constraint_name=tc.constraint_name \
             WHERE tc.constraint_type='PRIMARY KEY' \
               AND tc.table_schema='public' AND tc.table_name=$1",
        )
        .bind(table)
        .fetch_one(&target)
        .await
        .context("读取目标表主键失败")?;
        if primary_keys == 0 {
            bail!("目标表 {table} 没有主键，无法保证重复导入幂等");
        }
        tables.insert(table.clone(), TableMeta { columns });
    }

    let dependencies = load_foreign_keys(&target, &tables).await?;
    let order = topological_order(&tables, dependencies)?;

    let mut tx = target.begin().await.context("无法开启迁移事务")?;
    // products ↔ product_units 等可延迟外键构成真实环；事务内延后检查，
    // 非延迟外键仍由拓扑顺序保证。
    sqlx::query("SET CONSTRAINTS ALL DEFERRED")
        .execute(&mut *tx)
        .await
        .context("无法将外键约束设为延迟检查")?;
    let mut source_counts = BTreeMap::new();
    let mut written = 0u64;
    for table_name in &order {
        let table = &tables[table_name];
        let source_count = count_source_rows(&source, table_name).await?;
        source_counts.insert(table_name.clone(), source_count);
        if source_count == 0 {
            continue;
        }
        let column_sql = table
            .columns
            .iter()
            .map(|column| quote_ident(&column.name))
            .collect::<Result<Vec<_>>>()?
            .join(",");
        let table_sql = quote_ident(table_name)?;
        let select_sql =
            format!("SELECT {column_sql} FROM {table_sql} ORDER BY rowid LIMIT ?1 OFFSET ?2");
        let mut offset = 0i64;
        while offset < source_count {
            let rows = sqlx::query(AssertSqlSafe(select_sql.as_str()))
                .bind(batch_size as i64)
                .bind(offset)
                .fetch_all(&source)
                .await
                .with_context(|| format!("读取源表 {table_name} 失败"))?;
            if rows.is_empty() {
                break;
            }
            let mut builder = QueryBuilder::<Postgres>::new("INSERT INTO ");
            builder.push(table_sql.clone());
            builder.push(" (");
            builder.push(column_sql.clone());
            builder.push(") VALUES ");
            for (row_index, row) in rows.iter().enumerate() {
                if row_index > 0 {
                    builder.push(", ");
                }
                builder.push("(");
                for (column_index, column) in table.columns.iter().enumerate() {
                    if column_index > 0 {
                        builder.push(",");
                    }
                    push_cell(&mut builder, row, column, table_name)?;
                }
                builder.push(")");
            }
            builder.push(" ON CONFLICT DO NOTHING");
            let result = builder
                .build()
                .execute(&mut *tx)
                .await
                .with_context(|| format!("写入目标表 {table_name} 失败"))?;
            written += result.rows_affected();
            offset += rows.len() as i64;
        }
    }

    for (table_name, source_count) in source_counts {
        let target_count = count_target_rows(&mut tx, &table_name).await?;
        if target_count != source_count {
            bail!("表 {table_name} 行数不一致：SQLite={source_count}, PostgreSQL={target_count}");
        }
    }
    validate_uuid_sets(&mut tx, &source, &tables).await?;
    validate_summaries(&mut tx, &source, &tables).await?;

    tx.commit().await.context("无法提交迁移事务")?;
    source.close().await;
    target.close().await;
    Ok(MigrationSummary {
        tables: tables.len(),
        rows: written,
    })
}

fn argument_value<'a>(arguments: &'a [String], index: &mut usize, name: &str) -> Result<&'a str> {
    *index += 1;
    arguments
        .get(*index)
        .map(String::as_str)
        .filter(|value| !value.starts_with("--"))
        .with_context(|| format!("{name} 缺少参数值"))
}

fn quote_ident(name: &str) -> Result<String> {
    let mut characters = name.chars();
    let first = characters.next().context("空的数据库标识符")?;
    if !(first.is_ascii_alphabetic() || first == '_')
        || !characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
    {
        bail!("不安全的数据库标识符：{name}");
    }
    Ok(format!("\"{name}\""))
}

async fn load_source_tables(pool: &SqlitePool) -> Result<BTreeSet<String>> {
    let rows = sqlx::query_scalar::<_, String>(
        "SELECT name FROM sqlite_master \
         WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .fetch_all(pool)
    .await
    .context("无法读取 SQLite 表清单")?;
    Ok(rows
        .into_iter()
        .filter(|name| !EXCLUDED_TABLES.contains(&name.as_str()))
        .collect())
}

async fn load_target_tables(pool: &PgPool) -> Result<BTreeSet<String>> {
    let rows = sqlx::query_scalar::<_, String>(
        "SELECT table_name FROM information_schema.tables \
         WHERE table_schema='public' ORDER BY table_name",
    )
    .fetch_all(pool)
    .await
    .context("无法读取 PostgreSQL 表清单")?;
    Ok(rows
        .into_iter()
        .filter(|name| !EXCLUDED_TABLES.contains(&name.as_str()))
        .collect())
}

async fn load_source_columns(pool: &SqlitePool, table: &str) -> Result<BTreeSet<String>> {
    let mut builder = QueryBuilder::<Sqlite>::new("PRAGMA table_info(");
    builder.push(quote_ident(table)?);
    builder.push(")");
    let rows = builder
        .build()
        .fetch_all(pool)
        .await
        .with_context(|| format!("无法读取 {table} 的 SQLite 列"))?;
    rows.iter()
        .map(|row| {
            row.try_get::<String, _>("name")
                .context("读取 SQLite 列名失败")
        })
        .collect()
}

async fn load_target_columns(pool: &PgPool, table: &str) -> Result<Vec<ColumnMeta>> {
    let rows = sqlx::query(
        "SELECT column_name,data_type,numeric_scale FROM information_schema.columns \
         WHERE table_schema='public' AND table_name=$1 ORDER BY ordinal_position",
    )
    .bind(table)
    .fetch_all(pool)
    .await
    .with_context(|| format!("无法读取 {table} 的 PostgreSQL 列"))?;
    rows.iter()
        .map(|row| {
            Ok(ColumnMeta {
                name: row.try_get("column_name")?,
                data_type: row.try_get("data_type")?,
                numeric_scale: row.try_get("numeric_scale")?,
            })
        })
        .collect()
}

async fn load_foreign_keys(
    pool: &PgPool,
    tables: &BTreeMap<String, TableMeta>,
) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let rows = sqlx::query(
        "SELECT child.relname AS child, parent.relname AS parent, con.condeferrable \
         FROM pg_catalog.pg_constraint con \
         JOIN pg_catalog.pg_class child ON child.oid=con.conrelid \
         JOIN pg_catalog.pg_namespace ns ON ns.oid=child.relnamespace \
         JOIN pg_catalog.pg_class parent ON parent.oid=con.confrelid \
         WHERE con.contype='f' AND ns.nspname='public'",
    )
    .fetch_all(pool)
    .await
    .context("无法读取 PostgreSQL 外键依赖")?;
    let mut dependencies: BTreeMap<String, BTreeSet<String>> = tables
        .keys()
        .map(|name| (name.clone(), BTreeSet::new()))
        .collect();
    for row in rows {
        let child: String = row.try_get("child")?;
        let parent: String = row.try_get("parent")?;
        let deferrable: bool = row.try_get("condeferrable")?;
        if deferrable {
            continue;
        }
        if tables.contains_key(&child) && tables.contains_key(&parent) && child != parent {
            dependencies.entry(child).or_default().insert(parent);
        }
    }
    Ok(dependencies)
}

fn topological_order(
    tables: &BTreeMap<String, TableMeta>,
    mut dependencies: BTreeMap<String, BTreeSet<String>>,
) -> Result<Vec<String>> {
    let mut remaining: BTreeSet<_> = tables.keys().cloned().collect();
    let mut order = Vec::with_capacity(tables.len());
    while !remaining.is_empty() {
        let ready: Vec<_> = remaining
            .iter()
            .filter(|table| {
                dependencies
                    .get(*table)
                    .is_none_or(|parents| parents.is_empty())
            })
            .cloned()
            .collect();
        if ready.is_empty() {
            let pending: BTreeMap<_, _> = remaining
                .iter()
                .map(|table| {
                    (
                        table.clone(),
                        dependencies.get(table).cloned().unwrap_or_default(),
                    )
                })
                .collect();
            bail!("目标库外键依赖存在环，无法安全确定迁移顺序：{pending:?}");
        }
        for table in ready {
            remaining.remove(&table);
            for parents in dependencies.values_mut() {
                parents.remove(&table);
            }
            order.push(table);
        }
    }
    Ok(order)
}

async fn count_source_rows(pool: &SqlitePool, table: &str) -> Result<i64> {
    let mut builder = QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM ");
    builder.push(quote_ident(table)?);
    Ok(builder
        .build()
        .fetch_one(pool)
        .await?
        .try_get::<i64, _>("COUNT(*)")?)
}

async fn count_target_rows(connection: &mut PgConnection, table: &str) -> Result<i64> {
    let mut builder = QueryBuilder::<Postgres>::new("SELECT COUNT(*) AS total FROM ");
    builder.push(quote_ident(table)?);
    Ok(builder
        .build()
        .fetch_one(connection)
        .await?
        .try_get::<i64, _>("total")?)
}

fn push_cell(
    builder: &mut QueryBuilder<Postgres>,
    row: &SqliteRow,
    column: &ColumnMeta,
    table: &str,
) -> Result<()> {
    let name = column.name.as_str();
    match column.data_type.as_str() {
        "uuid" => {
            builder.push_bind(read_uuid(row, name, table, &column.name)?);
        }
        "boolean" => {
            builder.push_bind(read_bool(row, name)?);
        }
        "text" | "character varying" | "character" => {
            builder.push_bind(read_text(row, name)?);
        }
        "smallint" => {
            builder.push_bind(read_i64(row, name)?.map(|value| value as i16));
        }
        "integer" => {
            builder.push_bind(read_i64(row, name)?.map(|value| value as i32));
        }
        "bigint" => {
            builder.push_bind(read_i64(row, name)?);
        }
        "numeric" | "decimal" => {
            let scale = column.numeric_scale.unwrap_or(0).clamp(0, 18) as u32;
            builder.push_bind(read_decimal(row, name, scale, table, &column.name)?);
        }
        "real" => {
            builder.push_bind(read_i64(row, name)?.map(|value| value as f32));
        }
        "double precision" => {
            builder.push_bind(read_i64(row, name)?.map(|value| value as f64));
        }
        "timestamp with time zone" => {
            builder.push_bind(read_timestamp(row, name, table, &column.name)?);
        }
        "timestamp without time zone" => {
            builder.push_bind(read_naive_timestamp(row, name, table, &column.name)?);
        }
        "date" => {
            builder.push_bind(read_date(row, name, table, &column.name)?);
        }
        "json" | "jsonb" => {
            builder.push_bind(read_json(row, name, table, &column.name)?);
        }
        other => bail!("表 {table}.{} 使用了未支持的 PG 类型 {other}", column.name),
    }
    Ok(())
}

fn read_text(row: &SqliteRow, name: &str) -> Result<Option<String>> {
    row.try_get::<Option<String>, _>(name)
        .with_context(|| format!("读取 SQLite 文本列 {name} 失败"))
}

fn read_i64(row: &SqliteRow, name: &str) -> Result<Option<i64>> {
    if let Ok(Some(value)) = row.try_get::<Option<i64>, _>(name) {
        return Ok(Some(value));
    }
    read_text(row, name)?
        .map(|value| {
            value
                .parse::<i64>()
                .with_context(|| format!("列 {name} 的整数值无效：{value}"))
        })
        .transpose()
}

fn read_bool(row: &SqliteRow, name: &str) -> Result<Option<bool>> {
    if let Some(value) = read_i64(row, name)? {
        return Ok(Some(value != 0));
    }
    read_text(row, name)?
        .map(|value| match value.to_ascii_lowercase().as_str() {
            "1" | "true" | "t" | "yes" => Ok(true),
            "0" | "false" | "f" | "no" => Ok(false),
            _ => bail!("列 {name} 的布尔值无效：{value}"),
        })
        .transpose()
}

fn read_uuid(row: &SqliteRow, name: &str, table: &str, column: &str) -> Result<Option<Uuid>> {
    read_text(row, name)?
        .map(|value| {
            Uuid::parse_str(&value)
                .with_context(|| format!("{table}.{column} 的 UUID 无效：{value}"))
        })
        .transpose()
}

fn read_decimal(
    row: &SqliteRow,
    name: &str,
    scale: u32,
    table: &str,
    column: &str,
) -> Result<Option<Decimal>> {
    if let Some(raw) = row.try_get::<Option<i64>, _>(name).ok().flatten() {
        return Ok(Some(Decimal::new(raw, scale)));
    }
    read_text(row, name)?
        .map(|value| {
            if value.contains('.') {
                Decimal::from_str(&value).map_err(anyhow::Error::new)
            } else {
                value
                    .parse::<i64>()
                    .map(|raw| Decimal::new(raw, scale))
                    .map_err(anyhow::Error::new)
            }
            .with_context(|| format!("{table}.{column} 的十进制值无效：{value}"))
        })
        .transpose()
}

fn read_timestamp(
    row: &SqliteRow,
    name: &str,
    table: &str,
    column: &str,
) -> Result<Option<DateTime<Utc>>> {
    let Some(value) = read_text(row, name)? else {
        return Ok(None);
    };
    let parsed = DateTime::parse_from_rfc3339(&value)
        .map(|value| value.with_timezone(&Utc))
        .or_else(|_| {
            NaiveDateTime::parse_from_str(&value, "%Y-%m-%d %H:%M:%S%.f")
                .map(|value| value.and_utc())
        })
        .with_context(|| format!("{table}.{column} 的时间戳无效：{value}"))?;
    Ok(Some(parsed))
}

fn read_naive_timestamp(
    row: &SqliteRow,
    name: &str,
    table: &str,
    column: &str,
) -> Result<Option<NaiveDateTime>> {
    let Some(value) = read_text(row, name)? else {
        return Ok(None);
    };
    let parsed = NaiveDateTime::parse_from_str(&value, "%Y-%m-%d %H:%M:%S%.f")
        .or_else(|_| {
            DateTime::parse_from_rfc3339(&value).map(|value| value.with_timezone(&Utc).naive_utc())
        })
        .with_context(|| format!("{table}.{column} 的时间戳无效：{value}"))?;
    Ok(Some(parsed))
}

fn read_date(row: &SqliteRow, name: &str, table: &str, column: &str) -> Result<Option<NaiveDate>> {
    read_text(row, name)?
        .map(|value| {
            NaiveDate::parse_from_str(&value, "%Y-%m-%d")
                .with_context(|| format!("{table}.{column} 的日期无效：{value}"))
        })
        .transpose()
}

fn read_json(row: &SqliteRow, name: &str, table: &str, column: &str) -> Result<Option<JsonValue>> {
    read_text(row, name)?
        .map(|value| {
            serde_json::from_str(&value)
                .with_context(|| format!("{table}.{column} 的 JSON 无效：{value}"))
        })
        .transpose()
}

async fn validate_uuid_sets(
    connection: &mut PgConnection,
    source: &SqlitePool,
    tables: &BTreeMap<String, TableMeta>,
) -> Result<()> {
    for (table_name, table) in tables {
        let Some(id_column) = table
            .columns
            .iter()
            .find(|column| column.name == "id" && column.data_type == "uuid")
        else {
            continue;
        };
        let ident = quote_ident(table_name)?;
        let select_sql = format!("SELECT id FROM {ident} ORDER BY id");
        let source_ids = sqlx::query_scalar::<_, String>(AssertSqlSafe(select_sql.as_str()))
            .fetch_all(source)
            .await?
            .into_iter()
            .map(|value| Uuid::parse_str(&value).context("源库 UUID 无效"))
            .collect::<Result<Vec<_>>>()?;
        let target_ids = sqlx::query_scalar::<_, Uuid>(AssertSqlSafe(select_sql.as_str()))
            .fetch_all(&mut *connection)
            .await?;
        if source_ids != target_ids {
            bail!("表 {table_name} 的 UUID 集合不一致，拒绝提交迁移");
        }
        let _ = id_column;
    }
    Ok(())
}

const SUM_CHECKS: &[(&str, &[(&str, i32)])] = &[
    ("stocks", &[("qty", 4), ("total_amount", 4)]),
    ("stock_flows", &[("qty", 4)]),
    (
        "stock_cost_flows",
        &[("qty", 4), ("unit_cost", 6), ("amount", 4)],
    ),
];

async fn validate_summaries(
    connection: &mut PgConnection,
    source: &SqlitePool,
    tables: &BTreeMap<String, TableMeta>,
) -> Result<()> {
    for (table_name, columns) in SUM_CHECKS {
        if !tables.contains_key(*table_name) {
            continue;
        }
        let table = quote_ident(table_name)?;
        for (column_name, scale) in *columns {
            let column = quote_ident(column_name)?;
            let source_sql =
                format!("SELECT COALESCE(SUM(CAST({column} AS INTEGER)),0) FROM {table}");
            let source_sum: i64 = sqlx::query_scalar(AssertSqlSafe(source_sql.as_str()))
                .fetch_one(source)
                .await?;
            let target_sql = format!("SELECT COALESCE(SUM({column}),0) FROM {table}");
            let target_sum: Decimal = sqlx::query_scalar(AssertSqlSafe(target_sql.as_str()))
                .fetch_one(&mut *connection)
                .await?;
            let expected = Decimal::new(source_sum, *scale as u32);
            if target_sum.normalize() != expected.normalize() {
                bail!(
                    "{table_name}.{column_name} 汇总不一致：SQLite 原始和 {source_sum}（精度 {scale}），PostgreSQL={target_sum}"
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_migration_arguments() {
        let arguments = vec![
            "--database".to_string(),
            "source.db".to_string(),
            "--database-url".to_string(),
            "postgres://localhost/jxc_test".to_string(),
            "--batch-size".to_string(),
            "12".to_string(),
        ];
        let mut index = 0;
        assert_eq!(
            argument_value(&arguments, &mut index, "--database").unwrap(),
            "source.db"
        );
        index += 1;
        assert_eq!(
            argument_value(&arguments, &mut index, "--database-url").unwrap(),
            "postgres://localhost/jxc_test"
        );
        index += 1;
        assert_eq!(
            argument_value(&arguments, &mut index, "--batch-size").unwrap(),
            "12"
        );
        index += 1;
        assert!(argument_value(&arguments, &mut index, "--batch-size").is_err());
    }

    #[test]
    fn rejects_unsafe_identifiers() {
        assert!(quote_ident("stocks").is_ok());
        assert!(quote_ident("stocks;DROP TABLE users").is_err());
    }

    fn migration_test_database_url() -> String {
        let url = std::env::var("JXC_INFRA_TEST_DATABASE_URL")
            .expect("JXC_INFRA_TEST_DATABASE_URL 必须指向一次性测试库");
        let without_query = url.split('?').next().unwrap_or(&url);
        let database = without_query.rsplit('/').next().unwrap_or("");
        assert!(
            database.ends_with("_test"),
            "拒绝在非测试数据库执行迁移：{database}"
        );
        url
    }

    #[tokio::test]
    #[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
    async fn migrates_core_v2_dataset_idempotently() {
        use jxc_infrastructure::SqliteMigrator;

        let url = migration_test_database_url();
        let target = PgPool::connect(&url).await.unwrap();
        sqlx::query("DROP SCHEMA public CASCADE")
            .execute(&target)
            .await
            .unwrap();
        sqlx::query("CREATE SCHEMA public")
            .execute(&target)
            .await
            .unwrap();
        target.close().await;

        let source_path =
            std::env::temp_dir().join(format!("jxc-sqlite-to-pg-{}.db", Uuid::now_v7().simple()));
        let options = SqliteConnectOptions::new()
            .filename(&source_path)
            .create_if_missing(true)
            .foreign_keys(true);
        let source = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        SqliteMigrator(source.clone()).migrate().await.unwrap();

        let tenant = Uuid::now_v7();
        let unit = Uuid::now_v7();
        let goods = Uuid::now_v7();
        let warehouse = Uuid::now_v7();
        let sku = Uuid::now_v7();
        let stock = Uuid::now_v7();
        let flow = Uuid::now_v7();
        let cost_flow = Uuid::now_v7();
        let now = "2026-12-18T00:00:00.000Z";

        sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'迁移测试')")
            .bind(tenant.to_string())
            .execute(&source)
            .await
            .unwrap();
        sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES (?1,?2,'个')")
            .bind(unit.to_string())
            .bind(tenant.to_string())
            .execute(&source)
            .await
            .unwrap();
        sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES (?1,?2,'G-MIGRATE','迁移商品',?3)")
            .bind(goods.to_string())
            .bind(tenant.to_string())
            .bind(unit.to_string())
            .execute(&source)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-MIGRATE','迁移仓')",
        )
        .bind(warehouse.to_string())
        .bind(tenant.to_string())
        .execute(&source)
        .await
        .unwrap();
        sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES (?1,?2,?3,'SKU-MIGRATE',?4,1000000)")
            .bind(sku.to_string())
            .bind(tenant.to_string())
            .bind(goods.to_string())
            .bind(unit.to_string())
            .execute(&source)
            .await
            .unwrap();
        sqlx::query("INSERT INTO stocks (id,tenant_id,warehouse_id,sku_id,batch_no,expire_date,qty,reserved_qty,avg_cost,total_amount,version,created_at,updated_at) VALUES (?1,?2,?3,?4,'B-MIGRATE',NULL,100000,0,2500000,250000,1,?5,?5)")
            .bind(stock.to_string())
            .bind(tenant.to_string())
            .bind(warehouse.to_string())
            .bind(sku.to_string())
            .bind(now)
            .execute(&source)
            .await
            .unwrap();
        sqlx::query("INSERT INTO stock_flows (id,tenant_id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after,reference_type,reference_id,source_line_key,request_key,occurred_at,created_at) VALUES (?1,?2,?3,?4,'B-MIGRATE','in','purchase_receipt',100000,100000,'test','migrate-bill','in-1','request-in-1',?5,?5)")
            .bind(flow.to_string())
            .bind(tenant.to_string())
            .bind(warehouse.to_string())
            .bind(sku.to_string())
            .bind(now)
            .execute(&source)
            .await
            .unwrap();
        sqlx::query("INSERT INTO stock_cost_flows (id,tenant_id,warehouse_id,sku_id,batch_no,direction,qty,unit_cost,amount,method,is_estimated,reversed,occurred_at,created_at) VALUES (?1,?2,?3,?4,'B-MIGRATE','in',100000,2500000,250000,'moving_avg',0,0,?5,?5)")
            .bind(cost_flow.to_string())
            .bind(tenant.to_string())
            .bind(warehouse.to_string())
            .bind(sku.to_string())
            .bind(now)
            .execute(&source)
            .await
            .unwrap();
        source.close().await;

        let first = migrate_database(&source_path, &url, 2).await.unwrap();
        assert!(first.tables > 0);
        assert!(first.rows > 0);
        let second = migrate_database(&source_path, &url, 100).await.unwrap();
        assert_eq!(second.tables, first.tables);
        assert_eq!(second.rows, 0, "重复迁移必须不再写入任何行");

        let target = PgPool::connect(&url).await.unwrap();
        let stock_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stocks")
            .fetch_one(&target)
            .await
            .unwrap();
        assert_eq!(stock_rows, 1);
        let migrated_tenant: Uuid = sqlx::query_scalar("SELECT id FROM tenants")
            .fetch_one(&target)
            .await
            .unwrap();
        assert_eq!(migrated_tenant, tenant);
        let migrated_sku: Uuid = sqlx::query_scalar("SELECT id FROM skus")
            .fetch_one(&target)
            .await
            .unwrap();
        assert_eq!(migrated_sku, sku);
        let qty: Decimal = sqlx::query_scalar("SELECT qty FROM stocks")
            .fetch_one(&target)
            .await
            .unwrap();
        assert_eq!(qty.normalize(), Decimal::new(100_000, 4).normalize());
        let amount: Decimal = sqlx::query_scalar("SELECT total_amount FROM stocks")
            .fetch_one(&target)
            .await
            .unwrap();
        assert_eq!(amount.normalize(), Decimal::new(250_000, 4).normalize());
        let unit_cost: Decimal = sqlx::query_scalar("SELECT unit_cost FROM stock_cost_flows")
            .fetch_one(&target)
            .await
            .unwrap();
        assert_eq!(
            unit_cost.normalize(),
            Decimal::new(2_500_000, 6).normalize()
        );
        let cost_amount: Decimal = sqlx::query_scalar("SELECT amount FROM stock_cost_flows")
            .fetch_one(&target)
            .await
            .unwrap();
        assert_eq!(
            cost_amount.normalize(),
            Decimal::new(250_000, 4).normalize()
        );
        target.close().await;

        let _ = std::fs::remove_file(&source_path);
        let wal = source_path.with_extension("db-wal");
        let shm = source_path.with_extension("db-shm");
        let _ = std::fs::remove_file(wal);
        let _ = std::fs::remove_file(shm);
    }
}
