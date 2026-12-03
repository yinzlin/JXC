//! PostgreSQL 价格策略仓储/写入端口占位实现
//! 当前 SQLite 为开发默认数据库，PG 路径返回未实现错误

use async_trait::async_trait;

use jxc_application::{AppError, PriceStrategyWritePort};
use jxc_domain::*;

pub struct PgPriceStrategyRepository;

#[async_trait]
impl PriceStrategyRepository for PgPriceStrategyRepository {
    async fn create(&self, _strategy: &PriceStrategy) -> Result<(), DomainError> {
        Err(DomainError::infrastructure("PG 价格策略仓储暂未实现"))
    }
    async fn update(&self, _strategy: &PriceStrategy) -> Result<(), DomainError> {
        Err(DomainError::infrastructure("PG 价格策略仓储暂未实现"))
    }
    async fn delete(&self, _tenant_id: TenantId, _id: PriceStrategyId) -> Result<(), DomainError> {
        Err(DomainError::infrastructure("PG 价格策略仓储暂未实现"))
    }
    async fn find(&self, _tenant_id: TenantId, _id: PriceStrategyId) -> Result<Option<PriceStrategy>, DomainError> {
        Err(DomainError::infrastructure("PG 价格策略仓储暂未实现"))
    }
    async fn list(
        &self,
        _tenant_id: TenantId,
        _kind: Option<PriceStrategyKind>,
        _product_id: Option<ProductId>,
        _partner_id: Option<PartnerId>,
        _pagination: Pagination,
    ) -> Result<Page<PriceStrategy>, DomainError> {
        Err(DomainError::infrastructure("PG 价格策略仓储暂未实现"))
    }
}

pub struct PgPriceStrategyWriter;

#[async_trait]
impl PriceStrategyWritePort for PgPriceStrategyWriter {
    async fn create_strategy(&self, _strategy: &PriceStrategy, _key: &str) -> Result<(), AppError> {
        Err(AppError::Domain(DomainError::infrastructure("PG 价格策略写入端口暂未实现")))
    }
    async fn update_strategy(&self, _strategy: &PriceStrategy, _key: &str) -> Result<(), AppError> {
        Err(AppError::Domain(DomainError::infrastructure("PG 价格策略写入端口暂未实现")))
    }
    async fn delete_strategy(&self, _tenant_id: TenantId, _id: PriceStrategyId, _key: &str) -> Result<(), AppError> {
        Err(AppError::Domain(DomainError::infrastructure("PG 价格策略写入端口暂未实现")))
    }
}
