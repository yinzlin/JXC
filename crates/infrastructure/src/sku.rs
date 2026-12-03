//! PR2: 生产级 SKU 序列生成器。
//!
//! 两个 feature-gated 的实现，各自遵循同一套领域规则：
//! - 8 位纯数字，范围 10000000..=99999999，首非 0
//! - 租户独立、序列永不回收
//! - 并发安全：PG 行锁 (`FOR UPDATE`)、SQLite 数据库级写锁 (`BEGIN IMMEDIATE`)
//! - 首次分配时 lazy-init：从 `products.sku` 扫描 MAX（只认纯数字串），避免和历史手工编码冲突

use jxc_domain::{DomainError, SkuGenerator, SkuSequenceStatus, TenantId};

// ---------------------------------------------------------------------------
// 共用常量
// ---------------------------------------------------------------------------

const SKU_MIN: i32 = 10_000_000;
const SKU_MAX: i32 = 99_999_999;

/// 计算某租户的 SKU 起始值：取 products 表里最大的纯数字 sku + 1；
/// 无记录则返回 SKU_MIN。`None` 表示还没有任何商品。
fn init_next_no(max_numeric_sku: Option<i32>) -> i32 {
    match max_numeric_sku {
        Some(n) if n >= SKU_MAX => SKU_MAX, // 边缘保护：只可能在已近用尽时触发
        Some(n) => (n + 1).max(SKU_MIN),
        None => SKU_MIN,
    }
}

// ---------------------------------------------------------------------------
// PostgreSQL 实现（行锁 + 序列化失败重试）
// ---------------------------------------------------------------------------

#[cfg(feature = "postgres")]
#[derive(Clone)]
pub struct PgSkuGenerator {
    pool: sqlx::PgPool,
}

#[cfg(feature = "postgres")]
impl PgSkuGenerator {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[cfg(feature = "postgres")]
#[async_trait::async_trait]
impl SkuGenerator for PgSkuGenerator {
    async fn next(&self, tenant_id: TenantId) -> Result<String, DomainError> {
        // 最多 3 次重试序列化失败（Postgres 错误码 40001），指数退避
        let mut attempt = 0u32;
        loop {
            let result = self.next_once(tenant_id).await;
            match result {
                Ok(sku) => return Ok(sku),
                Err(ref e) if is_pg_serialization_error(e) && attempt < 2 => {
                    attempt += 1;
                    let backoff_ms = 100u64 * (1 << attempt); // 200ms, 400ms
                    tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
    }

    async fn status(&self, tenant_id: TenantId) -> Result<SkuSequenceStatus, DomainError> {
        let next_no: Option<(i32,)> =
            sqlx::query_as("SELECT next_no FROM tenant_sku_seq WHERE tenant_id = $1")
                .bind(tenant_id.as_uuid())
                .fetch_optional(&self.pool)
                .await
                .map_err(|e| DomainError::infrastructure(format!("SKU序列状态查询失败: {e}")))?;
        Ok(SkuSequenceStatus::fresh(next_no.map(|(n,)| n)))
    }
}

#[cfg(feature = "postgres")]
impl PgSkuGenerator {
    async fn next_once(&self, tenant_id: TenantId) -> Result<String, DomainError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| DomainError::infrastructure(format!("SKU事务启动失败: {e}")))?;

        // 1) 尝试锁住租户序列行
        let existing: Option<(i32,)> =
            sqlx::query_as("SELECT next_no FROM tenant_sku_seq WHERE tenant_id = $1 FOR UPDATE")
                .bind(tenant_id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| DomainError::infrastructure(format!("SKU序列读取失败: {e}")))?;

        let next_no = if let Some((n,)) = existing {
            n
        } else {
            // 2) 首次：从 products 扫描最大纯数字 SKU 来决定起点
            let max_numeric: Option<i32> = sqlx::query_scalar(
                "SELECT MAX(CAST(sku AS INTEGER)) FROM products \
                 WHERE tenant_id = $1 AND sku ~ '^[0-9]+$'",
            )
            .bind(tenant_id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| DomainError::infrastructure(format!("SKU历史扫描失败: {e}")))?;

            let init = init_next_no(max_numeric);
            sqlx::query(
                "INSERT INTO tenant_sku_seq(tenant_id, next_no, updated_at) \
                 VALUES ($1, $2, NOW()) \
                 ON CONFLICT (tenant_id) DO UPDATE SET next_no = EXCLUDED.next_no",
            )
            .bind(tenant_id.as_uuid())
            .bind(init)
            .execute(&mut *tx)
            .await
            .map_err(|e| DomainError::infrastructure(format!("SKU序列初始化失败: {e}")))?;
            init
        };

        // 3) 用尽校验
        if next_no > SKU_MAX {
            return Err(DomainError::validation("SKU号段已用尽"));
        }

        // 4) 推进序列
        let next_next = next_no + 1;
        sqlx::query(
            "UPDATE tenant_sku_seq SET next_no = $1, updated_at = NOW() \
             WHERE tenant_id = $2",
        )
        .bind(next_next)
        .bind(tenant_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(|e| DomainError::infrastructure(format!("SKU序列推进失败: {e}")))?;

        tx.commit()
            .await
            .map_err(|e| DomainError::infrastructure(format!("SKU事务提交失败: {e}")))?;

        Ok(format!("{next_no:08}"))
    }
}

#[cfg(feature = "postgres")]
fn is_pg_serialization_error(err: &DomainError) -> bool {
    // DomainError::infrastructure 内部持有原始 PG 错误文本里的 "40001"
    let msg = err.to_string();
    msg.contains("40001") || msg.contains("serialization failure")
}

// ---------------------------------------------------------------------------
// SQLite 实现（数据库级 IMMEDIATE 写锁）
// ---------------------------------------------------------------------------

#[cfg(feature = "sqlite")]
#[derive(Clone)]
pub struct SqliteSkuGenerator {
    pool: sqlx::SqlitePool,
}

#[cfg(feature = "sqlite")]
impl SqliteSkuGenerator {
    pub fn new(pool: sqlx::SqlitePool) -> Self {
        Self { pool }
    }
}

#[cfg(feature = "sqlite")]
#[async_trait::async_trait]
impl SkuGenerator for SqliteSkuGenerator {
    async fn next(&self, tenant_id: TenantId) -> Result<String, DomainError> {
        // SQLite 的 BEGIN IMMEDIATE 直接阻断并发写，不需要像 PG 那样重试；
        // busy_timeout 已在 pool 层配置（10s）。
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|e| DomainError::infrastructure(format!("SKU事务启动失败: {e}")))?;

        // 1) 读序列行
        let existing: Option<(i32,)> =
            sqlx::query_as("SELECT next_no FROM tenant_sku_seq WHERE tenant_id = $1")
                .bind(tenant_id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| DomainError::infrastructure(format!("SKU序列读取失败: {e}")))?;

        let next_no = if let Some((n,)) = existing {
            n
        } else {
            // 2) 首次：GLOB 过滤纯数字串（SQLite 无内置 REGEXP）
            let max_numeric: Option<i32> = sqlx::query_scalar(
                "SELECT MAX(CAST(sku AS INTEGER)) FROM products \
                 WHERE tenant_id = $1 AND sku GLOB '[0-9]*'",
            )
            .bind(tenant_id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| DomainError::infrastructure(format!("SKU历史扫描失败: {e}")))?;

            let init = init_next_no(max_numeric);
            sqlx::query(
                "INSERT INTO tenant_sku_seq(tenant_id, next_no, updated_at) \
                 VALUES ($1, $2, CURRENT_TIMESTAMP)",
            )
            .bind(tenant_id.to_string())
            .bind(init)
            .execute(&mut *tx)
            .await
            .map_err(|e| DomainError::infrastructure(format!("SKU序列初始化失败: {e}")))?;
            init
        };

        // 3) 用尽校验
        if next_no > SKU_MAX {
            return Err(DomainError::validation("SKU号段已用尽"));
        }

        // 4) 推进
        let next_next = next_no + 1;
        sqlx::query(
            "UPDATE tenant_sku_seq SET next_no = $1, updated_at = CURRENT_TIMESTAMP \
             WHERE tenant_id = $2",
        )
        .bind(next_next)
        .bind(tenant_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| DomainError::infrastructure(format!("SKU序列推进失败: {e}")))?;

        tx.commit()
            .await
            .map_err(|e| DomainError::infrastructure(format!("SKU事务提交失败: {e}")))?;

        Ok(format!("{next_no:08}"))
    }

    async fn status(&self, tenant_id: TenantId) -> Result<SkuSequenceStatus, DomainError> {
        let next_no: Option<(i32,)> =
            sqlx::query_as("SELECT next_no FROM tenant_sku_seq WHERE tenant_id = $1")
                .bind(tenant_id.to_string())
                .fetch_optional(&self.pool)
                .await
                .map_err(|e| DomainError::infrastructure(format!("SKU序列状态查询失败: {e}")))?;
        Ok(SkuSequenceStatus::fresh(next_no.map(|(n,)| n)))
    }
}
