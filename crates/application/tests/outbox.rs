use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use jxc_application::{
    AppError, DefaultDocumentNumberGenerator, DocumentNumberGenerator, DomainEventHandler,
    OutboxDispatcher, OutboxMessage, OutboxRepository, pagination, require_admin,
};
use jxc_domain::{DomainEvent, ProductId, Role, TenantId, WarehouseId};

#[test]
fn pagination_is_bounded_and_rejects_negative_offsets() {
    assert_eq!(pagination(None, None).unwrap().limit, 50);
    assert_eq!(pagination(Some(200), Some(0)).unwrap().limit, 200);
    assert!(pagination(Some(0), Some(0)).is_err());
    assert!(pagination(Some(201), Some(0)).is_err());
    assert!(pagination(Some(20), Some(-1)).is_err());
}

#[test]
fn rbac_only_allows_admin_for_master_data_writes() {
    assert!(require_admin(Role::Admin).is_ok());
    assert!(matches!(
        require_admin(Role::Warehouse),
        Err(AppError::Forbidden)
    ));
    assert!(matches!(
        require_admin(Role::Sales),
        Err(AppError::Forbidden)
    ));
    assert!(matches!(
        require_admin(Role::Purchaser),
        Err(AppError::Forbidden)
    ));
}

#[test]
fn document_numbers_are_unique_and_tenant_scoped() {
    let generator = DefaultDocumentNumberGenerator;
    let tenant = TenantId::new();
    let first = generator.next_purchase(tenant);
    let second = generator.next_purchase(tenant);
    assert!(first.starts_with("PO-"));
    assert!(first.contains(&tenant.to_string()[..8]));
    assert_ne!(first, second);
    assert!(generator.next_sales(tenant).starts_with("SO-"));
}

#[derive(Clone, Default)]
struct FakeRepository {
    messages: Arc<Mutex<Vec<OutboxMessage>>>,
    processed: Arc<Mutex<Vec<String>>>,
    failed: Arc<Mutex<Vec<(String, String)>>>,
}

#[async_trait]
impl OutboxRepository for FakeRepository {
    async fn fetch_pending(&self, limit: i64) -> Result<Vec<OutboxMessage>, AppError> {
        let messages = self.messages.lock().unwrap();
        Ok(messages.iter().take(limit as usize).cloned().collect())
    }

    async fn mark_processed(&self, id: &str) -> Result<(), AppError> {
        self.processed.lock().unwrap().push(id.to_owned());
        self.messages
            .lock()
            .unwrap()
            .retain(|message| message.id != id);
        Ok(())
    }

    async fn mark_failed(&self, id: &str, error: &str) -> Result<(), AppError> {
        self.failed
            .lock()
            .unwrap()
            .push((id.to_owned(), error.to_owned()));
        self.messages
            .lock()
            .unwrap()
            .retain(|message| message.id != id);
        Ok(())
    }
}

struct RecordingHandler {
    deliveries: Arc<Mutex<Vec<String>>>,
    fail: bool,
}

#[async_trait]
impl DomainEventHandler for RecordingHandler {
    fn supports(&self, event_name: &str) -> bool {
        event_name == "stock.adjusted"
    }

    async fn handle(&self, _event: &DomainEvent, event_id: &str) -> Result<(), AppError> {
        self.deliveries.lock().unwrap().push(event_id.to_owned());
        if self.fail {
            Err(AppError::infrastructure("handler unavailable"))
        } else {
            Ok(())
        }
    }
}

fn event() -> DomainEvent {
    DomainEvent::StockAdjusted {
        tenant_id: TenantId::new(),
        warehouse_id: WarehouseId::new(),
        product_id: ProductId::new(),
        quantity: "1".into(),
        occurred_at: chrono::Utc::now(),
    }
}

#[tokio::test]
async fn outbox_dispatcher_delivers_stable_event_id_and_marks_processed() {
    let repository = FakeRepository::default();
    let event = event();
    repository.messages.lock().unwrap().push(OutboxMessage {
        id: "event-1".into(),
        event_name: event.event_name().into(),
        payload: serde_json::to_string(&event).unwrap(),
        attempts: 0,
    });
    let deliveries = Arc::new(Mutex::new(Vec::new()));
    let dispatcher = OutboxDispatcher::new(
        repository.clone(),
        vec![Arc::new(RecordingHandler {
            deliveries: deliveries.clone(),
            fail: false,
        })],
    );

    assert_eq!(dispatcher.dispatch_once().await.unwrap(), 1);
    assert_eq!(&*deliveries.lock().unwrap(), &["event-1".to_owned()]);
    assert_eq!(
        &*repository.processed.lock().unwrap(),
        &["event-1".to_owned()]
    );
}

#[tokio::test]
async fn outbox_dispatcher_records_handler_and_payload_failures() {
    let repository = FakeRepository::default();
    let event = event();
    repository.messages.lock().unwrap().extend([
        OutboxMessage {
            id: "event-1".into(),
            event_name: event.event_name().into(),
            payload: serde_json::to_string(&event).unwrap(),
            attempts: 0,
        },
        OutboxMessage {
            id: "event-2".into(),
            event_name: event.event_name().into(),
            payload: "{invalid".into(),
            attempts: 0,
        },
    ]);
    let dispatcher = OutboxDispatcher::new(
        repository.clone(),
        vec![Arc::new(RecordingHandler {
            deliveries: Arc::new(Mutex::new(Vec::new())),
            fail: true,
        })],
    );

    assert_eq!(dispatcher.dispatch_once().await.unwrap(), 0);
    let failed = repository.failed.lock().unwrap();
    assert_eq!(failed.len(), 2);
    assert_eq!(failed[0].0, "event-1");
    assert_eq!(failed[1].0, "event-2");
}
