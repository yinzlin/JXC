use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{SessionId, TenantId, UserId};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Admin,
    Warehouse,
    Sales,
    Purchaser,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Warehouse => "warehouse",
            Self::Sales => "sales",
            Self::Purchaser => "purchaser",
        }
    }

    pub fn can_manage_inventory(self) -> bool {
        matches!(self, Self::Admin | Self::Warehouse)
    }

    pub fn can_manage_purchase(self) -> bool {
        matches!(self, Self::Admin | Self::Purchaser)
    }

    pub fn can_manage_sales(self) -> bool {
        matches!(self, Self::Admin | Self::Sales)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct User {
    pub id: UserId,
    pub tenant_id: TenantId,
    pub username: String,
    pub password_hash: String,
    pub display_name: String,
    pub role: Role,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub id: SessionId,
    pub user_id: UserId,
    pub token_hash: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuthenticatedUser {
    pub user: User,
    pub session_id: SessionId,
}
