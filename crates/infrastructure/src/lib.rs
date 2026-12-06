pub mod error;
pub mod mapping;
pub mod password;

#[cfg(feature = "postgres")]
pub mod bundle;
#[cfg(feature = "postgres")]
pub mod foundation_write;
#[cfg(feature = "postgres")]
pub mod opening_write;
#[cfg(feature = "postgres")]
pub mod outbox;
#[cfg(feature = "postgres")]
pub mod postgres;
#[cfg(feature = "postgres")]
pub mod price_strategy_pg;
#[cfg(feature = "redis")]
pub mod rate_limit;
#[cfg(feature = "postgres")]
pub mod repositories;
#[cfg(feature = "postgres")]
pub mod scale_pg;
#[cfg(feature = "sqlite")]
pub mod scale_sqlite;
pub mod sku;
#[cfg(feature = "sqlite")]
pub mod sqlite;
#[cfg(feature = "postgres")]
pub mod write;

#[cfg(feature = "postgres")]
pub use bundle::PgRepositories;
pub use error::InfraError;
#[cfg(feature = "postgres")]
pub use foundation_write::PgFoundationWriter;
#[cfg(feature = "postgres")]
pub use opening_write::PgOpeningWriter;
#[cfg(feature = "postgres")]
pub use outbox::PgOutboxRepository;
pub use password::Argon2PasswordHasher;
#[cfg(feature = "postgres")]
pub use postgres::{PgAdminBootstrap, PgDatabase, PgMigrator};
#[cfg(feature = "postgres")]
pub use price_strategy_pg::{PgPriceStrategyRepository, PgPriceStrategyWriter};
#[cfg(feature = "redis")]
pub use rate_limit::RedisRateLimitStore;
#[cfg(feature = "postgres")]
pub use scale_pg::PgScaleStore;
#[cfg(feature = "sqlite")]
pub use scale_sqlite::SqliteScaleStore;
#[cfg(feature = "postgres")]
pub use sku::PgSkuGenerator;
#[cfg(feature = "sqlite")]
pub use sku::SqliteSkuGenerator;
#[cfg(feature = "sqlite")]
pub use sqlite::{
    SqliteAdminBootstrap, SqliteCatalogWriter, SqliteDatabase, SqliteFoundationWriter,
    SqliteInventoryWriter, SqliteMasterDataWriter, SqliteMigrator, SqliteOpeningRepository,
    SqliteOpeningWriter, SqliteOutboxRepository, SqlitePriceStrategyRepository,
    SqlitePriceStrategyWriter, SqlitePurchaseOrderWriter, SqliteRepositories, SqliteSalesOrderWriter,
};
#[cfg(feature = "postgres")]
pub use write::{
    PgCatalogWriter, PgInventoryWriter, PgMasterDataWriter, PgPurchaseOrderWriter,
    PgSalesOrderWriter,
};
