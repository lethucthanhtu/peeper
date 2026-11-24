//! Wire data models for the Imou Open Platform HTTP API.

use serde::{Deserialize, Serialize};

/// System envelope header required on every Imou Open Platform request.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemHeader {
    pub ver: String,
    pub app_id: String,
    pub time: i64,
    pub nonce: String,
    pub sign: String,
}

/// Outgoing request envelope.
#[derive(Debug, Clone, Serialize)]
pub struct ApiRequest<T: Serialize> {
    pub system: SystemHeader,
    pub params: T,
    pub id: String,
}

/// Incoming response envelope.
#[derive(Debug, Clone, Deserialize)]
#[serde(bound = "T: serde::Deserialize<'de>")]
pub struct ApiResponse<T> {
    pub result: ApiResult<T>,
    #[serde(default)]
    pub id: Option<String>,
}

/// Result field inside an Imou API response.
#[derive(Debug, Clone, Deserialize)]
#[serde(bound = "T: serde::Deserialize<'de>")]
pub struct ApiResult<T> {
    pub code: String,
    #[serde(default)]
    pub msg: String,
    #[serde(default)]
    pub data: Option<T>,
}

/// Data payload of `/openapi/accessToken`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenData {
    pub access_token: String,
    #[serde(default)]
    pub expire_time: Option<i64>,
    #[serde(default)]
    pub current_domain: Option<String>,
}

/// Data payload of `/openapi/listDeviceDetailsByPage`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceListData {
    #[serde(default)]
    pub count: Option<i64>,
    #[serde(default)]
    pub device_list: Vec<ImouDeviceItem>,
}

/// One device item in the device list.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImouDeviceItem {
    pub device_id: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub device_model: Option<String>,
    #[serde(default)]
    pub device_version: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub device_ability: Option<String>,
    #[serde(default)]
    pub channels: Vec<ImouChannelItem>,
}

/// One channel of a device.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImouChannelItem {
    pub channel_id: String,
    #[serde(default)]
    pub channel_name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub channel_ability: Option<String>,
}

/// Data payload of `/openapi/getCollection`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CollectionData {
    #[serde(default)]
    pub collections: Vec<ImouCollectionItem>,
}

/// One Collection Point (preset).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImouCollectionItem {
    pub id: u32,
    #[serde(default)]
    pub name: String,
}

/// Data payload of `/openapi/getAlarmMessage` or alarm query.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AlarmListData {
    #[serde(default)]
    pub alarms: Vec<ImouAlarmItem>,
}

/// One alarm event from the cloud.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImouAlarmItem {
    pub alarm_id: String,
    pub device_id: String,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub alarm_type: String,
    #[serde(default)]
    pub time: i64,
    #[serde(default)]
    pub pic_url: Option<String>,
}

/// Data payload for camera status queries.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraStatusData {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub enable: Option<bool>,
}
