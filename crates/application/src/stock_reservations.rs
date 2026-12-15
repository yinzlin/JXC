use std::collections::BTreeSet;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use jxc_contracts::{StockReservationDto, StockReservationEventDto};
use jxc_domain::{
    Qty4, SkuId, StockReservation, StockReservationId, TenantId, WarehouseId,
    WarehouseScopeRepository,
};
use std::sync::Arc;

use crate::{ActorContext, AppError};

#[derive(Debug, Clone)]
pub struct ReserveStock {
    pub tenant_id: TenantId,
    pub warehouse_id: WarehouseId,
    pub sku_id: SkuId,
    pub batch_no: String,
    pub quantity: Qty4,
    pub source_type: String,
    pub source_id: String,
    pub request_key: String,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct ChangeReservation {
    pub tenant_id: TenantId,
    pub reservation_id: StockReservationId,
    /// `None` means the currently remaining quantity.
    pub quantity: Option<Qty4>,
    pub request_key: String,
    pub occurred_at: DateTime<Utc>,
}

#[async_trait]
pub trait StockReservationRepository: Send + Sync {
    async fn reserve(&self, command: &ReserveStock) -> Result<StockReservation, AppError>;
    async fn release(&self, command: &ChangeReservation) -> Result<StockReservation, AppError>;
    async fn consume(&self, command: &ChangeReservation) -> Result<StockReservation, AppError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: StockReservationId,
    ) -> Result<Option<StockReservation>, AppError>;
    #[allow(clippy::too_many_arguments)]
    async fn list(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        warehouse_id: Option<WarehouseId>,
        sku_id: Option<SkuId>,
        active_only: bool,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockReservation>, AppError>;
    async fn list_events(
        &self,
        tenant_id: TenantId,
        reservation_id: StockReservationId,
    ) -> Result<Vec<StockReservationEventDto>, AppError>;
}

pub struct StockReservationService {
    repository: Arc<dyn StockReservationRepository>,
    scopes: Arc<dyn WarehouseScopeRepository>,
}

impl StockReservationService {
    pub fn new(
        repository: Arc<dyn StockReservationRepository>,
        scopes: Arc<dyn WarehouseScopeRepository>,
    ) -> Self {
        Self { repository, scopes }
    }

    async fn require_write(
        &self,
        actor: &ActorContext,
        warehouse_id: WarehouseId,
    ) -> Result<(), AppError> {
        let access = self
            .scopes
            .effective_access(actor.tenant_id, actor.user_id, actor.role)
            .await?;
        if access
            .iter()
            .any(|item| item.warehouse_id == warehouse_id && item.can_write)
        {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    async fn require_read(
        &self,
        actor: &ActorContext,
        warehouse_id: WarehouseId,
    ) -> Result<(), AppError> {
        let access = self
            .scopes
            .effective_access(actor.tenant_id, actor.user_id, actor.role)
            .await?;
        if access
            .iter()
            .any(|item| item.warehouse_id == warehouse_id && item.effective_read())
        {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    fn validate_key(key: &str) -> Result<(), AppError> {
        if !(8..=128).contains(&key.chars().count()) {
            return Err(AppError::validation("幂等键长度必须为 8-128 个字符"));
        }
        Ok(())
    }

    pub async fn reserve(
        &self,
        actor: ActorContext,
        command: ReserveStock,
    ) -> Result<StockReservationDto, AppError> {
        Self::validate_key(&command.request_key)?;
        self.require_write(&actor, command.warehouse_id).await?;
        let reservation = self.repository.reserve(&command).await?;
        Ok(reservation_dto(&reservation))
    }

    async fn change(
        &self,
        actor: ActorContext,
        command: ChangeReservation,
        consume: bool,
    ) -> Result<StockReservationDto, AppError> {
        Self::validate_key(&command.request_key)?;
        let existing = self
            .repository
            .find(actor.tenant_id, command.reservation_id)
            .await?
            .ok_or_else(|| AppError::not_found("库存预占记录不存在"))?;
        self.require_write(&actor, existing.warehouse_id).await?;
        let reservation = if consume {
            self.repository.consume(&command).await?
        } else {
            self.repository.release(&command).await?
        };
        Ok(reservation_dto(&reservation))
    }

    pub async fn release(
        &self,
        actor: ActorContext,
        command: ChangeReservation,
    ) -> Result<StockReservationDto, AppError> {
        self.change(actor, command, false).await
    }

    pub async fn consume(
        &self,
        actor: ActorContext,
        command: ChangeReservation,
    ) -> Result<StockReservationDto, AppError> {
        self.change(actor, command, true).await
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        id: StockReservationId,
    ) -> Result<StockReservationDto, AppError> {
        let reservation = self
            .repository
            .find(actor.tenant_id, id)
            .await?
            .ok_or_else(|| AppError::not_found("库存预占记录不存在"))?;
        self.require_read(&actor, reservation.warehouse_id).await?;
        Ok(reservation_dto(&reservation))
    }

    pub async fn events(
        &self,
        actor: ActorContext,
        id: StockReservationId,
    ) -> Result<Vec<StockReservationEventDto>, AppError> {
        self.get(actor, id).await?;
        self.repository.list_events(actor.tenant_id, id).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn list(
        &self,
        actor: ActorContext,
        warehouse_id: Option<WarehouseId>,
        sku_id: Option<SkuId>,
        active_only: bool,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockReservationDto>, AppError> {
        let access = self
            .scopes
            .effective_access(actor.tenant_id, actor.user_id, actor.role)
            .await?;
        let readable: BTreeSet<_> = access
            .into_iter()
            .filter(|item| item.effective_read())
            .map(|item| item.warehouse_id)
            .collect();
        if let Some(warehouse_id) = warehouse_id
            && !readable.contains(&warehouse_id)
        {
            return Err(AppError::Forbidden);
        }
        if readable.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .repository
            .list(
                actor.tenant_id,
                Some(&readable),
                warehouse_id,
                sku_id,
                active_only,
                limit.clamp(1, 200),
                offset.max(0),
            )
            .await?
            .iter()
            .map(reservation_dto)
            .collect())
    }
}

pub fn reservation_dto(reservation: &StockReservation) -> StockReservationDto {
    StockReservationDto {
        id: reservation.id.as_uuid(),
        stock_id: reservation.stock_id.as_uuid(),
        warehouse_id: reservation.warehouse_id.as_uuid(),
        sku_id: reservation.sku_id.as_uuid(),
        batch_no: reservation.batch_no.clone(),
        source_type: reservation.source_type.clone(),
        source_id: reservation.source_id.clone(),
        quantity: reservation.quantity.to_string(),
        remaining_quantity: reservation.remaining.to_string(),
        status: reservation.status.as_str().into(),
        created_at: reservation.created_at,
        updated_at: reservation.updated_at,
    }
}
