# EZVIZ H8c Local & Cloud Protocol Reconnaissance

**Target hardware:** EZVIZ H8c outdoor pan-and-tilt Wi-Fi/Ethernet camera (`CS-H8c-R100-1K2WKFL` / `CS-H8c-R100-1K3WKFL`)  
**Context:** CamDeck architecture (Approach C: in-process standard protocol providers for RTSP/ONVIF/local HTTP APIs + out-of-process brand bridges).  
**Evidence policy:** Every claim is tagged **`Confirmed`** (verified directly in official vendor documentation, specifications, or upstream source code), **`Reported-by-users`** (observed in public community threads, issue trackers, or third-party integrations), or **`Unknown`** (unverified without probing the physical device).

---

## 0. Model SKU Clarification & Hardware Baseline

> **Note on SKU vs. resolution:** The prompt mentions `CS-H8c-R100-1K2WKFL (2K)`. Official EZVIZ product and ONVIF documentation distinguishes the H8c sub-models by suffix — verify the physical sticker on both owner units before testing.

| Model SKU | Resolution | Video Codecs | PT Range | Minimum Firmware for ONVIF | Status & Source |
|---|---|---|---|---|---|
| `CS-H8c-R100-1K2WKFL` | **1080p** (2 MP, 1920×1080 @ max 30 fps) | H.265 (Main Profile) / H.264 | Pan 350°, Tilt 80° (no optical zoom) | `V5.3.8 build 230829` | **Confirmed** — [EZVIZ H8c 1080p](https://www.ezviz.com/product/h8c/43162), [EZVIZ ONVIF FAQ](https://support.ezviz.com/faq/article/Whether-EZVIZ-devices-support-ONVIF-protocol) |
| `CS-H8c-R100-1K3WKFL` | **2K** (3 MP, 2304×1296) | H.265 (Main Profile) / H.264 | Pan 350°, Tilt 80° (no optical zoom) | `V5.3.8 build 230828` | **Confirmed** — [EZVIZ H8c 2K](https://www.ezviz.com/product/h8c+2k/45058), [EZVIZ ONVIF FAQ](https://support.ezviz.com/faq/article/Whether-EZVIZ-devices-support-ONVIF-protocol) |
| `CS-H8c-R100-1J4WKFL` | **2K+** (4 MP) | H.265 / H.264 | Pan 350°, Tilt 80° | `V5.3.8 build 230902` | **Confirmed** (ONVIF list) — [EZVIZ ONVIF FAQ](https://support.ezviz.com/faq/article/Whether-EZVIZ-devices-support-ONVIF-protocol) |

### Official Network Port Surface (EZVIZ IPCs)

EZVIZ's official [Network Open Port List and Usage Specification (2025-07-01)](https://mfs.ezvizlife.com/20250701/Network%20Open%20Port%20List%20and%20Usage%20Specification.pdf?ver=54751) (**Confirmed**) documents the following ports for EZVIZ IP Cameras (IPCs):

| Service | Transport & Port(s) | Documented Purpose | CamDeck Relevance |
|---|---|---|---|
| RTSP Streaming | Port `554` *(PDF lists UDP 554; standard RTSP control runs over TCP 554 with TCP/UDP RTP)* | Standard Real-Time Streaming Protocol | **Primary in-process live video/audio** |
| ONVIF Service | UDP `3702`, TCP `80` | ONVIF-standard device discovery & management | **Primary in-process discovery + PTZ + profile query** |
| HTTPS Management | TCP `443` | ONVIF supporting TLS | Optional TLS ONVIF |
| SADP Discovery | UDP `37020` (multicast `239.255.255.250`) | LAN device search | **In-process Hikvision/EZVIZ LAN discovery** |
| HIKSDK Service | TCP `8000`, `8443` | Device control & encrypted communication | Proprietary vendor SDK (not used by CamDeck) |
| EZVIZ Signaling Service | TCP `9010`/`9020`, UDP `9035` | Proprietary device command & data | Proprietary (not used by CamDeck) |
| P2P Traversal Service | UDP `10000–60000` | Remote P2P video transmission | Proprietary (not used by CamDeck) |
| Device Interconnection | TCP `50100`, UDP `50160`/`50161` | Inter-device linkage | Out of scope |
| DHCP Service | UDP `67`/`68` | Automatic IP allocation in AP pairing mode | Out of scope |

---

## 1. RTSP on EZVIZ H8c

### 1.1 Activation & Prerequisites

| Requirement | Detail | Status | Source |
|---|---|---|---|
| **RTSP toggle required** | Disabled by default on EZVIZ cameras. Enable in EZVIZ mobile app while phone & camera share the same LAN: **Profile → Settings → LAN Live View → Start Scanning → select camera → enter `admin` + 6-letter Verification Code → Settings (gear) → Local Service Settings → RTSP = ON**. | **Confirmed** (LAN Live View flow) / **Reported-by-users** (RTSP toggle inside Local Service Settings on `CS-H8c-R100-1K2WKFL`) | [EZVIZ LAN Live View FAQ](https://support.ezviz.com/faq/article/How-to-use-LAN-Live-View), [Frigate Discussion #17231](https://github.com/blakeblackshear/frigate/discussions/17231), [HA EZVIZ Docs](https://www.home-assistant.io/integrations/ezviz/), [HA Community #736416](https://community.home-assistant.io/t/ezviz-rtsp-enable/736416) |
| **Image/Video Encryption (kept ON)** | Some EZVIZ firmwares serve encrypted/unplayable raw local RTSP when **Image Encryption** is ON. **CamDeck does NOT require disabling Image Encryption**: the owner keeps Image Encryption **ON** (protected by the 6-character camera verification code) and uses the EZVIZ bridge (`helpers/ezviz-cas`), which decrypts encrypted live and SD playback streams in-band (AES-128-ECB) using the cloud `encryptkey` or the per-camera verification code prompted in the UI. | **Confirmed** (CamDeck bridge decrypt) / **Reported-by-users** (raw RTSP caveat) | [HA Community #736416](https://community.home-assistant.io/t/ezviz-rtsp-enable/736416), [bvis/ezviz-cloud-hass README](https://github.com/bvis/ezviz-cloud-hass#readme), §9 |
| **Local credentials** | Username: `admin`. Password: the 6-character uppercase **Verification Code** printed on the camera sticker (not the EZVIZ cloud password). | **Confirmed** | [EZVIZ LAN Live View FAQ](https://support.ezviz.com/faq/article/How-to-use-LAN-Live-View), [HA `const.py`](https://github.com/home-assistant/core/blob/dev/homeassistant/components/ezviz/const.py) |
| **Firmware requirement** | ONVIF requires `>= V5.3.8 build 230829` (`1K2WKFL`) or `>= V5.3.8 build 230828` (`1K3WKFL`). The earliest firmware exposing the local RTSP toggle is not officially documented. | **Confirmed** (ONVIF min firmware) / **Unknown** (earliest RTSP-only firmware) | [EZVIZ ONVIF FAQ](https://support.ezviz.com/faq/article/Whether-EZVIZ-devices-support-ONVIF-protocol) |

### 1.2 RTSP URL Formats

Because EZVIZ cameras run Hikvision-derived firmware, multiple path aliases exist across models/firmwares. Prefer discovering the exact URI dynamically via ONVIF `GetStreamUri` when ONVIF is enabled.

| Stream | URL Pattern | Status | Source |
|---|---|---|---|
| Main stream (Hikvision ISAPI-style) | `rtsp://admin:<VERIFICATION_CODE>@<IP>:554/Streaming/Channels/101` | **Reported-by-users** (widely used on H8c & Hikvision-OEM EZVIZ) | [iSpyConnect EZVIZ DB](https://www.ispyconnect.com/camera/ezviz), [HA Community #736416](https://community.home-assistant.io/t/ezviz-rtsp-enable/736416) |
| Sub stream (Hikvision ISAPI-style) | `rtsp://admin:<VERIFICATION_CODE>@<IP>:554/Streaming/Channels/102` | **Confirmed** (Home Assistant EZVIZ integration default path `DEFAULT_FFMPEG_ARGUMENTS = "/Streaming/Channels/102"`) | [HA `const.py`](https://github.com/home-assistant/core/blob/dev/homeassistant/components/ezviz/const.py), [HA `camera.py`](https://github.com/home-assistant/core/blob/dev/homeassistant/components/ezviz/camera.py) |
| Main stream (legacy path) | `rtsp://admin:<VERIFICATION_CODE>@<IP>:554/h264/ch1/main/av_stream` | **Reported-by-users** (works on many EZVIZ models; H8c alias support unverified on `V5.3.8+`) | [iSpyConnect EZVIZ DB](https://www.ispyconnect.com/camera/ezviz) |
| Sub stream (legacy path) | `rtsp://admin:<VERIFICATION_CODE>@<IP>:554/h264/ch1/sub/av_stream` | **Reported-by-users** (H8c alias support unverified on `V5.3.8+`) | [iSpyConnect EZVIZ DB](https://www.ispyconnect.com/camera/ezviz) |
| Short path / single-stream aliases | `rtsp://admin:<VERIFICATION_CODE>@<IP>:554/ch1/main`, `.../h264_stream` | **Reported-by-users** (e.g., `/h264_stream` observed on C6N in `go2rtc` #264; H8c exact support **Unknown** until probed) | [go2rtc Issue #264](https://github.com/AlexxIT/go2rtc/issues/264), [iSpyConnect EZVIZ DB](https://www.ispyconnect.com/camera/ezviz) |

### 1.3 Video & Audio Codecs and RTSP Quirks

| Aspect | Finding | Status | Source |
|---|---|---|---|
| **Video codecs** | Hardware supports **H.265 (Main Profile)** and **H.264** (max bitrate 2 Mbps on 1080p SKU). Users report newer H8c firmware frequently outputs **H.265** by default, which can cause decode issues in clients expecting H.264. | **Confirmed** (codec support) / **Reported-by-users** (H.265 default) | [EZVIZ H8c 1080p](https://www.ezviz.com/product/h8c/43162), [EZVIZ H8c 2K](https://www.ezviz.com/product/h8c+2k/45058), [Frigate Discussion #19835](https://github.com/blakeblackshear/frigate/discussions/19835) |
| **Audio codec (camera mic → client)** | Official datasheet only specifies `Audio Bit Rate: Self-Adaptive` (no codec listed). Across EZVIZ IPCs, RTSP audio tracks are commonly **AAC (16 kHz)** or **G.711 (`PCMU`/`PCMA` 8 kHz)**. Exact H8c codec on main vs. sub-stream must be verified via `ffprobe`. | **Unknown** (exact H8c `V5.3.8+` track codec) / **Reported-by-users** (AAC 16 kHz / G.711 on sibling models) | [EZVIZ H8c 1080p](https://www.ezviz.com/product/h8c/43162), [go2rtc Issue #1400](https://github.com/AlexxIT/go2rtc/issues/1400) |
| **SDP / RTSP spec compliance** | `go2rtc` specifically flags EZVIZ as having an *"awful RTSP protocol implementation, many bugs in SDP"* (e.g., malformed SDP responses requiring parser workarounds, as seen in issue #264). Home Assistant also sets `CONF_USE_WALLCLOCK_AS_TIMESTAMPS = True` on EZVIZ streams. | **Confirmed** (upstream docs & code) | [go2rtc README](https://github.com/AlexxIT/go2rtc#readme), [go2rtc Issue #264](https://github.com/AlexxIT/go2rtc/issues/264), [HA `camera.py` L122](https://github.com/home-assistant/core/blob/dev/homeassistant/components/ezviz/camera.py#L122) |

---

## 2. Local PTZ Control on EZVIZ H8c

### 2.1 Local Protocol Matrix

| Local Mechanism | Port | Works on H8c? | Details | Status | Source |
|---|---|---|---|---|---|
| **ONVIF PTZ (`ContinuousMove` / `Stop`)** | TCP `80` (TLS `443`) | **Yes** (on firmware `>= V5.3.8 build 230829` / `230828`) | Official ONVIF support confirmed for `CS-H8c-R100-1K2WKFL`, `1K3WKFL`, `1J4WKFL`. User confirmed Pan & Tilt working via ONVIF on port `80` in Frigate (`user: admin`, `password: <VERIFICATION_CODE>`) once RTSP is enabled in LAN Live View. No zoom (fixed lens). ONVIF preset (`SetPreset`/`GotoPreset`) & `AbsoluteMove` support on H8c is unverified. | **Confirmed** (ONVIF support & port 80) / **Reported-by-users** (Frigate PTZ on `1K2WKFL`) / **Unknown** (presets/absolute move) | [EZVIZ ONVIF FAQ](https://support.ezviz.com/faq/article/Whether-EZVIZ-devices-support-ONVIF-protocol), [EZVIZ Port Spec PDF](https://mfs.ezvizlife.com/20250701/Network%20Open%20Port%20List%20and%20Usage%20Specification.pdf?ver=54751), [Frigate Discussion #17231](https://github.com/blakeblackshear/frigate/discussions/17231) |
| **Hikvision ISAPI (`/ISAPI/PTZCtrl/channels/1/continuous`)** | TCP `80` | **Likely No / Unverified** | EZVIZ's port specification assigns TCP 80 strictly to ONVIF management (no ISAPI or web GUI documented). Consumer EZVIZ firmware commonly strips ISAPI endpoints (`C8C`/`TY1` do not even listen on port 80). Whether H8c's port 80 HTTP daemon answers any `/ISAPI/*` routes alongside `/onvif/*` is unverified. | **Unknown** (on H8c) / **Reported-by-users** (absent on other consumer EZVIZ models) | [EZVIZ Port Spec PDF](https://mfs.ezvizlife.com/20250701/Network%20Open%20Port%20List%20and%20Usage%20Specification.pdf?ver=54751), [mabbas007/ezviz-ptz README](https://github.com/mabbas007/ezviz-ptz#readme) |
| **Hikvision Private SDK (`HCNetSDK`)** | TCP `8000` (`8443`) | **Open on IPCs; proprietary binary SDK** | Port `8000`/`8443` is officially documented as `HIKSDK Service`. Third-party `ezviz-ptz` proved continuous Pan/Tilt works over `HCNetSDK` port `8000` on older non-ONVIF EZVIZ models (`C8C`, `TY1`), while presets & zoom fail with `NET_DVR_NETWORK_ERRORDATA`. **Not suitable for CamDeck** (proprietary non-redistributable vendor DLLs; unnecessary on H8c because ONVIF works on port 80). | **Confirmed** (port 8000 open) / **Reported-by-users** (works on C8C/TY1 via `HCNetSDK`) | [EZVIZ Port Spec PDF](https://mfs.ezvizlife.com/20250701/Network%20Open%20Port%20List%20and%20Usage%20Specification.pdf?ver=54751), [mabbas007/ezviz-ptz README](https://github.com/mabbas007/ezviz-ptz#readme) |

### 2.2 Source Audit: How Home Assistant `ezviz` & `pyEzvizApi` Perform PTZ

**Confirmed** by directly inspecting upstream source code on GitHub:

- **Home Assistant `ezviz` integration** ([`homeassistant/components/ezviz`](https://github.com/home-assistant/core/tree/dev/homeassistant/components/ezviz)) splits responsibilities:
  1. **Live video** is fetched **locally over RTSP** (`rtsp://<user>:<pass>@<local_ip>:<local_rtsp_port>/Streaming/Channels/102`).
  2. **PTZ control** is sent **exclusively through the EZVIZ mobile-app cloud API** via `pyezvizapi` (not local ONVIF, not local ISAPI, and not the official Open Platform `open.ezvizlife.com`).
- **CamDeck compliance note:** `pyEzvizApi` targets EZVIZ's undocumented consumer mobile-app REST API (`apiieu.ezvizlife.com` / `/v3/devices/{serial}/ptzControl`), which CamDeck's `AGENTS.md` prohibits reimplementing. CamDeck should use **local ONVIF** for H8c PTZ instead.

#### Quoted Source 1 — Home Assistant `ezviz` PTZ button entities
From [`homeassistant/components/ezviz/button.py` (lines 30–63, 104–117)](https://github.com/home-assistant/core/blob/dev/homeassistant/components/ezviz/button.py):

```python
BUTTON_ENTITIES = (
    EzvizButtonEntityDescription(
        key="ptz_up",
        translation_key="ptz_up",
        method=lambda pyezviz_client, serial, run: pyezviz_client.ptz_control(
            "UP", serial, run
        ),
        supported_ext=str(SupportExt.SupportPtz.value),
    ),
    # ... ptz_down ("DOWN"), ptz_left ("LEFT"), ptz_right ("RIGHT") ...
)

class EzvizButtonEntity(EzvizEntity, ButtonEntity):
    @override
    def press(self) -> None:
        """Execute the button action."""
        try:
            self.entity_description.method(
                self.coordinator.ezviz_client, self._serial, "START"
            )
            self.entity_description.method(
                self.coordinator.ezviz_client, self._serial, "STOP"
            )
        except (HTTPError, PyEzvizError) as err:
            raise HomeAssistantError(
                f"Cannot perform PTZ action on {self.name}"
            ) from err
```

#### Quoted Source 2 — Home Assistant `ezviz` local RTSP stream builder
From [`homeassistant/components/ezviz/camera.py` (lines 180–198)](https://github.com/home-assistant/core/blob/dev/homeassistant/components/ezviz/camera.py) and [`const.py` (lines 18–20)](https://github.com/home-assistant/core/blob/dev/homeassistant/components/ezviz/const.py):

```python
# const.py
DEFAULT_CAMERA_USERNAME = "admin"
DEFAULT_FFMPEG_ARGUMENTS = "/Streaming/Channels/102"

# camera.py
    @override
    async def stream_source(self) -> str | None:
        """Return the stream source."""
        if self._password is None:
            return None
        local_ip = self.data["local_ip"]
        self._rtsp_stream = (
            f"rtsp://{self._username}:{self._password}@"
            f"{local_ip}:{self._local_rtsp_port}{self._ffmpeg_arguments}"
        )
        return self._rtsp_stream
```

#### Quoted Source 3 — `pyEzvizApi` cloud PTZ calls
From [`RenierM26/pyEzvizApi/pyezvizapi/cloud/endpoints.py` (lines 30, 81, 84)](https://github.com/RenierM26/pyEzvizApi/blob/master/pyezvizapi/cloud/endpoints.py), [`pyezvizapi/cloud/operations/devices.py` (lines 359–390)](https://github.com/RenierM26/pyEzvizApi/blob/master/pyezvizapi/cloud/operations/devices.py), and [`pyezvizapi/cloud/operations/intercom.py` (lines 182–225)](https://github.com/RenierM26/pyEzvizApi/blob/master/pyezvizapi/cloud/operations/intercom.py):

```python
# endpoints.py
API_ENDPOINT_IOT_ACTION = "/v3/iot-feature/action/"
API_ENDPOINT_DEVICES = "/v3/devices/"
API_ENDPOINT_PTZCONTROL = "/ptzControl"

# cloud/operations/devices.py — directional PTZ (called by EzvizClient.ptz_control)
def ptz_control(
    self: _owner_types.EzvizClient,
    command: str,
    serial: str,
    action: str,
    speed: int,
    *,
    _owner: _ModuleType,
) -> _owner_types.Any:
    """PTZ Control by API."""
    json_output = self._request_json(
        "PUT",
        f"{_owner.API_ENDPOINT_DEVICES}{serial}{_owner.API_ENDPOINT_PTZCONTROL}",
        data={
            "command": command,
            "action": action,
            "channelNo": 1,
            "speed": speed,
            "uuid": str(_owner.uuid4()),
            "serial": serial,
        },
        retry_401=False,
    )
    self._ensure_ok(json_output, "Could not control PTZ")
    return True

# cloud/operations/intercom.py — tap-to-point coordinate PTZ (EzvizClient.ptz_control_coordinates)
def ptz_control_coordinates(
    self: _owner_types.EzvizClient,
    serial: str,
    x_axis: float,
    y_axis: float,
    *,
    resource_identifier: str,
    local_index: str,
    max_retries: int,
    _owner: _ModuleType,
) -> bool:
    """PTZ Coordinate Move."""
    json_result = self._iot_request(
        "PUT",
        _owner.API_ENDPOINT_IOT_ACTION,
        serial,
        resource_identifier,
        local_index,
        "PTZManualCtrl",
        "CtrlPTZ3DPosition",
        payload={
            "positionCtrlType": "point",
            "zoomType": "zoomIn",
            "positionPoint": {"x": x_axis, "y": y_axis},
            "positionRect": {"height": 1.0, "width": 1.0, "x": 0.0, "y": 0.0},
        },
        max_retries=max_retries,
        error_message="Could not move PTZ to coordinates",
    )
    return True
```

---

## 3. LAN Device Discovery

| Protocol | Transport & Multicast | Supported on EZVIZ H8c? | Payload / Wire Format | Status | Source |
|---|---|---|---|---|---|
| **SADP** (Hikvision Search Active Devices Protocol) | UDP `37020`, multicast `239.255.255.250` | **Yes** | Unauthenticated UTF-8 XML `Probe` / `ProbeMatch` (see below). Returns model (`DeviceDescription`), serial (`DeviceSN`), MAC, IPv4, `CommandPort`, `HttpPort`, firmware version. | **Confirmed** (port & multicast in EZVIZ spec; XML format publicly documented) | [EZVIZ Port Spec PDF](https://mfs.ezvizlife.com/20250701/Network%20Open%20Port%20List%20and%20Usage%20Specification.pdf?ver=54751), [sergei.nz SADP analysis](https://sergei.nz/reverse-engineering-hikvision-sadp-tool/), [cameronnewman/hikvision-tooling](https://github.com/cameronnewman/hikvision-tooling) |
| **ONVIF WS-Discovery** | UDP `3702`, multicast `239.255.255.250` | **Yes** (with ONVIF-capable firmware `>= V5.3.8`) | Standard OASIS WS-Discovery 1.1 SOAP-over-UDP `Probe` for type `dn:NetworkVideoTransmitter`; device replies with `ProbeMatch` containing `XAddrs` (e.g., `http://<ip>:80/onvif/device_service`). | **Confirmed** | [EZVIZ Port Spec PDF](https://mfs.ezvizlife.com/20250701/Network%20Open%20Port%20List%20and%20Usage%20Specification.pdf?ver=54751), [ONVIF Core Spec](https://www.onvif.org/specs/core/ONVIF-Core-Specification.pdf), [OASIS WS-Discovery 1.1](https://docs.oasis-open.org/ws-dd/discovery/1.1/os/wsdd-discovery-1.1-spec-os.html) |
| **mDNS / Bonjour** | UDP `5353`, multicast `224.0.0.251` | **Not documented / Likely No** | Not listed in EZVIZ's official IPC open port specification. Whether H8c broadcasts any `.local` / `_rtsp._tcp` service records is unverified. | **Unknown** | [EZVIZ Port Spec PDF](https://mfs.ezvizlife.com/20250701/Network%20Open%20Port%20List%20and%20Usage%20Specification.pdf?ver=54751) |

### Publicly Documented SADP Packet Format (`UDP 37020` -> `239.255.255.250`)

**Discovery request (client multicast):**
```xml
<?xml version="1.0" encoding="utf-8"?>
<Probe>
  <Uuid>13A888A9-F1B1-4020-AE9F-05607682D23B</Uuid>
  <Types>inquiry</Types>
</Probe>
```

**Discovery response (camera reply, typically unicast or multicast `ProbeMatch`):**
```xml
<?xml version="1.0" encoding="UTF-8"?>
<ProbeMatch>
  <Uuid>13A888A9-F1B1-4020-AE9F-05607682D23B</Uuid>
  <Types>inquiry</Types>
  <DeviceType>...</DeviceType>
  <DeviceDescription>CS-H8c-...</DeviceDescription>
  <DeviceSN>...</DeviceSN>
  <CommandPort>8000</CommandPort>
  <HttpPort>80</HttpPort>
  <MAC>xx:xx:xx:xx:xx:xx</MAC>
  <IPv4Address>192.168.1.50</IPv4Address>
  <IPv4SubnetMask>255.255.255.0</IPv4SubnetMask>
  <IPv4Gateway>192.168.1.1</IPv4Gateway>
  <DHCP>true</DHCP>
  <SoftwareVersion>V5.3.8 build ...</SoftwareVersion>
  <BootTime>...</BootTime>
</ProbeMatch>
```
*(Source: [sergei.nz](https://sergei.nz/reverse-engineering-hikvision-sadp-tool/), [cameronnewman/hikvision-tooling](https://github.com/cameronnewman/hikvision-tooling). Note: SADP inquiry is unauthenticated and LAN-scoped; Windows Firewall must allow inbound UDP responses on the client's ephemeral socket.)*

---

## 4. Two-Way Audio & SD-Card Playback Over Local Protocols

### 4.1 Local Two-Way Audio

| Local Method | Mechanism | Status on EZVIZ H8c | Evidence & Source |
|---|---|---|---|
| **RTSP / ONVIF Profile T Backchannel** | Send `Require: www.onvif.org/ver20/backchannel` in RTSP `DESCRIBE` to request a `sendonly` audio track (typically `PCMU/8000/1`). | **Unknown** on H8c; **Reported-by-users as broken/unreliable** on EZVIZ overall | In [go2rtc Issue #1400](https://github.com/AlexxIT/go2rtc/issues/1400), the `go2rtc` author stated *"Cameras of this brand do not support two way via open protocols,"* while a contributor later observed an EZVIZ C6N advertising `m=audio 0 RTP/AVP 0 104` / `a=rtpmap:0 PCMU/8000/1` / `a=sendonly` when `Require: www.onvif.org/ver20/backchannel` is sent. Other EZVIZ user reports show accepted backchannel setups yielding no speaker output. Probe on H8c before relying on it. |
| **Hikvision ISAPI TwoWayAudio** | HTTP endpoints under `/ISAPI/System/TwoWayAudio/channels/1/...` (used by `go2rtc` `isapi://` source for full Hikvision cameras). | **Unknown** (likely absent) | **Confirmed** for enterprise Hikvision in [go2rtc ISAPI README](https://github.com/AlexxIT/go2rtc/blob/master/internal/isapi/README.md); consumer EZVIZ port spec omits ISAPI entirely ([EZVIZ Port Spec PDF](https://mfs.ezvizlife.com/20250701/Network%20Open%20Port%20List%20and%20Usage%20Specification.pdf?ver=54751)). |

### 4.2 Local SD-Card Playback

| Local Method | Mechanism | Status on Hikvision vs. EZVIZ H8c | Evidence & Source |
|---|---|---|---|
| **Hikvision ISAPI `ContentMgmt` Search + Download** | `POST /ISAPI/ContentMgmt/search` with `<CMSearchDescription>` (`trackID: 101`, `timeSpanList`) → returns `<CMSearchResult>` containing `<playbackURI>`; `GET`/`POST /ISAPI/ContentMgmt/download`. | **Confirmed** on standard Hikvision cameras/NVRs; **Unknown / Reported-by-users as unavailable** on standalone EZVIZ consumer cameras | Official spec: [Hikvision ISAPI Search & Download PDF](https://www.hikvisioneurope.com/eu/portal/portal/Technology%20Partner%20Program/03-How%20to/How%20to%20search%20and%20download%20the%20video%20file%20from%20NVR%20via%20ISAPI.pdf). Consumer EZVIZ firmware strips ISAPI web modules ([EZVIZ Port Spec PDF](https://mfs.ezvizlife.com/20250701/Network%20Open%20Port%20List%20and%20Usage%20Specification.pdf?ver=54751), [mabbas007/ezviz-ptz](https://github.com/mabbas007/ezviz-ptz#readme)). |
| **RTSP Playback with `starttime`** | `rtsp://admin:<CODE>@<IP>:554/Streaming/tracks/101/?starttime=YYYYMMDDTHHMMSSZ&endtime=YYYYMMDDTHHMMSSZ` | **Confirmed** on standard Hikvision; **Reported-by-users as unsupported** on standalone EZVIZ Wi-Fi cameras (live-only RTSP) | Syntax from [Hikvision ISAPI Search & Download PDF (p. 4)](https://www.hikvisioneurope.com/eu/portal/portal/Technology%20Partner%20Program/03-How%20to/How%20to%20search%20and%20download%20the%20video%20file%20from%20NVR%20via%20ISAPI.pdf). EZVIZ standalone cameras expose live streams only over RTSP; direct on-device probe still recommended to verify whether H8c `V5.3.8+` responds to `/Streaming/tracks/101/`. |
| **ONVIF Profile G (Replay / Search)** | ONVIF `SearchBinding` + `ReplayBinding` over TCP `80`. | **Unknown** (EZVIZ ONVIF FAQ does not claim Profile G; typically Profile S live + PTZ only) | [EZVIZ ONVIF FAQ](https://support.ezviz.com/faq/article/Whether-EZVIZ-devices-support-ONVIF-protocol) |

---

## 5. EZVIZ Open Platform Official API (`open.ezviz.com` / `open.ezvizlife.com` / `open.ys7.com`)

### 5.1 Regional Domains (Strict Region Locking)

An `appKey` / `appSecret` pair **only works against the regional domain where the developer account was registered** (**Confirmed** in [`bvis/ezviz-cloud-hass/const.py`](https://github.com/bvis/ezviz-cloud-hass/blob/main/custom_components/ezviz_cloud/const.py) and [`README.md`](https://github.com/bvis/ezviz-cloud-hass#readme)):

| Region | Developer Portal | API Base Domain |
|---|---|---|
| Europe | `https://ieuopen.ezviz.com` | `https://ieuopen.ezvizlife.com` |
| North America | `https://iusopen.ezviz.com` | `https://iusopen.ezvizlife.com` |
| South America | `https://isaopen.ezviz.com` | `https://isaopen.ezvizlife.com` |
| Singapore / APAC | `https://isgpopen.ezviz.com` | `https://isgpopen.ezvizlife.com` |
| India | `https://iindiaopen.ezviz.com` | `https://iindiaopen.ezvizlife.com` |
| Vietnam | `https://ivnopen.ezviz.com` | `https://ivnopen.ezvizlife.com` |
| Mainland China | `https://open.ys7.com` | `https://open.ys7.com` |

### 5.2 Core Endpoints

All endpoints use `POST` with `Content-Type: application/x-www-form-urlencoded` and return JSON `{ "code": "200", "msg": "...", "data": ... }`.

| Capability | Endpoint | Key Parameters | Response / Notes | Status & Source |
|---|---|---|---|---|
| **Auth (`accessToken`)** | `POST /api/lapp/token/get` | `appKey`, `appSecret` | Returns `data.accessToken` and `data.expireTime` (UTC ms; valid **7 days**). Auth error codes: `10002` (expired), `10005`/`10017`/`10030` (invalid appKey/appSecret). | **Confirmed** — [YS7/EZVIZ Doc 473](https://open.ys7.com/help/en/473), [`ezviz-cloud-hass/api.py`](https://github.com/bvis/ezviz-cloud-hass/blob/main/custom_components/ezviz_cloud/api.py#L82-L97) |
| **Device / Camera List** | `POST /api/lapp/device/list` and `POST /api/lapp/camera/list` | `accessToken`, `pageStart` (0-indexed), `pageSize` (up to 50) | Paginated list of `deviceSerial`, `channelNo`, `deviceName`/`channelName`, `status`, `isEncrypt`. | **Confirmed** — [YS7/EZVIZ Doc 476](https://open.ys7.com/help/en/476), [`ezviz-cloud-hass/api.py`](https://github.com/bvis/ezviz-cloud-hass/blob/main/custom_components/ezviz_cloud/api.py#L99-L125) |
| **Live Address (HLS / RTMP / FLV / EZOPEN)** | `POST /api/lapp/v2/live/address/get` (legacy `/api/lapp/live/address/get`), plus `/api/lapp/live/url/ezopen` | `accessToken`, `deviceSerial`, `channelNo`, `protocol` (`1`=ezopen, `2`=hls, `3`=rtmp, `4`=flv, `5`=llhls), `quality` (`1`=HD, `2`=Fluent), `code` (encryption key), `expireTime` | **Caveat (`Reported-by-users`):** HLS/RTMP URLs are only issued when camera video encryption is **OFF**; encrypted cameras require `ezopen://` + client-side decryption using the verification code. | **Confirmed** (endpoint & params) / **Reported-by-users** (encryption caveat) — [YS7/EZVIZ Doc 534](https://open.ys7.com/help/en/534), [`ezviz-cloud-hass` README](https://github.com/bvis/ezviz-cloud-hass#how-it-works), [`api.py`](https://github.com/bvis/ezviz-cloud-hass/blob/main/custom_components/ezviz_cloud/api.py#L127-L150) |
| **PTZ Control** | `POST /api/lapp/device/ptz/start` and `POST /api/lapp/device/ptz/stop` | `accessToken`, `deviceSerial`, `channelNo`, `direction` (`0`=Up, `1`=Down, `2`=Left, `3`=Right, `4–7`=diagonals, `8–9`=Zoom, `10–11`=Focus), `speed` (`0`=Slow, `1`=Medium, `2`=Fast) | Requires explicit `stop` call to halt movement. | **Confirmed** — [YS7/EZVIZ Doc 479](https://open.ys7.com/help/en/479) |

### 5.3 Rate Limits, Pricing & Personal Account Viability Outside China

**Confirmed** directly from EZVIZ's official international pricing pages ([`https://isgpopen.ezviz.com/price`](https://isgpopen.ezviz.com/price), [`https://ieuopen.ezviz.com/price`](https://ieuopen.ezviz.com/price)):

| Tier | Devices Included | Bandwidth | Rate Limits | Price |
|---|---|---|---|---|
| **Free Trial** | 0–10 devices/app | 1 Mbps | 20 calls/min/device (account & device); 10,000 general calls/day; 1,000 photo captures/day | **Free for 120 days only** |
| **Standard Plan E1** | 100 devices | 5 Mbps | 500 account / 100 device calls/min/device; 200,000 general calls/day; 10,000 photo captures/day; 99.9% SLA | **$599.99 USD/yr** *(list $810/yr)* |
| **Standard Plan E2** | 500 devices | 30 Mbps | Same enterprise limits | **$1,999.99 USD/yr** *(list $4,410/yr)* |
| **Standard Plan E3** | 2,000 devices | 50 Mbps | Same enterprise limits | **$4,699.99 USD/yr** *(list $12,600/yr)* |
| **Standard Plan E4** | 5,000 devices | 100 Mbps | Same enterprise limits | **$8,699.99 USD/yr** *(list $29,700/yr)* |
| **Overages** | Extra device: `$4.50/device/yr` | Extra bandwidth: `$72/Mbps/yr`; Traffic: `$0.40/GB` | Extra calls: `$0.02 / 10,000 calls/day` | Billed above plan quota |

#### Does a personal developer account work for own devices outside China?
- **Initial registration & access: Yes (`Confirmed` / `Reported-by-users`).** Individuals outside China can sign in on the regional portal matching their EZVIZ app region (e.g., `ivnopen.ezviz.com`, `isgpopen.ezviz.com`, `ieuopen.ezviz.com`, `iusopen.ezviz.com`), select an individual developer profile, generate an `AppKey`/`AppSecret`, and immediately see cameras bound to that EZVIZ account ([`bvis/ezviz-cloud-hass` README](https://github.com/bvis/ezviz-cloud-hass#1-get-an-appkey-and-appsecret)).
- **Long-term personal use: No (`Confirmed` pricing + `Reported-by-users` cutoff).** The Free Trial expires **120 days after developer registration**. After day 120, EZVIZ cuts off live streaming (e.g., `Stream error 5411` / *"No permission to view the current device"*) unless you subscribe to an enterprise plan starting at **$599.99 USD/year** ([`isgpopen.ezviz.com/price`](https://isgpopen.ezviz.com/price), [`bvis/ezviz-cloud-hass` Limitations](https://github.com/bvis/ezviz-cloud-hass#limitations)).

---

## 6. Architectural Implications for CamDeck (Approach C)

Mapping these findings to CamDeck's **in-process standard protocols + out-of-process brand bridges** design (serving EZVIZ H8c first, then Imou/Dahua and any other brand):

| CamDeck Capability | In-Process Standard Provider (Zero Cost, Multi-Brand) | EZVIZ H8c Status | Out-of-Process Brand Bridge Needed? |
|---|---|---|---|
| **Discovery** | **WS-Discovery (UDP 3702)** for all ONVIF brands (EZVIZ, Imou/Dahua, Tapo, Reolink, Hikvision) + optional lightweight **SADP (UDP 37020)** listener for Hikvision/EZVIZ devices even before ONVIF is configured. | Works (`Confirmed`) | No |
| **Live video + mic audio** | **RTSP client (TCP 554)** with H.264 & H.265 hardware decoding and **lenient SDP parsing** (mandatory for EZVIZ's buggy SDP; also benefits Reolink/Sonoff). Use ONVIF `GetStreamUri` to avoid hardcoding vendor URL paths; fall back to `/Streaming/Channels/101` & `102` (Hikvision/EZVIZ) or `/cam/realmonitor?...` (Dahua/Imou). | Local RTSP requires RTSP enabled in LAN Live View (some firmwares serve encrypted/unplayable raw RTSP while Image Encryption is ON); **owner keeps Image Encryption ON** and uses the EZVIZ bridge (`helpers/ezviz-cas`) for in-band AES-128-ECB decryption via cloud `encryptkey` or per-camera verification code (`Confirmed`) | Yes — `camdeck-bridge-ezviz` (`helpers/ezviz-cas`) for encrypted EZVIZ live/SD playback without disabling Image Encryption |
| **PTZ** | **ONVIF PTZ (`ContinuousMove`, `Stop`, optional `GotoPreset`)** over TCP `80`/`443`. Works identically on EZVIZ H8c (`>= V5.3.8`), Imou/Dahua, Tapo, Reolink. | Works for Pan/Tilt on port `80` (`Confirmed`/`Reported-by-users`) | Only for legacy non-ONVIF EZVIZ models (e.g., C8C/TY1) — out of scope for H8c |
| **Snapshot** | Decode keyframe from active RTSP stream, or fetch ONVIF `GetSnapshotUri` when advertised. | Keyframe works (`Confirmed`); ONVIF snapshot URI `Unknown` | No |
| **Two-way audio** | **RTSP backchannel** (`Require: www.onvif.org/ver20/backchannel`, PCMU/8000) + optional **ISAPI TwoWayAudio** (full Hikvision) / **Dahua CGI** (Imou/Dahua). Probe per camera and expose capability dynamically. | Unreliable / `Unknown` on H8c; degrade gracefully | Not viable via Open Platform for free (>120 days = $600/yr) |
| **SD-card playback** | **ONVIF Profile G** (when advertised) and/or **ISAPI `ContentMgmt`** / **Dahua media search** for brands that expose it. For EZVIZ H8c, do **not** assume local SD playback works; optionally support local PC ring-buffer/recording in CamDeck later. | Likely unsupported locally (`Reported-by-users`/`Unknown`) | Same cost blocker on Open Platform |
| **Events (motion/human)** | **ONVIF PullPoint / BaseNotification** subscription (standard across ONVIF cameras; probe `GetCapabilities` for Events service on H8c). | `Unknown` on H8c (probe on-device) | Optional cloud bridge only if needed |

### Key Takeaways for CamDeck's EZVIZ Strategy
1. **Do NOT depend on EZVIZ Open Platform for H8c:** The 120-day trial cutoff and $599.99/yr minimum fee make it a dead end for a free personal desktop app.
2. **Do NOT copy `pyEzvizApi` cloud endpoints:** They rely on EZVIZ's undocumented mobile-app API, violating CamDeck's no-reverse-engineering rule.
3. **In-process ONVIF + RTSP + SADP covers H8c's core workflow (discovery, live video/audio, PTZ, snapshot)** AND directly carries over to Imou/Dahua and every other ONVIF/RTSP brand.
4. **Onboarding UX must never instruct disabling Image Encryption:** the owner keeps **Image Encryption ON** (using the 6-character camera verification code). Encrypted EZVIZ live and SD playback streams are decrypted in-band by `helpers/ezviz-cas` (AES-128-ECB) using the cloud `encryptkey` or the per-camera verification code prompted in the CamDeck UI. Onboarding only covers enabling **RTSP/ONVIF** in *LAN Live View → Local Service Settings* (and updating firmware to `>= V5.3.8` for ONVIF) when LAN streaming is used.

---

## 7. On-Device Verification Checklist (Owner's 2× EZVIZ H8c)

Run these read-only probes on the LAN (substituting `<IP>` and `<CODE>`, never committing real credentials) to turn every remaining `Unknown` into `Confirmed`:

1. **Firmware & ONVIF capabilities:** Query `http://<IP>:80/onvif/device_service` (`GetDeviceInformation`, `GetCapabilities`, `GetProfiles`, `GetStreamUri`, `GetSnapshotUri`) and test `ContinuousMove`/`Stop`/`GetPresets` against the PTZ service URL.
2. **RTSP codecs & URL aliases:** Run `ffprobe -rtsp_transport tcp -show_streams "rtsp://admin:<CODE>@<IP>:554/Streaming/Channels/101"` and `.../102` (check H.264 vs. H.265 and exact audio codec/sample rate).
3. **RTSP backchannel probe:** Send RTSP `DESCRIBE` with header `Require: www.onvif.org/ver20/backchannel` and check whether a `sendonly` audio track appears and actually outputs audio on the H8c speaker.
4. **ISAPI & RTSP playback probe:** Test Digest-authenticated `GET http://<IP>:80/ISAPI/System/deviceInfo`, `POST http://<IP>:80/ISAPI/ContentMgmt/search`, and `ffprobe "rtsp://admin:<CODE>@<IP>:554/Streaming/tracks/101/?starttime=..."` to confirm whether ISAPI/playback is stripped on H8c `V5.3.8+`.
5. **Discovery probe:** Send one SADP XML `Probe` to `239.255.255.250:37020`, one WS-Discovery `Probe` to `239.255.255.250:3702`, and check `dns-sd -B _services._dns-sd._udp` for any mDNS broadcasts.
6. **GPU and driver characterisation (owner's viewing PC, before spike S1):** record GPU model, driver version and date and WDDM version from `dxdiag`; note whether the PC has a hybrid (integrated + discrete) GPU; list supported D3D11VA decoder profiles (H.264, HEVC Main, HEVC Main10) with DXVAChecker or `ffmpeg -hide_banner -init_hw_device d3d11va -hwaccels`. Added after design review; see design spec §11.

---

## 8. Cloud API used by camdeck-bridge-ezviz (step 1)

**Status:** implemented in `src/camdeck-bridge-ezviz/src/api/` and tested only against a local mock server. No real EZVIZ server was contacted while writing it.

**Scope and decision.** Sections 1-7 recommended local protocols only. On 2026-11-23 the owner chose option B (design `docs/superpowers/specs/2026-11-24-ezviz-account-design.md`, section 2): private, unofficial vendor cloud APIs are allowed while the app stays private. The bridge uses the account API for the device list and cloud PTZ. Video stays local (RTSP/ONVIF).

**Source.** The request and response shapes were read from pyezvizapi 2.7.0 (<https://github.com/RenierM26/pyEzvizApi>, Apache-2.0) and re-written independently; no code was copied or executed. The app-level signing secret, the MQTT keys and the `featureCode` derivation of that library are deliberately NOT reproduced here or in the repo: the bridge sends a random per-install `featureCode` that the host generates and stores.

### 8.1 Hosts

Default `apiieu.ezvizlife.com`. Login answers result code 1100 with `loginArea.apiDomain` when the account lives in another region; the client repeats the login there (at most 3 attempts in total). A host from the server is used only if it ends in `.ezvizlife.com` or `.ezvizru.com`, has plain DNS labels, and carries no scheme, port, path, user-info or IP literal. The same check runs on `Session.api_domain` before every authorised call, so a hostile reply cannot make the client send a session id elsewhere.

### 8.2 Common headers

`clientType: 3`, `osVersion`, `clientVersion` (both empty), `netType: WIFI`, `customno: 1000001`, `ssid` (empty), `clientNo: web_site`, `appId: ys7`, `language: en_GB`, `featureCode`, and `sessionId` (empty before login). User agent `okhttp/3.12.1`. Timeouts: 10 s per request, 5 s to connect. Redirects are not followed.

### 8.3 Endpoints

| Call | Method and path | Form or query |
|---|---|---|
| Login | POST `/v3/users/login/v5` | `account`, `password` (lowercase hex MD5 of the password), `featureCode`, `msgType` (`0`; `3` when a code is sent), `bizType` (empty; `TERMINAL_BIND` with a code), `cuName`, `smsCode` (only with a code) |
| Send verification code | POST `/v3/sms/nologin/checkcode` | `from` (account), `bizType=TERMINAL_BIND` |
| CAPTCHA image | GET `/v3/captcha` | `account`, `featureCode` (see §8.7) |
| Send code with CAPTCHA answer | POST `/v3/users/checkcode/mt/unlogin/v5` | `from` (account), `bizType=TERMINAL_BIND`, `msgType=3`, `imageCode` (see §8.7) |
| Refresh session | PUT `/v3/apigateway/login` | `refreshSessionId`, `featureCode`; `sessionId` header |
| Logout | DELETE `/v3/users/logout/v2` | `sessionId` header |
| Device list | GET `/v3/userdevices/v1/resources/pagelist` | `groupId=-1`, `limit=30`, `offset=30*page`, `filter=CONNECTION,STATUS,SWITCH,WIFI` |
| Switch | PUT `/v3/devices/{serial}/0/{enable}/{type}/switchStatus` | none (see `ezviz-quick-controls.md`) |
| Siren | PUT `/v3/devices/{serial}/0/sendAlarm` | `enable` (`2` start, `1` stop) |
| Image flip | PUT `/v3/basics/v1/devices/{serial}/1/CENTER/mirror` | none |
| PTZ | PUT `/v3/devices/{serial}/ptzControl` | `command` (`UP`/`DOWN`/`LEFT`/`RIGHT`), `action` (`START`/`STOP`), `channelNo=1`, `speed`, `uuid` (fresh v4 per call), `serial` |

Responses carry the result in `meta.code` (200 is success), or `resultCode` (`"0"` is success) on a few calls. Login success returns top-level `loginSession{sessionId, rfSessionId}` and `loginArea{apiDomain}`; refresh returns `sessionInfo{sessionId, refreshSessionId}` (the old refresh id is kept if none is returned).

Cloud PTZ speed is 1..10 (`PTZ_SPEED_MIN`..`PTZ_SPEED_MAX`); a full stick deflection sends 10. Preset listing and "go to preset" are not offered by the cloud calls used here and answer `NotSupported`.

### 8.4 Result codes to `ApiError`

| Where | Code | Meaning |
|---|---|---|
| any | HTTP 429, or 1400/1041/1043/1006/1026 | `RateLimited` |
| login | 6002 | `MfaRequired` |
| login | 1011, 1012 | `MfaWrong` |
| login | 1013, 1014, 1226 | `Auth` |
| login | 1100 | region redirect, then `Protocol` after 3 attempts |
| login | 1015, 1101, 1141 | `CaptchaRequired` |
| send code | 1101, 1141 | `CaptchaRequired` |
| refresh | HTTP 401, 401, 403 | `Auth` |
| authorised calls | HTTP 401, 401, 403 | `SessionExpired` |
| PTZ | 2009 | `DeviceOffline` |
| anything else | other code | `Vendor { code }` |
| any | timeout / connect failure / dropped connection | `Timeout` / `Offline` |
| any | no JSON body, missing result code or session | `Protocol` |

Errors never contain URLs, response bodies, or any secret.

### 8.5 Device list mapping

Paged by `page.hasNext` (capped at 50 pages, more is a `Protocol` error). Per entry in `deviceInfos`: `deviceSerial` is the serial (entries without one are skipped); `name` falls back to the serial; `model` is `deviceType`, else `deviceSubCategory`; `firmware` is `version`; `online` is `status == 1`; `ptz` is true when `supportExt` (an object, or a string holding one) has a positive value under key `154`, `30` or `31`. `local_ip` comes from top-level `WIFI[serial].address`, else `CONNECTION[serial].localIp`; `0.0.0.0` and non-IP text are ignored.

### 8.6 Unverified against a live account

Login v5 may be retired by the cloud (pyezvizapi 2.7.0 defaults to a newer version); the `status == 1` meaning of online; the exact semantics of the `supportExt` values; code 2009 on PTZ; the extra throttle codes; the e-mail channel (`msgType=3`) paired with the code endpoint. The first run on a real account (owner action, later step) must confirm these.

### 8.7 Login CAPTCHA (vendor code 1141)

EZVIZ asks for an image code ("mã trong ảnh") when it thinks a sign-in is automated: usually on the send-code call after a 6002 second-factor answer, sometimes on login itself after repeated wrong passwords.

Flow, as the bridge runs it:

1. `POST /v3/users/login/v5` → `6002` (second factor needed).
2. `POST /v3/sms/nologin/checkcode` → `1141` (the code is not sent until a CAPTCHA is answered).
3. `GET /v3/captcha?account=<account>&featureCode=<featureCode>` with the usual headers and no session. The reply body is the raw image file, PNG or JPEG (detected by magic bytes; `Content-Type` is not trusted), small (the bridge refuses more than 1 MiB). A JSON body instead of an image carries an ordinary `meta.code` (for example a throttle code). There is no challenge id: the server ties the image to `account` + `featureCode`, and each fetch replaces the previous image, so "Tải mã khác" is just another fetch.
4. `POST /v3/users/checkcode/mt/unlogin/v5` with form `from=<account>`, `bizType=TERMINAL_BIND`, `msgType=3`, `imageCode=<answer>`. `meta.code` `200` means the code was sent; `1101` (wrong image code) or `1141` again means the answer was rejected and the old image is void, so the bridge fetches a new one and shows it with an error.
5. `POST /v3/users/login/v5` with `smsCode` as in §8.3; no `imageCode` is sent with the second factor.

When login itself answers `1015` (CAPTCHA required), the bridge fetches an image the same way and retries login with an extra `imageCode=<answer>` form field.

Result codes:

| Code | Where | Meaning |
|---|---|---|
| 1141 | send code | CAPTCHA required before the code is sent |
| 1101 | send code with answer, login | wrong image code |
| 1015 | login | CAPTCHA required |
| 1043, 1041, 1006, 1026, 1400 | any, including `/v3/captcha` | throttled; wait and retry |

The bridge sends the answer as typed and treats both the answer and the image as secrets: neither is logged (only the image MIME type is), and the app marks the field secret in transport while showing it as plain text.

Evidence (offline only, no account data sent anywhere):

- pyEzvizApi (RenierM26) `client.py` / `challenges.py` and its `login-recovery.md`: the `/v3/captcha` fetch, the v5 send-code form and the 1141/1101/1015 handling.
- hikconnect `api.py`: the same `imageCode` login field.
- EZVIZ Studio PC client, read-only static analysis (strings, plus Ghidra on `LibDataAccess.dll`, `Client_DataCenter.dll` and `EzvizStudio.exe`; nothing was run): `v3/captcha`, `DCBusiness_V3CheckCodeUnLogin::BuildBody` building `from`, `bizType=TERMINAL_BIND`, `imageCode`; `DCBusiness_V3Login_V5::BuildBody` appending `imageCode` when set; the dialog loading the reply with `QPixmap::loadFromData` (raw image bytes) and re-fetching on its refresh button (`SlotReGetImageCode`).

Differences seen in the PC client, unverified on a live account: it posts `account` and `featureCode` as a form to `/v3/captcha` rather than as a query, and its v5 send-code form has no `msgType`. If the owner's first real login fails at the image step, switching to the PC client's shape is the first thing to try.

---

## 9. EZVIZ cloud login and stream bootstrap (spike S3)

Added 2026-11-24 after the owner allowed private vendor APIs and reverse engineering
(`AGENTS.md`, commit `6fba56e`); this supersedes takeaway 2 of §6 for the remote path only.
LAN ONVIF/RTSP stays the primary path. Source: **pyEzvizApi** by RenierM26, Apache-2.0,
commit `d6b15d0628954c1913f03a2b83f393394cb22a19`, read as reference only (no code
executed). The Rust port in `helpers/ezviz-cas` keeps the attribution in its module docs.
No account, token or key value is recorded here.

| Step | Request | Notes |
|---|---|---|
| Region (optional) | `POST https://api.ezvizlife.com/api/area/domain` `{areaId}` → `areaDomain` | initial host `apiieu.ezvizlife.com` |
| Login | `POST /v3/users/login/v5` form: `account`, `password` (MD5 hex), `featureCode`, `msgType`, `bizType`, `cuName`, `smsCode` | v6 wraps `"<md5>,<epoch>"` in RSA from `/v3/users/publickey` |
| Region redirect | `meta.code` 1100 → retry on `loginArea.apiDomain` (≤ 2) | |
| MFA | `meta.code` 6002 → `POST /v3/sms/nologin/checkcode` `{from, bizType=TERMINAL_BIND}` → resubmit login with `smsCode`, `bizType=TERMINAL_BIND` | |
| Session | `loginSession.sessionId` (JWT), `loginArea.apiDomain` | sent as `sessionId` header afterwards |
| Devices + relays | `GET /v3/userdevices/v1/resources/pagelist?filter=VTM&limit=50&groupId=-1&offset=0` | `resourceInfos[]` and `VTM{resourceId}` (host, port, public key) |
| Relay server | `GET /v3/streaming/vtm/{serial}/{channel}` → `streamServerConfig` | optional refresh |
| Relay token | `GET https://{region}auth.ezvizlife.com/vtdutoken2?ssid=<sessionId>&sign=<JWT claim s>` → `retcode`, `tokens[]` | |
| Stream URL | `ysproto://{host}:{port}/live?dev=&chn=&stream=1&cln=9&isp=0&auth=1&ssn=<token>&vip=0&timestamp=<ms>&<streamBizUrl>` | |
| Relay stream | `ysproto://` host:port over raw TCP: 8-byte header `24 ch len seq code`, `STREAMINFO_REQ` 0x13B to `STREAMINFO_RSP` 0x13C (protobuf), keepalive 0x132/0x133, media on channel 1 (live) / 2 (playback) | pyEzvizApi `streaming/cloud/protocol.py` |
| SD playback | stream URL with `cln=3`, `begin`/`end` `YYYYMMDDTHHMMSSZ`, `serial`, `etp=1`, `rnd`, optional `lid`; ends with trailer `24 6b 69 68 04 03 02 01` | pyEzvizApi `playback.py` (from adirgan PR #266) |
| SD index | `GET /v3/streaming/v2/records?deviceSerial=&channelNo=&startTime=&stopTime=&size=` (times `YYYY-MM-DDTHH:MM:SS`); zlib/base64 payloads; a full page means split the window | pyEzvizApi |
| Media key | `POST /api/device/query/encryptkey` form `serial`, `clientNo=web_site`, `clientType=3`, `netType=WIFI`, `featureCode`, `sessionId` → `encryptkey` | 20002 = needs MFA elevation |

Common headers: `clientType: 3`, `clientNo: web_site`, `appId: ys7`, `customno: 1000001`,
`netType: WIFI`, `language: en_GB`, `featureCode` (MD5 of a MAC-style string),
`sessionId`, `User-Agent: okhttp/3.12.1`.

Media: AES-128-ECB, key = `encryptkey` bytes zero-padded/truncated to 16, over whole blocks of
the first 4096 bytes of each video NAL after its header (1 byte H.264, 2 bytes H.265).

Never called by the helper (state-changing): `/v3/users/logout/v2`, defence-mode endpoints,
`/v3/p2pbusiness/configurations/p2p`, `/v3/devconfig/v1/*/capture`, PTZ, OSD, light and
detection settings.
