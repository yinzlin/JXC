//! 领域服务（Domain Service）——承载无法归属到单一实体的业务规则。
//!
//! 这些 trait 只描述「做什么」，不关心「怎么做」；
//! 具体实现放在 infrastructure 层。

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::{DomainError, TenantId};

/// SKU 序列当前状态（供 admin 界面展示、用尽预警）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SkuSequenceStatus {
    /// 下一个待分配的数字（未 lazy-init 则为 None）。
    pub next_no: Option<i32>,
    /// 剩余可用号段数量：max(0, 99999999 - next_no + 1)。
    pub remaining: i32,
    /// 是否已到上限，后续分配都会失败。
    pub exhausted: bool,
    /// 是否进入预警区间（剩余 ≤ 10000）。
    pub warning: bool,
}

impl SkuSequenceStatus {
    pub fn fresh(next_no: Option<i32>) -> Self {
        let remaining = match next_no {
            Some(n) if n > 99_999_999 => 0,
            Some(n) => (99_999_999 - n + 1).max(0),
            None => 90_000_000, // 还没 lazy-init，有完整可用区间
        };
        Self {
            next_no,
            remaining,
            exhausted: remaining == 0,
            warning: remaining <= 10_000 && remaining > 0,
        }
    }
}

/// 租户内SKU流水序列生成器。
///
/// 规则（由领域层强制）：
/// - 8 位纯数字字符串，首位非 0（范围 10000000..=99999999）
/// - 序列按租户独立，租户A的 `10000001` 与租户B的 `10000001` 互不干扰
/// - 序列永不回收（已分配的SKU即便商品停用也保留）
///
/// 实现责任（由基础设施层保证）：
/// - 并发安全：同一租户的并发请求不能拿到相同序号
/// - 持久化：服务重启后序列继续
#[async_trait]
pub trait SkuGenerator: Send + Sync {
    /// 为指定租户返回下一个SKU字符串。
    ///
    /// 领域层不要求任何具体持久化策略；
    /// 基础设施层可以选行锁（PG `FOR UPDATE` / SQLite `BEGIN IMMEDIATE`）、
    /// 乐观锁、或外部序列服务。
    async fn next(&self, tenant_id: TenantId) -> Result<String, DomainError>;

    /// 查询当前租户的序列状态（用于监控、预警）。
    /// 不推进序列，只读操作。
    async fn status(&self, tenant_id: TenantId) -> Result<SkuSequenceStatus, DomainError>;
}

/// PR1 / 测试期的占位实现：始终返回固定的 `10000000`。
///
/// - 在应用层构造函数里默认注入它，保证「管道先搭好、生产替换用真实现」。
/// - 单元测试里可用它避免依赖数据库序列表。
#[derive(Debug, Clone, Default)]
pub struct StubSkuGenerator;

#[async_trait]
impl SkuGenerator for StubSkuGenerator {
    async fn next(&self, _tenant_id: TenantId) -> Result<String, DomainError> {
        Ok("10000000".to_string())
    }

    async fn status(&self, _tenant_id: TenantId) -> Result<SkuSequenceStatus, DomainError> {
        Ok(SkuSequenceStatus::fresh(Some(10_000_000)))
    }
}
