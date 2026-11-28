use async_trait::async_trait;

use jxc_application::{AppError, DomainEventHandler};
use jxc_domain::DomainEvent;

/// 示例行业扩展：通过领域事件附加行业侧处理，不直接修改核心库存表。
#[derive(Debug, Default)]
pub struct SalesShippedTracingHandler;

#[async_trait]
impl DomainEventHandler for SalesShippedTracingHandler {
    fn supports(&self, event_name: &str) -> bool {
        event_name == "sales.shipped"
    }

    async fn handle(&self, event: &DomainEvent, event_id: &str) -> Result<(), AppError> {
        if let DomainEvent::SalesShipped {
            tenant_id,
            order_id,
            lines,
            ..
        } = event
        {
            tracing::info!(
                tenant_id = %tenant_id,
                order_id = %order_id,
                line_count = lines.len(),
                event_id = %event_id,
                "sample industry extension handled sales.shipped"
            );
        }
        Ok(())
    }
}
