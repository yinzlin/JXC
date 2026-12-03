use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginResponse {
    pub user: CurrentUser,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CurrentUser {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub username: String,
    pub display_name: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PermissionsDto {
    pub manage_master_data: bool,
    pub manage_inventory: bool,
    pub manage_purchase: bool,
    pub manage_sales: bool,
}

impl CurrentUser {
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }

    pub fn can_manage_inventory(&self) -> bool {
        matches!(self.role.as_str(), "admin" | "warehouse")
    }

    pub fn can_manage_purchase(&self) -> bool {
        matches!(self.role.as_str(), "admin" | "purchaser")
    }

    pub fn can_manage_sales(&self) -> bool {
        matches!(self.role.as_str(), "admin" | "sales")
    }

    pub fn permissions(&self) -> PermissionsDto {
        PermissionsDto {
            manage_master_data: self.is_admin(),
            manage_inventory: self.can_manage_inventory(),
            manage_purchase: self.can_manage_purchase(),
            manage_sales: self.can_manage_sales(),
        }
    }
}
