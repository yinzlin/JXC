#![cfg(feature = "postgres")]

mod support;

use jxc_application::Migrator;
use jxc_infrastructure::PgMigrator;
use sqlx::PgPool;

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL 19 database"]
async fn pg19_partition_helpers_precreate_insert_and_detach() {
    let url = support::postgres_test_database_url("JXC_INFRA_TEST_DATABASE_URL");
    let pool = PgPool::connect(&url).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    PgMigrator(pool.clone()).migrate().await.unwrap();

    let version: String = sqlx::query_scalar("SHOW server_version_num")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(
        version.parse::<i32>().unwrap() >= 190000,
        "分区测试必须在 PG19+ 执行，当前 server_version_num={version}"
    );

    let guard_sql = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../migrations-v2/postgres/0060_pg19_partitions.sql"
    ))
    .unwrap();
    assert!(
        guard_sql.contains("server_version_num") && guard_sql.contains("190000"),
        "0060 迁移必须显式拒绝低版本 PostgreSQL"
    );

    let created: i32 = sqlx::query_scalar(
        "SELECT jxc_ensure_monthly_partitions('stock_flows_archive', DATE '2026-12-01', 3)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(created, 3);
    let repeated: i32 = sqlx::query_scalar(
        "SELECT jxc_ensure_monthly_partitions('stock_flows_archive', DATE '2026-12-01', 3)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(repeated, 3, "预建分区必须可重复执行");

    let attached: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pg_inherits inh \
         JOIN pg_class parent ON parent.oid=inh.inhparent \
         JOIN pg_class child ON child.oid=inh.inhrelid \
         JOIN pg_namespace ns ON ns.oid=parent.relnamespace \
         WHERE ns.nspname='public' AND parent.relname='stock_flows_archive'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(attached >= 3);

    let id = uuid::Uuid::now_v7();
    sqlx::query(
        "INSERT INTO stock_flows_archive \
         (id,tenant_id,warehouse_id,sku_id,batch_no,direction,qty,qty_after, \
          reference_type,reference_id,occurred_at) \
         VALUES ($1,$2,$3,$4,'B-PART','in',10,10,'test','partition-test',$5)",
    )
    .bind(id)
    .bind(uuid::Uuid::now_v7())
    .bind(uuid::Uuid::now_v7())
    .bind(uuid::Uuid::now_v7())
    .bind(chrono::DateTime::parse_from_rfc3339("2026-12-15T00:00:00Z").unwrap())
    .execute(&pool)
    .await
    .unwrap();
    let stored: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_flows_archive WHERE id=$1 AND reference_id='partition-test'",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, 1);

    let old_created: i32 = sqlx::query_scalar(
        "SELECT jxc_ensure_monthly_partitions('stock_flows_archive', DATE '2020-01-01', 1)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(old_created, 1);
    let detached: i32 = sqlx::query_scalar(
        "SELECT jxc_detach_expired_partitions('stock_flows_archive', DATE '2026-01-01')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(detached, 1, "过期分区应被安全卸载而不是删除");

    let maintenance: String =
        sqlx::query_scalar("SELECT jxc_run_partition_maintenance(2, 12)::text")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        maintenance.contains("\"required_pg_major\": 19"),
        "{maintenance}"
    );
    assert!(maintenance.contains("stock_flows_created"), "{maintenance}");
    assert!(
        maintenance.contains("stock_cost_flows_detached"),
        "{maintenance}"
    );

    pool.close().await;
}
