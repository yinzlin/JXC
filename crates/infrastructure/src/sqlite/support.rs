use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, Utc};
use rust_decimal::Decimal;
use serde_json::Value;
use sqlx::{Row, sqlite::SqliteRow};
use uuid::Uuid;

use crate::error::InfraError;

pub fn timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn text(row: &SqliteRow, name: &str) -> Result<String, InfraError> {
    row.try_get(name).map_err(InfraError::from)
}

pub fn optional_text(row: &SqliteRow, name: &str) -> Result<Option<String>, InfraError> {
    row.try_get(name).map_err(InfraError::from)
}

pub fn integer(row: &SqliteRow, name: &str) -> Result<i64, InfraError> {
    row.try_get(name).map_err(InfraError::from)
}

pub fn optional_integer(row: &SqliteRow, name: &str) -> Result<Option<i64>, InfraError> {
    row.try_get(name).map_err(InfraError::from)
}

pub fn boolean(row: &SqliteRow, name: &str) -> Result<bool, InfraError> {
    Ok(integer(row, name)? != 0)
}

pub fn uuid(row: &SqliteRow, name: &str) -> Result<Uuid, InfraError> {
    Uuid::parse_str(&text(row, name)?)
        .map_err(|error| InfraError::message(format!("无效 UUID 字段 {name}: {error}")))
}

pub fn optional_uuid(row: &SqliteRow, name: &str) -> Result<Option<Uuid>, InfraError> {
    optional_text(row, name)?
        .map(|value| {
            Uuid::parse_str(&value)
                .map_err(|error| InfraError::message(format!("无效 UUID 字段 {name}: {error}")))
        })
        .transpose()
}

pub fn datetime(row: &SqliteRow, name: &str) -> Result<DateTime<Utc>, InfraError> {
    parse_datetime(&text(row, name)?)
        .map_err(|error| InfraError::message(format!("无效时间字段 {name}: {error}")))
}

pub fn optional_datetime(row: &SqliteRow, name: &str) -> Result<Option<DateTime<Utc>>, InfraError> {
    optional_text(row, name)?
        .map(|value| {
            parse_datetime(&value)
                .map_err(|error| InfraError::message(format!("无效时间字段 {name}: {error}")))
        })
        .transpose()
}

pub fn optional_date(row: &SqliteRow, name: &str) -> Result<Option<NaiveDate>, InfraError> {
    optional_text(row, name)?
        .map(|value| {
            NaiveDate::parse_from_str(&value, "%Y-%m-%d")
                .map_err(|error| InfraError::message(format!("无效日期字段 {name}: {error}")))
        })
        .transpose()
}

pub fn decimal(row: &SqliteRow, name: &str) -> Result<Decimal, InfraError> {
    text(row, name)?
        .parse::<Decimal>()
        .map_err(|error| InfraError::message(format!("无效定点数字段 {name}: {error}")))
}

pub fn optional_decimal(row: &SqliteRow, name: &str) -> Result<Option<Decimal>, InfraError> {
    optional_text(row, name)?
        .map(|value| {
            value
                .parse::<Decimal>()
                .map_err(|error| InfraError::message(format!("无效定点数字段 {name}: {error}")))
        })
        .transpose()
}

pub fn json(row: &SqliteRow, name: &str) -> Result<Value, InfraError> {
    serde_json::from_str(&text(row, name)?)
        .map_err(|error| InfraError::message(format!("无效 JSON 字段 {name}: {error}")))
}

pub fn parse_datetime(value: &str) -> Result<DateTime<Utc>, String> {
    if let Ok(value) = DateTime::parse_from_rfc3339(value) {
        return Ok(value.with_timezone(&Utc));
    }
    NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S")
        .map(|value| value.and_utc())
        .map_err(|error| error.to_string())
}
