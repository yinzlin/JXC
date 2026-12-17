use std::sync::Arc;

use jxc_contracts::{InitializeOpeningRequest, OpeningInitializationDto};
use jxc_domain::{OpeningBalanceLine, OpeningInitialization, OpeningRepository, OpeningStockLine};

use crate::{ActorContext, AppError, OpeningWritePort, require_admin};

pub struct OpeningService {
    repository: Arc<dyn OpeningRepository>,
    writer: Arc<dyn OpeningWritePort>,
}

impl OpeningService {
    pub fn new(repository: Arc<dyn OpeningRepository>, writer: Arc<dyn OpeningWritePort>) -> Self {
        Self { repository, writer }
    }

    pub async fn latest(
        &self,
        actor: ActorContext,
    ) -> Result<Option<OpeningInitializationDto>, AppError> {
        Ok(self
            .repository
            .latest(actor.tenant_id)
            .await?
            .map(Into::into))
    }

    pub async fn initialize(
        &self,
        actor: ActorContext,
        request: InitializeOpeningRequest,
        idempotency_key: &str,
    ) -> Result<OpeningInitializationDto, AppError> {
        require_admin(actor.role)?;
        let stock_lines = request
            .stock_lines
            .into_iter()
            .map(|line| {
                OpeningStockLine::new_with_dimensions(
                    line.warehouse_id.into(),
                    line.product_id.into(),
                    line.sku_id.map(Into::into),
                    line.batch_no.unwrap_or_default(),
                    line.expire_date,
                    line.quantity,
                    line.unit_cost,
                    line.note,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let balance_lines = request
            .balance_lines
            .into_iter()
            .map(|line| {
                OpeningBalanceLine::new(line.kind, line.partner_id.into(), line.amount, line.note)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let initialization = OpeningInitialization::new(
            actor.tenant_id,
            request.initialization_date,
            actor.user_id,
            request.note,
            stock_lines,
            balance_lines,
        )?;
        // 主数据引用、现有业务数据和一次性约束均在写端口的事务锁内复查。
        let saved = self
            .writer
            .initialize(&initialization, idempotency_key)
            .await?;
        Ok(saved.into())
    }
}
