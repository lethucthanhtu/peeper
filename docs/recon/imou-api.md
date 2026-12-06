# Imou Open Platform Cloud API Reconnaissance

This document records the protocol details, endpoints, authentication mechanics, quota constraints, and capability mappings for the Imou Open Platform (`openapi.easy4ip.com`), implemented in `camdeck-bridge-imou`.

---

## 1. Authentication & Request Signing

Every HTTP request to the Imou Open Platform carries an envelope with a `system` header and a `params` object:

```json
{
  "system": {
    "ver": "1.0",
    "appId": "<appId>",
    "time": 1732500000,
    "nonce": "<uuid>",
    "sign": "<md5_hex>"
  },
  "params": { ... },
  "id": "<request_uuid>"
}
```

### Signature Calculation
The signature is computed over timestamp, nonce, and the developer's `appSecret`:
```text
sign = md5("time:<time>,nonce:<nonce>,appSecret:<appSecret>")
```
The resulting MD5 hash is formatted as lowercase 32-character hexadecimal.
- `time`: Unix timestamp in seconds (UTC). Must be within ±10 minutes of server time.
- `nonce`: Random string or UUID v4.
- `appSecret`: The private secret key obtained from the Imou Developer Console.

*Security requirement*: The signature and raw `appSecret` must never appear in unredacted logs or error messages.

---

## 2. Token Lifecycle & Quotas

### Access Token
- Endpoint: `/openapi/accessToken`
- Lifespan: Issued tokens are typically valid for 7 days (`expireTime`: 604800 seconds).
- Return data:
  ```json
  {
    "result": {
      "code": "0",
      "msg": "success",
      "data": {
        "accessToken": "...",
        "expireTime": 604800,
        "currentDomain": "https://openapi.easy4ip.com"
      }
    }
  }
  ```
- Cached tokens are stored in memory and preserved across session reconnects.

### Daily and Monthly Quotas
1. **Daily Token Request Cap**: Maximum **2,000** token refresh calls per calendar day per developer account.
   - The bridge tracks daily token requests in memory, resetting at UTC midnight.
   - If exceeded, the bridge fails fast with `ApiError::TokenRateLimit` rather than incurring cloud blacklisting.
2. **Monthly Call Quota**: The free developer tier allows **30,000** total API requests per month across all devices.
   - Exceeded quota returns error code `OP1013` ("monthly call quota exceeded").
   - To stay comfortably under 30k requests/month with up to 5 devices:
     - Device polling interval is set to **120 seconds**.
     - Alarm polling interval is set to **120 seconds** with exponential backoff up to **300 seconds** when idle or on failure.
     - 1 request every 120 s = 720 req/day ≈ 21,600 req/month.
3. **Device Count Limit**: Standard free developer tier allows a maximum of **5 devices** bound to the account.
   - Adding a 6th device yields error `FL1001` ("flow device count limit exceeded").

### Error Code Mapping

| Imou Code | Description | CamDeck Bridge Mapping | RPC Code |
| :--- | :--- | :--- | :--- |
| `0` | Success | `Ok(data)` | - |
| `TK1002` | Access token expired | `ApiError::TokenExpired` -> auto-refresh once | `-32001` (if refresh fails) |
| `TK1003` | Access token invalid | `ApiError::TokenExpired` -> auto-refresh once | `-32001` (if refresh fails) |
| `OP1001` / `OP1002` | App ID / Secret incorrect | `ApiError::Auth` | `-32001` (AUTH) |
| `OP1005` | Signature verification failed | `ApiError::Auth` | `-32001` (AUTH) |
| `OP1013` | Monthly call quota exceeded | `ApiError::MonthlyQuotaExceeded` | `-32003` (RATE_LIMITED) |
| `OP1014` | API call rate limit exceeded | `ApiError::RateLimited` | `-32003` (RATE_LIMITED) |
| `FL1001` | Device count limit exceeded | `ApiError::DeviceLimitExceeded` | `-32000` (VENDOR) |
| `DV1007` / `DV1014` | Device offline / not connected | `ApiError::DeviceOffline` | `-32002` (OFFLINE) |
| `DV1030` | Device channel offline | `ApiError::DeviceOffline` | `-32002` (OFFLINE) |

---

## 3. Endpoints & Operations

### Device Discovery & Inventory
- **`POST /openapi/listDeviceDetailsByPage`**: Lists devices and channel sub-devices with status and abilities string.
  - Parameters: `token`, `page`, `pageSize`.
  - Parsed fields: `deviceId` (serial), `deviceName`, `deviceModel`, `deviceVersion`, `status` (`online`/`offline`), `deviceAbility`, `channels`.
  - Abilities parsing:
    - `"PT"`, `"PTZ"` -> `capabilities.ptz` (`continuous: true, presets: true`).
    - `"CloseCamera"`, `"Privacy"` -> `capabilities.privacy = true`.
    - `"Siren"`, `"SoundAlarm"` -> `capabilities.siren = true`.
    - `"WhiteLight"`, `"AlarmLight"` -> `capabilities.alarmLight = true`.
    - `"FrameReverse"` -> `capabilities.imageFlip = true`.
    - `"NightVision"` -> `capabilities.nightVision = true`.
    - `"BreathingLight"` -> `capabilities.deviceSettings.statusLed = true`.
    - `"SmartTracking"` -> `capabilities.tracking = true`.

### PTZ Control & Presets
- **`POST /openapi/controlMovePTZ`**: Moves PTZ.
  - Parameters: `token`, `deviceId`, `channelId` (`"0"`), `operation`, `duration` (milliseconds).
  - Operations:
    - `0`: Up, `1`: Down, `2`: Left, `3`: Right, `4`: LeftUp, `5`: LeftDown, `6`: RightUp, `7`: RightDown, `8`: ZoomIn, `9`: ZoomOut, `10`: Stop.
- **`POST /openapi/getCollection`**: Retrieves Collection Points (presets).
  - Parameters: `token`, `deviceId`, `channelId`.
  - Returns `collections`: array of `{ id: u32, name: string }`.
- **`POST /openapi/turnCollection`**: Rotates camera to a collection point.
  - Parameters: `token`, `deviceId`, `channelId`, `collectionId`.

### Quick Settings (Protocol 1.2 `settings.get` / `settings.set`)
- **Privacy Mode (`SettingKey::Privacy`)**:
  - Endpoint: `POST /openapi/setDeviceCameraStatus`
  - Parameters: `token`, `deviceId`, `channelId`, `enable`: bool, `status`: `"closeCamera"` / `"openCamera"`.
- **Siren Alarm (`SettingKey::Siren`)**:
  - Activate: `POST /openapi/sirenStart` (parameters: `token`, `deviceId`, `channelId`, `duration: 30`).
  - Stop: `POST /openapi/sirenStop` (parameters: `token`, `deviceId`, `channelId`).
- **Alarm White Light (`SettingKey::AlarmLight`)**:
  - Endpoint: `POST /openapi/whiteLight`
  - Parameters: `token`, `deviceId`, `channelId`, `status`: `"on"` / `"off"`.
- **Image Flip (`SettingKey::ImageFlip`)**:
  - Read: `POST /openapi/frameReverseStatus` (parameters: `token`, `deviceId`, `channelId`; returns `data.direction`: `"normal"` / `"reverse"`).
  - Write: `POST /openapi/modifyFrameReverseStatus` (parameters: `token`, `deviceId`, `channelId`, `direction`: `"normal"` / `"reverse"`).
- **Night Vision Mode (`SettingKey::NightVision`)**:
  - Endpoint: `POST /openapi/setNightVisionMode`
  - Parameters: `token`, `deviceId`, `channelId`, `mode`: `"auto"` / `"fullColor"` / `"smartNight"`.
- **Status LED (`SettingKey::StatusLed`)**:
  - Endpoint: `POST /openapi/modifyBreathingLight`
  - Parameters: `token`, `deviceId`, `status`: `"on"` / `"off"`.
- **Smart Tracking (`SettingKey::Tracking`)**:
  - Endpoint: `POST /openapi/setSmartTracking`
  - Parameters: `token`, `deviceId`, `channelId`, `enable`: bool.

### Alarms & Events
- **`POST /openapi/getAlarmMessage`**:
  - Parameters: `token`, `deviceId`, `channelId`, `beginTime`, `endTime`, `count`.
  - Returns array of `{ alarmId, deviceId, channelId, alarmType, time, picUrl }`.
  - Vendor types mapped to standard kinds:
    - `"human"`, `"person"`, `"body"` -> `"person"`.
    - `"car"`, `"vehicle"` -> `"vehicle"`.
    - `"sound"`, `"audio"`, `"crying"` -> `"sound"`.
    - default / `"motion"`, `"pir"` -> `"motion"`.

---

## 4. Live Streaming Strategy

### Local RTSP (Primary)
Imou / Dahua cameras run standard RTSP on port 554:
```text
rtsp://<local_ip>:554/cam/realmonitor?channel=1&subtype=0  (main stream)
rtsp://<local_ip>:554/cam/realmonitor?channel=1&subtype=1  (sub stream)
```
- Username: `admin`
- Password: The device safety code printed on the camera sticker (or configured in app).
- Why preferred:
  - Zero cloud bandwidth or relay latency.
  - Avoids consuming monthly cloud streaming quotas.
  - Plays in-process using standard CamDeck media pipelines.

### Cloud HLS / RTMP / FLV Fallback (Documented)
- Imou Open Platform offers cloud streaming via `/openapi/liveStream` and `/openapi/bindDeviceLive`.
- These endpoints issue temporary HLS (`.m3u8`) or FLV URLs over HTTPS relay.
- Drawback: Consumes cloud outbound bandwidth allowances and incurs higher latency (2–4 seconds).
