pub mod error;
pub mod mapping;
pub mod password;

#[cfg(feature = "postgres")]
pub mod bundle;
#[cfg(feature = "postgres")]
pub mod outbox;
#[cfg(feature = "postgres")]
pub mod postgres;
#[cfg(feature = "redis")]
pub mod rate_limit;
#[cfg(feature = "postgres")]
pub mod repositories;
#[cfg(feature = "sqlite")]
pub mod sqlite;
#[cfg(feature = "postgres")]
pub mod write;

#[cfg(feature = "postgres")]
pub use bundle::PgRepositories;
pub use error::InfraError;
#[cfg(feature = "postgres")]
pub use outbox::PgOutboxRepository;
pub use password::Argon2PasswordHasher;
#[cfg(feature = "postgres")]
pub use postgres::{PgAdminBootstrap, PgDatabase, PgMigrator};
#[cfg(feature = "redis")]
pub use rate_limit::RedisRateLimitStore;
#[cfg(feature = "sqlite")]
pub use sqlite::{
    SqliteAdminBootstrap, SqliteDatabase, SqliteInventoryWriter, SqliteMasterDataWriter,
    SqliteMigrator, SqliteOutboxRepository, SqlitePurchaseOrderWriter, SqliteRepositories,
    SqliteSalesOrderWriter,
};
#[cfg(feature = "postgres")]
pub use write::{PgInventoryWriter, PgMasterDataWriter, PgPurchaseOrderWriter, PgSalesOrderWriter};
