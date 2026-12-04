# Detection & night vision (EZVIZ + Imou)

Batch B adds motion detection sensitivity, human / vehicle detection switches, night vision mode selection, and fixes latched siren / image-flip state from Batch A. Request shapes follow `pyEzvizApi` (Apache-2.0) and `pyimouapi` / `imouapi` (MIT). No real camera or cloud account was contacted during implementation; all tests use wiremock and in-process fakes.

## EZVIZ

| Setting | Capability gate | Read | Write |
|---|---|---|---|
| `detectionSensitivity` (1–6) | `supportExt["61"]` | `GET /v3/devconfig/v1/sensitivity/{serial}/1` | `PUT /v3/devconfig/v1/sensitivity/{serial}/1/0/{val}` |
| `humanDetection` | `supportExt` `224`/`244`/`302` or `Alarm_DetectHumanCar` in `STATUS.optionals` | `STATUS.optionals.Alarm_DetectHumanCar.type == 1` | `PUT /v3/devconfig/v1/keyValue/{serial}/1/op` form `key=Alarm_DetectHumanCar&value={"type":1\|3}` |
| `vehicleDetection` | `supportExt["793"]` or `Alarm_AdvancedDetect` in `STATUS.optionals` (unconfirmed on H8c; gated off unless reported) | `STATUS.optionals.Alarm_AdvancedDetect.type == 2` | `PUT /v3/devconfig/v1/keyValue/{serial}/1/op` form `key=Alarm_AdvancedDetect&value={"type":2\|0}` |
| `nightVision` (`NightVision_Model`) | `supportExt` `206`/`274` or `NightVision_Model` in `STATUS.optionals` | `STATUS.optionals.NightVision_Model.graphicType` (`0`=ir, `1`=color, `2`=smart); switch `10` off -> `off` | `PUT /v3/devconfig/v1/keyValue/{serial}/1/op` form `key=NightVision_Model&value={"graphicType":...,"luminance":...,"duration":...}` (plus switch `10` for `off` when supported) |
| `nightVision` (smart fill light fallback) | `FEATURE_INFO.*.Video.SupplementLightMgr.ImageSupplementLightModeSwitchParams` | `enabled` (`true`=`smart`, `false`=`ir`) | `PUT /v3/iot-feature/feature/{SERIAL}/Video/1/SupplementLightMgr/ImageSupplementLightModeSwitchParams` JSON `{"value":{"enabled":bool,"supplementLightSwitchMode":"eventIntelligence"\|"irLight"}}` |
| `imageFlip` (IoT read-back) | `FEATURE_INFO.*.Video.VideoAdjustment.ImageFlip` | `enabled` (falls back to legacy toggle latch when absent) | `PUT /v3/iot-feature/feature/{SERIAL}/Video/1/VideoAdjustment/ImageFlip` JSON `{"value":{"enabled":bool}}` |
| `siren` auto-stop | `supportExt` `7`/`214` | Expires back to `false` after 60 s | `PUT /v3/devices/{serial}/0/sendAlarm` (`enable=2`/`1`) |

The sensitivity `GET` reply shape is not documented upstream and the first release could not read it on a real account (`unreadable sensitivity response`). The parser now accepts the value as a number or numeric string, directly or inside a wrapper (`data`, `result`, ...) or a list entry, under a few key names. It is best-effort until a real reply is seen. When a read fails, the bridge log has a warn `unreadable cloud response` (call `sensitivity`) with the HTTP status, the vendor code and the key names and JSON types of the reply, never a value.

Pagelist filter is `"CONNECTION,STATUS,SWITCH,WIFI,FEATURE_INFO"`.

## Imou (Open Platform)

| Setting | Capability gate | Read | Write |
|---|---|---|---|
| `detectionSensitivity` | Always `false` | `NOT_SUPPORTED` | `NOT_SUPPORTED` — neither `pyimouapi` nor `imouapi` exposes a verified motion-sensitivity write endpoint on the Imou Open Platform (only legacy alarm-param reads). |
| `humanDetection` | Ability token `HeaderDetect`, `AiHuman`, `SMDH`, `smdHuman`, or `AiHumanCar` | `POST /openapi/getDeviceCameraStatus` (`enableType: "headerDetect"`) | `POST /openapi/setDeviceCameraStatus` (`enableType: "headerDetect"`, `enable: bool`) |
| `vehicleDetection` | Ability token `AiCar`, `SMDV`, `smdVehicle`, or `AiHumanCar` | `POST /openapi/getDeviceCameraStatus` (`enableType: "aiCar"`) | `POST /openapi/setDeviceCameraStatus` (`enableType: "aiCar"`, `enable: bool`) |
| `nightVision` | Ability token `NVM`, `NightVision`, `FullColor`, or `SmartNight` | `POST /openapi/getNightVisionMode` | `POST /openapi/setNightVisionMode` (`Intelligent`↔`smart`, `FullColor`↔`color`, `Infrared`↔`ir`, `Off`↔`off`) |
| `siren` auto-stop | Ability token `Siren` / `SoundAlarm` | Expires back to `false` after 30 s (matching `sirenStart` `duration: 30`) | `POST /openapi/sirenStart` / `sirenStop` |

## Hardware verification needed (owner)

- On the real EZVIZ H8c: adjust sensitivity (1–6) and night vision mode, verify the camera responds, confirm whether H8c reports `Alarm_AdvancedDetect` (`793`) or `VideoAdjustment.ImageFlip`, and confirm the red siren indicator clears automatically after auto-stop.
