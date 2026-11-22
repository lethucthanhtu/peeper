# Recon: Imou (Dahua consumer brand) camera protocols

Date: 2026-11-22. Scope: research only, no product code. Goal: decide how a
CamDeck Imou provider would work under approach C (in-process RTSP/ONVIF/local
HTTP, out-of-process bridges for clouds), and propose one capability model that
fits both EZVIZ and Imou.

No device was tested for this note. Every claim cites a source and has a status:

| Status | Meaning |
|---|---|
| **C** confirmed | Vendor documentation, a spec, or source code of a maintained library |
| **R** reported | Forum posts, blogs, third-party URL lists, issue comments |
| **U** unknown | No reliable source found; must be measured on a real device |

## TL;DR

1. **Live video works locally over RTSP** on most mains-powered Imou cameras
   (Ranger, Cruiser, Bullet), using the Dahua path
   `rtsp://admin:<pwd>@<ip>:554/cam/realmonitor?channel=1&subtype=0|1`. The
   password is the label "safety code" until someone changes it in the app.
   RTSP/ONVIF may have to be enabled in the Imou Life app first. (R, many
   independent reports.)
2. **Local PTZ goes through ONVIF, not the Dahua CGI.** Many Imou firmwares ship
   without `/cgi-bin/` (C, maintainer of the main Dahua HA integration). ONVIF
   `ContinuousMove` works on several Ranger/Cruiser models; `RelativeMove` and
   `GetStatus` often do not, and presets are unreliable (R).
3. **Discovery:** use ONVIF WS-Discovery (standard). Dahua `DHDiscover` on UDP
   37810 works without credentials, but it is undocumented and was worked out by
   measurement, so it is a policy question under AGENTS.md (see §3).
4. **Imou Open Platform** (`openapi-<dc>.easy4ip.com`) is an official, documented
   cloud API: appId/appSecret + MD5 signature, device list, HLS/RTMP/FLV live,
   PTZ move/locate, snapshot. Free tier: 30,000 requests, 30,000 pushes, 2 GB of
   media per month (C). Users report about **5 devices per developer account**
   (R). Using it fits a **bridge**, not in-process code.
5. All useful open-source references (pyimouapi, imouapi, imou_life,
   rroller/dahua, go2rtc, python-onvif-zeep) are **MIT**; HA core is Apache-2.0;
   python-amcrest is **GPL-2.0** (do not copy code).
6. Recommended Imou provider = **generic RTSP + ONVIF provider (in-process)**,
   which also serves EZVIZ, Dahua, Hikvision and most others. Add an optional
   **Imou cloud bridge** later for battery or cloud-only models.

---

## 1. Local RTSP

| Item | Finding | Status | Source |
|---|---|---|---|
| URL, main stream | `rtsp://admin:<pwd>@<ip>:554/cam/realmonitor?channel=1&subtype=0` | R | [iSpy Imou list](https://www.ispyconnect.com/camera/imou), [VisioForge Imou guide](https://www.visioforge.com/help/docs/dotnet/camera-brands/imou/), [Gladys Imou doc](https://gladysassistant.com/docs/integrations/imou/) |
| URL, sub stream | same path with `subtype=1` | R | same as above |
| URL is the Dahua path | `rroller/dahua` builds exactly this URL for Dahua devices | C (for Dahua) | [rroller/dahua `client.py`](https://github.com/rroller/dahua/blob/main/custom_components/dahua/client.py) (`rtsp://{0}:{1}@{2}:{3}/cam/realmonitor?channel={4}&subtype={5}`) |
| ONVIF-style variant | `...&subtype=0&unicast=true&proto=Onvif` also works | R | [HA community, Ranger 2](https://community.home-assistant.io/t/imou-ranger-2-wifi-cam-with-ptz-and-move-control-button/362833), [Frigate #11848](https://github.com/blakeblackshear/frigate/discussions/11848) |
| Multi-lens models | Cruiser Dual: second lens is `channel=2` (main and sub) | R | [Frigate #11848](https://github.com/blakeblackshear/frigate/discussions/11848), [cln.io Cruiser Dual](https://cln.io/blog/getting-local-rtsp-streams-from-the-imou-cruiser-dual-8mp/) |
| User / password | `admin` + the "safety code" on the label. After a password change in the app, the label code stops working. | R | [iSpy](https://www.ispyconnect.com/camera/imou), [rroller/dahua README](https://github.com/rroller/dahua#readme) ("If you have never set a password, it is the *safety code*") |
| Cloud password is not accepted | The Imou app login is a cloud account and does not work locally | C (maintainer statement) | [rroller/dahua README](https://github.com/rroller/dahua#readme) |
| Must be enabled | RTSP/ONVIF must sometimes be enabled in Imou Life (advanced settings); newer firmwares disable ONVIF/CGI by default | R | [fixtse Ranger 2C guide](https://fixtse.com/en/blog/imou-ranger-2c), [Domoticz IPC-A22EP](https://www.domoticz.com/forum/viewtopic.php?t=33882), [Synology forum, Cruiser](https://community.synology.com/enu/forum/3/post/146578) |
| Separate ONVIF password | On some firmwares, resetting the device password in the app changes RTSP but not the ONVIF admin password | R | [Synology forum, Cruiser](https://community.synology.com/enu/forum/3/post/146578) |
| Video codecs | H.265 and H.264 (Cruiser spec). Cruiser Dual: main stream H.265, sub stream H.264 640×480 by default; codec is changeable via ONVIF or ConfigTool | C (spec) / R | [Imou Cruiser specs](https://www.imou.com/en/product/specs/cruiser), [Frigate #11848](https://github.com/blakeblackshear/frigate/discussions/11848) |
| Audio codec | AAC reported on Cruiser Dual; G.711 is common on Dahua firmware but **not confirmed** for Imou | R / U | [Frigate #11848](https://github.com/blakeblackshear/frigate/discussions/11848) |
| Ports | 554 RTSP, 80 HTTP/ONVIF, 37777 Dahua private (DHIP/SDK) | R | [HA community, Ranger 2](https://community.home-assistant.io/t/imou-ranger-2-wifi-cam-with-ptz-and-move-control-button/362833), [rroller/dahua issue #6](https://github.com/rroller/dahua/issues/6) |
| Exceptions | Older Ranger 2 (IPC-A22E-C): RTSP and ONVIF both reported as not working. Battery models do not keep a stream running. | R | [HA community, Ranger 2 alternatives](https://community.home-assistant.io/t/alternative-ways-to-utilize-imou-ranger-2-ip-camera/611487), [iSpy](https://www.ispyconnect.com/camera/imou) |

**For CamDeck:** an in-process RTSP provider can treat Imou as "Dahua path,
password = safety code". The user must be told to enable RTSP/ONVIF in Imou Life.
The stream decoder must handle H.265 (main) and H.264 (sub) and both AAC and
G.711 audio.

## 2. Local PTZ

| Item | Finding | Status | Source |
|---|---|---|---|
| ONVIF exposed | Many Ranger/Cruiser models show up in HA's ONVIF integration (sometimes as "Lechange"), port 80, user `admin` | R | [HA community, Ranger 2](https://community.home-assistant.io/t/imou-ranger-2-wifi-cam-with-ptz-and-move-control-button/362833), [Frigate #19011](https://github.com/blakeblackshear/frigate/discussions/19011) |
| ONVIF `ContinuousMove` + stop | Works on Ranger 2C and Cruiser Dual (pan/tilt). On Cruiser Dual only the PT lens has ONVIF. | R | [fixtse Ranger 2C guide](https://fixtse.com/en/blog/imou-ranger-2c), [Frigate #11848](https://github.com/blakeblackshear/frigate/discussions/11848) |
| ONVIF `RelativeMove`, `GetStatus` | Not supported on Ranger 2C (Frigate log) | R | [Frigate #19011](https://github.com/blakeblackshear/frigate/discussions/19011) |
| ONVIF presets | Unreliable on Ranger 2C; "work in principle" on others, depending on firmware | R | [Frigate #19011](https://github.com/blakeblackshear/frigate/discussions/19011), [HA community](https://community.home-assistant.io/t/imou-ranger-2-wifi-cam-with-ptz-and-move-control-button/362833) |
| Some firmwares reject ONVIF PTZ | One Ranger 2 user reports `onvif.ptz` ignored | R | [HA community](https://community.home-assistant.io/t/imou-ranger-2-wifi-cam-with-ptz-and-move-control-button/362833) |
| Dahua CGI PTZ syntax | `/cgi-bin/ptz.cgi?action=start\|stop&channel=<ch>&code=<Up\|Down\|Left\|Right\|ZoomTele\|ZoomWide\|GotoPreset...>&arg1=&arg2=<speed>&arg3=0`. No "move by amount": `start` runs until `stop`. | C (for Dahua) | [Dahua HTTP API PDF (mirror)](https://community.jeedom.com/uploads/short-url/tTQJPaNah7gZnU12VGGN9ZHEhOk.pdf), [rroller/dahua `client.py`](https://github.com/rroller/dahua/blob/main/custom_components/dahua/client.py) (`async_ptz_move`, `async_goto_preset_position`) |
| Auth | HTTP Digest; Basic reported not to work for `ptz.cgi` on Dahua-based Amcrest | C (Dahua lib uses Digest) / R | [rroller/dahua `digest.py`](https://github.com/rroller/dahua/blob/main/custom_components/dahua/digest.py), [Amcrest forum](https://amcrest.com/forum/ip-cameras-f18/camera-control-help-requested-t1919.html) |
| CGI on Imou firmware | **Often absent.** "Cloud-only Imou and Lechange models ... serve no `/cgi-bin/` API". Some models (IPC-A26Z Ranger Pro Z, IPC-K22A, C26EP-V2, IPC-K46, DB61i) do work. Test: `GET /cgi-bin/magicBox.cgi?action=getMachineName` → 404 means CGI is off. | C (maintainer, tested model list) | [rroller/dahua README](https://github.com/rroller/dahua#readme), [rroller/dahua issue #6](https://github.com/rroller/dahua/issues/6) |
| CGI on Ranger / Cruiser specifically | No confirmation found that `ptz.cgi` works on any Ranger 2/2C or Cruiser | U | — |

**For CamDeck:** ONVIF PTZ (`ContinuousMove` + `Stop`) is the primary local
PTZ path. Treat `RelativeMove`, `AbsoluteMove`, presets and `GetStatus` as
optional and probe them per device (`GetServiceCapabilities` / `GetNodes`). Use
Dahua `ptz.cgi` only as a fallback, and only when the
`magicBox.cgi` probe succeeds.

## 3. Discovery

| Method | Finding | Status | Source |
|---|---|---|---|
| ONVIF WS-Discovery | Standard SOAP-over-UDP probe to multicast `239.255.255.250:3702`, type `dn:NetworkVideoTransmitter`. Works for any ONVIF-enabled Imou device. | C (spec) | [ONVIF Core Specification](https://www.onvif.org/specs/core/ONVIF-Core-Specification.pdf) §7 Device discovery |
| Dahua `DHDiscover.search` | UDP 37810, no credentials. Payload `{"method":"DHDiscover.search","params":{"mac":"","uni":1}}` **behind a 32-byte DHIP header**: `u32le 32`, ASCII `DHIP`, 8 zero bytes (session/request id), `u64le len`, `u64le len`. Bare JSON gets no reply. Reply gives `SerialNo`, `DeviceType`, `DeviceClass`, `HttpPort`, channel count, firmware `Version`. | C (measured and implemented in an MIT library; not vendor-documented) | [rroller/dahua `discovery.py`](https://github.com/rroller/dahua/blob/main/custom_components/dahua/discovery.py) |
| DHDiscover on Imou firmware | Measured on Dahua VTO/NVR/VTH only; Imou not tested | U | same |
| MAC OUI hint | HA core `imou` claims DHCP prefixes `1C4D89`, `302450`, `906A94`, `A83162`, `AC3DFA`. Imou and Dahua share OUIs, so the prefix alone cannot tell the brand. | C | [HA core `imou/manifest.json`](https://github.com/home-assistant/core/blob/dev/homeassistant/components/imou/manifest.json), [rroller/dahua README](https://github.com/rroller/dahua#readme) |

**Policy note:** AGENTS.md allows "local, documented protocols". DHDiscover is
local and read-only, but its framing is **not documented by Dahua**; it was
worked out by measuring devices. UDP 37810 is also a known amplification vector,
so any probe must stay on the local subnet. Recommendation: ship WS-Discovery
only. Treat DHDiscover as an **owner decision** (ToS/legal scope) before using
it. Do not touch DHIP on 37777 at all (proprietary SDK protocol).

## 4. Imou Open Platform (official cloud API)

Docs: <https://open.imoulife.com/book/> (English), <https://open.imou.com/document/> (Chinese).

| Topic | Finding | Status | Source |
|---|---|---|---|
| Hosts | `https://openapi-<DataCenter>.easy4ip.com` (e.g. `openapi-sg.easy4ip.com`); `openapi.lechange.cn` is China only. `accessToken` response may return `currentDomain`, and the client must switch to it. | C | [Imou HA solution page](https://open.imoulife.com/book/07-solutions/01.home-assistant.html), [pyimouapi `openapi.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/openapi.py) |
| Credentials | `appId` + `appSecret` from Console → My App → App information | C | [Imou HA solution page](https://open.imoulife.com/book/07-solutions/01.home-assistant.html), [imou_life README](https://github.com/user2684/imou_life#readme) |
| Request format | `POST` JSON `{system:{ver:"1.0", appId, time, nonce, sign}, params:{token, ...}, id:<uuid>}` | C | [pyimouapi `openapi.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/openapi.py) |
| Signature | `sign = md5("time:<t>,nonce:<n>,appSecret:<secret>")` (lowercase hex). The sign must be redacted in logs, because it allows an offline attack on the secret. | C | same |
| Token | `/openapi/accessToken` → `accessToken`; expiry error `TK1002` → refresh | C | same, [pyimouapi `const.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/const.py) |
| Device list | `/openapi/listDeviceDetailsByPage` (page, pageSize) → devices, channels, `deviceAbility` / `channelAbility` strings | C | [pyimouapi `const.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/const.py), [Imou paged device detail](https://open.imoulife.com/book/05-api/03.device/04.detail-page.html) |
| Bind device | `/openapi/bindDevice` (deviceId + device `code`, i.e. the safety code). The device must be bound to, or shared with, the developer's account. | C | [pyimouapi `openapi.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/openapi.py), [imou_life README](https://github.com/user2684/imou_life#readme) |
| Live, HLS | `bindDeviceLive(deviceId, channelId, streamId 0=HD main / 1=SD sub, liveMode cdn\|proxy)` → `streams[].hls`; `getLiveStreamInfo` to read an existing one; `unbindLive` to delete | C | [bindDeviceLive](https://open.imoulife.com/book/05-api/06.live/02.bindDeviceLive.html), [Live API index](https://open.imoulife.com/book/05-api/06.live/summary.html) |
| Live, RTMP / FLV | `createDeviceRtmpLive`, `createDeviceFlvLive` (FLV also does playback) | C | [Live API index](https://open.imoulife.com/book/05-api/06.live/summary.html) |
| Live, cloud RTSP | `getStreamUrl` (short-lived cloud RTSP) and `createVideoDownloadStreamUrl` (temporary RTSP, **encrypted in the response**). Error `LV1006`: "Same RTSP source can bind only once per day". | C | [pyimouapi `device.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/device.py), [Live API index](https://open.imoulife.com/book/05-api/06.live/summary.html), [bindDeviceLive](https://open.imoulife.com/book/05-api/06.live/02.bindDeviceLive.html) |
| Stream codecs | Cloud live is H.264 + AAC | C | [Imou cloud live concepts](https://open.imoulife.com/book/02-concepts/12.live.html) |
| Live URL is a bearer secret | "Anyone with the generated live link can directly view the camera video". URLs expire. | C | [bindDeviceLive](https://open.imoulife.com/book/05-api/06.live/02.bindDeviceLive.html), [Cloud live guide](https://open.imoulife.com/book/03-guides/03.av/01.cloud-live.html) |
| Talk / web player | `getKitToken` for web preview, two-way talk and PTZ (SDK player) | C | [Cloud live guide](https://open.imoulife.com/book/03-guides/03.av/01.cloud-live.html) |
| PTZ move | `/openapi/controlMovePTZ(deviceId, channelId, operation, duration ms)`; operation `0` up, `1` down, `2` left, `3` right, `4`–`7` diagonals, `8` zoom in, `9` zoom out, `10` stop. Needs PT/PTZ ability. | C | [controlMovePTZ doc](https://open.imoulife.com/book/http/device/operate/controlMovePTZ.html), [pyimouapi `device.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/device.py) |
| PTZ absolute | `controlLocationPTZ` (h, v in −1..1, zoom 0..1). Chinese `controlPTZ` has move speeds −8..8 and `locate`. | C | [controlLocationPTZ doc](https://open.imoulife.com/book/en/http/device/operate/controlLocationPTZ.html), [controlPTZ (CN)](https://open.imou.com/document/pages/74daa7/) |
| PTZ presets | No preset API in the classic set; newer IoT `getCollection` / `turnCollection` ("collection points") in pyimouapi | C (pyimouapi) / R (imou_life: "Presets are not apparently supported") | [pyimouapi `const.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/const.py), [imou_life README](https://github.com/user2684/imou_life#readme) |
| Snapshot | `/openapi/setDeviceSnapEnhanced` → image URL to download | C | [pyimouapi `device.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/device.py) |
| Playback | `createDeviceRecordHls` (local SD or cloud range), `createDeviceFlvLive` playback mode | C | [Live API index](https://open.imoulife.com/book/05-api/06.live/summary.html) |
| Events | `/openapi/setMessageCallback` (push to your HTTPS webhook). Changes are limited to about 10 per day; the server's requests are malformed, so a reverse proxy is needed. | C (endpoint) / R (limits, quirks) | [pyimouapi `const.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/const.py), [imou_life README](https://github.com/user2684/imou_life#readme) |
| Sleeping devices | `wakeUpDevice`; error `DV1030` device sleeping | C | [pyimouapi `const.py`](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api/blob/main/pyimouapi/const.py) |
| Free quota | Per month: 30,000 API requests, 30,000 pushes, 2 GB media flow; resets on the 1st | C | [Imou price page](https://open.imoulife.com/price) |
| Paid usage | $0.02 / 10k requests, $0.01 / 10k pushes, $0.25 / GB media; prepaid balance | C | [Imou price page](https://open.imoulife.com/price) |
| Rate limits | `OP1013` total call limit, `OP1014` daily per-interface limit; imou_life cites "20000 calls per day" (conflicts with the monthly figure above) | C (codes) / R (numbers) | [bindDeviceLive](https://open.imoulife.com/book/05-api/06.live/02.bindDeviceLive.html), [imou_life README](https://github.com/user2684/imou_life#readme) |
| Device licences | About **5 devices per developer account**; more give `FL1001 Insufficient remaining available licenses`. Workarounds: a second account, or a balance top-up. | R | [imou_life README](https://github.com/user2684/imou_life#readme), [HA community thread](https://community.home-assistant.io/t/imou-life-cloud-integration/462439?page=6) |
| Personal account viability | Individuals sign up at open.imoulife.com with their Imou Life login (HA and Gladys guides assume this). Fine for the owner's own cameras; each end user would need their own appId/appSecret (BYO-key model). ToS for redistributing one shared appId was **not reviewed**. | R / U | [Gladys Imou Life doc](https://gladysassistant.com/docs/integrations/external/imou-life/), [imou_life README](https://github.com/user2684/imou_life#readme) |

**For CamDeck:** the Open Platform is documented and official, so it is allowed
under AGENTS.md. Its HTTP+JSON shape suits an **out-of-process bridge**, whether
in Python (reusing MIT pyimouapi) or in Rust. Video comes back as HLS/FLV/RTMP
(or encrypted short-lived RTSP), which costs media quota (2 GB free per month is
only a few hours of HD). Use the cloud for **control, metadata, events and
off-LAN viewing**, and prefer local RTSP for video on the LAN. appId/appSecret
and safety codes go to the Windows Credential Manager, never to logs; redact
`sign` and `token` the way pyimouapi does.

## 5. Open-source references and licences

| Project | What it is | Licence | Use for CamDeck | Source |
|---|---|---|---|---|
| Imou-OpenPlatform/Py-Imou-Open-Api (`pyimouapi`) | Official async Python client for the Open Platform | MIT | Reference for signing, endpoints and errors; could run inside a Python bridge | [repo](https://github.com/Imou-OpenPlatform/Py-Imou-Open-Api) |
| Imou-OpenPlatform/Imou-Home-Assistant | Official HA integration (HACS) | MIT | Feature/ability mapping reference | [repo](https://github.com/Imou-OpenPlatform/Imou-Home-Assistant) |
| HA core `imou` (2026.10+) | Core integration by @Imou-OpenPlatform, cloud polling, `pyimouapi==1.4.4` | Apache-2.0 | Reference | [manifest](https://github.com/home-assistant/core/blob/dev/homeassistant/components/imou/manifest.json) |
| user2684/imouapi + imou_life | Community client + HA integration (PTZ move/locate, limits documented) | MIT / MIT | Limits and quirks reference | [imouapi docs](https://user2684.github.io/imouapi/modules/api/), [imou_life](https://github.com/user2684/imou_life) |
| rroller/dahua | HA integration for Dahua local HTTP API, RTSP, DHDiscover, events | MIT | Best reference for `/cgi-bin/`, Digest, `ptz.cgi`, snapshot quirks, discovery | [repo](https://github.com/rroller/dahua) |
| tchellomello/python-amcrest | Dahua/Amcrest HTTP API client | **GPL-2.0** | Read only; **do not copy code** | [repo](https://github.com/tchellomello/python-amcrest) |
| AlexxIT/go2rtc | Streaming server; RTSP + `onvif://` sources, PTZ, many brands | MIT | Architecture reference for multi-brand streaming | [repo](https://github.com/AlexxIT/go2rtc) |
| FalkTannhaeuser/python-onvif-zeep | ONVIF client | MIT | ONVIF call reference | [repo](https://github.com/FalkTannhaeuser/python-onvif-zeep) |
| mcw0/DahuaConsole | Research tool for Dahua debug console / DHIP | MIT | **Do not use**: reverse-engineered proprietary protocol (AGENTS.md) | [repo](https://github.com/mcw0/DahuaConsole) |

## 6. Proposed common capability model (EZVIZ + Imou)

The capabilities come from AGENTS.md: live, ptz, snapshot, audio, playback,
discovery, events. Each provider reports per device which capabilities it
supports, plus sub-flags, after probing. The UI only sees capabilities, never
brands.

```
Capability            Sub-features (probed per device)
live                  streams: [main, sub, (extra)], codec, has_audio
ptz                   continuous{pan,tilt,zoom}, stop, presets{list,goto,set,clear},
                      absolute, relative, speed_range
snapshot              jpeg
audio                 listen (in stream), talk (two-way)
playback              sources: [sd, cloud], by time range
discovery             method: ws-discovery | cloud-list
events                motion, human, ..., transport: onvif-pullpoint | cloud-push
```

### Mapping per brand and protocol

Legend: **L** = local, in-process; **B** = cloud bridge, out of process; status
is as above.

| Capability | EZVIZ (e.g. H8c) | Imou (Ranger / Cruiser / Bullet) | Shared code path |
|---|---|---|---|
| live main | **L** RTSP `rtsp://admin:<verification code>@<ip>:554/ch1/main` (or `/h264/ch1/main/av_stream`, `/Streaming/Channels/101`); RTSP off by default (R: [EZVIZ C6N support](https://support.ezviz.com/product/c6n/9046), [VisioForge EZVIZ](https://www.visioforge.com/help/docs/dotnet/camera-brands/ezviz/), [cctv-database](https://www.cctv-database.com/rtsp/ezviz/)). **B** `/api/lapp/live/address/get` protocol 1 ezopen, 2 HLS, 3 RTMP, 4 FLV (C: [EZVIZ live address](https://open.ys7.com/help/en/534)) | **L** RTSP `/cam/realmonitor?channel=1&subtype=0` (R, §1). **B** `bindDeviceLive` streamId 0 (C, §4) | One RTSP provider with per-brand **URL templates** |
| live sub | **L** `/ch1/sub` (R, same sources) | **L** `subtype=1` (R) / **B** streamId 1 (C) | same |
| ptz continuous + stop | **L** ONVIF on H8c needs firmware ≥ V5.3.8 build 2308xx (R: [EZVIZ RTSP/ONVIF guide](https://www.cctvmanuals.com/2026/02/15/enable-disable-rtsp-ezviz-camera/), [ezviz-ptz](https://github.com/mabbas007/ezviz-ptz)). **B** `/api/lapp/device/ptz/start` direction 0–11, speed 0–2, then stop (C: [EZVIZ PTZ start](https://open.ys7.com/help/en/479)) | **L** ONVIF `ContinuousMove`/`Stop` (R, §2); Dahua `ptz.cgi` only if CGI exists (C). **B** `controlMovePTZ` op 0–10 + duration (C, §4) | One ONVIF PTZ module; cloud bridges map `start/stop` onto their move APIs (Imou: move with a duration, then op 10 stop) |
| ptz presets | **B** preset add/move/clear (R: listed in [ezviz-openapi-rs](https://github.com/Zakarialabib/ezviz-openapi-rs), official page not found); ONVIF presets U | ONVIF presets unreliable (R); `ptz.cgi GotoPreset` (C, Dahua); **B** collection points (C, pyimouapi) | Optional sub-flag, hidden when not probed OK |
| ptz absolute/relative | U | ONVIF RelativeMove **not** supported on Ranger 2C (R); **B** `controlLocationPTZ` absolute (C) | Optional sub-flag |
| snapshot | **L** ONVIF `GetSnapshotUri` (U for H8c), else a frame from RTSP; **B** capture API (R: [ezviz-openapi-rs](https://github.com/Zakarialabib/ezviz-openapi-rs)) | **L** `/cgi-bin/snapshot.cgi` only with CGI (R: [iSpy](https://www.ispyconnect.com/camera/imou)); else a frame from RTSP; **B** `setDeviceSnapEnhanced` (C) | **Default: decode one keyframe from the RTSP sub stream**, which works on every brand |
| audio listen | In the RTSP stream (codec U per model) | In the RTSP stream, AAC reported (R) | Generic decoder (AAC + G.711 A/µ) |
| audio talk | ONVIF backchannel U; cloud via the EZVIZ SDK (proprietary, excluded) | Dahua `audio.cgi postAudio` only with CGI (C: rroller `AUDIO_POST_PATH`); ONVIF backchannel U; **B** `getKitToken` web player only (C) | Defer. ONVIF Profile T backchannel is the only brand-neutral option; probe it. |
| playback | **B** live/address `type=2` local SD or `3` cloud (C: [EZVIZ live address](https://open.ys7.com/help/en/534)); ONVIF Profile G U | **B** `createDeviceRecordHls` / FLV (C); ONVIF Profile G U | Cloud bridges at first; local Profile G later, if probes show it |
| discovery | **L** WS-Discovery (C spec; works only with ONVIF on). **B** device list | **L** WS-Discovery (C spec). DHDiscover 37810 (policy question, §3). **B** `listDeviceDetailsByPage` (C) | One WS-Discovery module; brand chosen by ONVIF `GetDeviceInformation.Manufacturer` |
| events | ONVIF PullPoint U; **B** alarm APIs (R) | ONVIF events U; Dahua `eventManager.cgi` only with CGI (C, rroller); **B** `setMessageCallback` push (C) | ONVIF PullPoint in-process; cloud push in the bridge |

### Design conclusions

1. **Build one generic in-process provider first: RTSP + ONVIF.** With
   per-brand URL templates (EZVIZ `/ch1/main|sub`, Dahua/Imou
   `/cam/realmonitor?...subtype=0|1`, Hikvision `/Streaming/Channels/101|102`) and
   WS-Discovery, it covers EZVIZ H8c and most Imou mains-powered models with zero
   cloud traffic.
2. **Capabilities are probed, not assumed per brand.** Imou firmwares differ a
   lot: CGI may be present or absent, ONVIF PTZ may be full, partial or missing.
   Store the probe result per device.
3. **Cloud bridges (EZVIZ Open Platform, Imou Open Platform) are optional
   add-ons** for battery/cloud-only devices, presets, playback and push events.
   Both use the BYO appKey/appId model and have quotas, so they are not the
   default path for video.
4. **Snapshot = RTSP keyframe by default** removes the need for brand-specific
   snapshot code.

## Open questions

| # | Question | Who |
|---|---|---|
| 1 | May CamDeck use the undocumented-but-local Dahua `DHDiscover` (UDP 37810)? Recommendation: no, WS-Discovery only. | Owner (policy) |
| 2 | Is shipping a cloud bridge where each user brings their own Imou appId/appSecret acceptable under the Imou Open Platform ToS? ToS not reviewed. | Owner / lawyer |
| 3 | Audio codec, ONVIF backchannel, `GetSnapshotUri`, Profile G on actual Ranger/Cruiser firmware | Measure on a device when one is available |
| 4 | Exact current device-licence cap on a free developer account (reports say 5; the site once said 10) | Check in the Imou console |
