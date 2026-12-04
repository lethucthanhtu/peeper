# Camera provider survey: which ecosystems to add next (2026-12-04)

Goal (owner): "one app that views cameras from many apps, the way Beeper unifies
chats". Today Peeper has three providers: EZVIZ (cloud bridge), Imou (Open API bridge,
each user's own appKey) and `lan` (generic RTSP/ONVIF, in-process).

Method and limits. Public pages only; nothing was signed up for or logged in to; nothing
was installed. The search tool failed for most vendor queries, so most claims come from
fetched primary pages (Home Assistant integration docs, GitHub READMEs and releases,
vendor docs). Every claim carries a URL. Items I could not check are listed in
"Not verified" at the end. Treat those as open questions, not as "no".

Terminology: a **LAN profile** is an in-process extension of the `lan` provider
(per `AGENTS.md`: documented local HTTP APIs run in-process). A **bridge** is an
out-of-process JSON-RPC provider built on `camdeck-bridge-sdk` (ADR-0002, ADR-0018).

## 1. Summary and ranking

Vietnam market evidence (all that I found):

- The Ministry says 16 M+ cameras were imported in five years, 96.3% from China;
  popular brands: HikVision, Ezviz, Dahua, iMou, KBVision, Xiaomi.
  https://vnexpress.net/hon-96-camera-giam-sat-tai-viet-nam-la-tu-trung-quoc-4785864.html
  and https://e.vnexpress.net/news/news/surveillance-cameras-proliferate-most-imported-from-china-4783072.html
- Dahua and Hikvision "and their subsidiaries" hold about 90% of the market (a May 2024
  Vietnamnet/Ministry panel quoted by the BBC). Ezviz is Hikvision's consumer brand and
  Imou is Dahua's. The same article cites Metric e-commerce data for Apr 2023-Mar 2024:
  Imou, Ezviz, Yoosee, Fnkvision and TP-Link were among the best sellers; the top shop
  sold mainly Imou. https://bbc.com/vietnamese/articles/cj777041er2o
- KBVision is described by Vietnamese retailers as a Dahua-group brand and the second
  best seller after Hikvision (retailer claim, not independent):
  https://lapcamerafpt.vn/bang-bao-gia-camera-kbvision . Its Wi-Fi line is "KBone",
  with its own app: https://kbvisionvietnam.com/tai-phan-mem-kbone.html

Consequence: the Hikvision and Dahua families (including the OEM brands KBVision,
Hiwatch, Ezviz, Imou) cover most of the Vietnamese installed base, and almost all of
those devices speak RTSP, ONVIF and a documented local HTTP API. The biggest win is
therefore **better local support, not more clouds.**

### Top 6 (ranked by Vietnam share x feasibility x free)

| # | Ecosystem | Path | Fit | Effort | Why |
|---|---|---|---|---|---|
| 1 | **Hikvision / Hiwatch** (incl. NVR/DVR) | Local: RTSP + ONVIF + ISAPI | LAN profile | M | Largest share; zero cost; ISAPI adds events, SD playback, presets; RTSP/ONVIF already work today |
| 2 | **Dahua / KBVision / KBone** (non-Imou-cloud) | Local: RTSP + ONVIF + Dahua CGI | LAN profile | M | Second-largest share; same cost profile; KBVision is the Vietnam-specific brand |
| 3 | **Yoosee / XMEye / ICSee / V380 class** (XiongMai and similar) | Local: ONVIF (port 5000) + RTSP + DVRIP | LAN profile | S-M | Top e-commerce seller; many are cloud-first, so the local path is the only free one |
| 4 | **TP-Link Tapo** | Local: ONVIF + RTSP; optional `pytapo` protocol for PTZ/events | LAN profile first, bridge later | S (LAN), M (events) | Top e-commerce seller; official local toggle; newer firmware needs cloud password |
| 5 | **Reolink** | Local: RTSP + ONVIF + CGI (`reolink_aio` as spec) | LAN profile | M | Easiest and best documented; Vietnam share unknown, so ranked below the Vietnam-heavy ones |
| 6 | **Xiaomi / Mi Home cameras** | Cloud-keyed P2P, via a go2rtc sidecar | Bridge (sidecar) | L | Xiaomi is in the Ministry brand list, but the path needs a Mi account login (captcha possible) and a per-model P2P stack |

Not in the top 6 and why: Ring, Arlo, Blink, Eufy, Nest, Wyze have no Vietnam data and
every cloud path is unofficial or paid (details in section 3); Yi needs a firmware flash;
Vivotek has little adoption evidence; Tuya-based cameras are cloud-only.

### Suggested order

1. **Presets first (days, no new code paths):** add `hikvision`, `kbvision`, `tapo`,
   `reolink`, `yoosee` rows to `src/camdeck-lan/presets.toml`. Today
   `suggest_preset("hikvision")` maps to the `ezviz-h8c` preset
   (`src/camdeck-lan/src/presets.rs`, tests at `suggest_preset("hikvision")`), which is
   a coincidence of identical paths, with EZVIZ-specific hint text.
2. **Hikvision ISAPI + Dahua CGI "dialects"** on the LAN device (events, SD playback,
   settings), together with the generic LAN events and playback gaps (section 5).
3. **Multi-channel NVR devices** (section 5, gap G1) - needed before 1 and 2 are really
   useful in Vietnam, where DVR/NVR installs are common.
4. **Tapo** (ONVIF now; `pytapo`-style protocol later), then **Reolink**.
5. **Yoosee/XMEye (DVRIP)**.
6. **Xiaomi via go2rtc sidecar**, only after a decision on the login-and-captcha UX.

## 2. Per-brand findings (top 6 and the rest of the requested list)

Legend for features: L = live, P = playback, Z = PTZ/presets, E = events with
snapshots, A = two-way audio, B = battery wake.

### 2.1 Hikvision (Hiwatch, Hik-Connect)

- **Local**: RTSP is on by default at port 554, main stream
  `/Streaming/Channels/101`, sub stream `/102`; digest/basic auth.
  https://supportusa.hikvision.com/support/solutions/articles/17000129022-do-you-have-an-example-showing-the-format-for-getting-a-rtsp-stream-from-a-camera-
  ONVIF must be enabled in the camera web UI (Configuration > Network > Advanced
  Settings > Integration Protocol, tick Enable ONVIF, add an ONVIF user), per
  third-party guides: https://cctvplanner.io/rtsp-url/hikvision ,
  https://lokieye.com/guides/cameras/hikvision . Credentials are the camera's own admin
  or a user created in its web UI (a camera account, not the Hik-Connect cloud account).
- **Cloud**: Hik-Connect OpenAPI is a partner platform (registration)
  https://open.hikvision.com/ ; I did not verify any free individual tier. Treat cloud
  as unavailable for a free-to-the-end-user app.
- **Library / HA**: `pyHik` (MIT, Python) https://github.com/mezz64/pyHik , used by the
  official HA integration (event sensors) https://www.home-assistant.io/integrations/hikvision/
  . HA notes event sensors need a user with specific permissions (some devices admin).
  `tomasbedrich/hikconnect` exists for doorbells via the Hik-Connect cloud
  https://github.com/tomasbedrich/hikconnect (licence and activity not checked).
- **Features (local)**: L yes (RTSP). Z yes (ONVIF PTZ already in Peeper; ISAPI adds
  presets/patrols: https://ipcamtalk.com/threads/hikvision-api.63079/ ). P: ISAPI
  recording search plus RTSP replay is a documented integration pattern (Hikvision
  "ISAPI playback integration guide", cited via
  https://id.scribd.com/document/694195159/Perimeter-Protection-NVR-Integration-Solution );
  not tested by me. E: ISAPI alert stream (what `pyHik` uses). A: ONVIF backchannel
  or ISAPI two-way audio, model-dependent (not verified). B: not applicable to mains
  cameras.
- **Cost**: free. **Legal**: local protocols on the user's own device; no ToS issue
  found; the ISAPI manuals are distributed by Hikvision to partners (I did not verify
  the redistribution terms, so implement from observed behaviour and public guides, not
  from the partner PDF).
- **Fit**: LAN profile. Same in-process HTTP machinery as `camdeck-lan` ONVIF; no
  vendor login, no secrets beyond the camera password.

### 2.2 Dahua / KBVision / KBone (Dahua-branded and OEM)

(Imou, Dahua's consumer brand, is already supported through its cloud bridge.)

- **Local**: RTSP `rtsp://<ip>/cam/realmonitor?channel=1&subtype=0` (already in
  `presets.toml` as `dahua-imou`); ONVIF Profile S/T. Default pattern cited via the
  go2rtc README https://github.com/AlexxIT/go2rtc and the HA Amcrest page
  https://www.home-assistant.io/integrations/amcrest/ .
- **Cloud**: DMSS/Dahua cloud API: not verified. Imou Open Platform needs the user's own
  App ID/secret and has a free quota that HA says is 30,000 requests/month per App ID;
  HA's docs estimate a 2-minute poll of one device already exceeds it
  https://www.home-assistant.io/integrations/imou/ . (Relevant to the existing Imou
  bridge, see gap G6.)
- **Library / HA**: `python-amcrest` (GPL-2.0, covers Dahua cameras and NVRs)
  https://github.com/tchellomello/python-amcrest ; HA Amcrest integration (local HTTP
  API) https://www.home-assistant.io/integrations/amcrest/ . GPL-2.0 means: use it as a
  reference for the public CGI surface, do not copy code into an MIT-licensed app
  (`ui/about.rs` lists the MIT licence).
- **Features (local)**: L, Z, snapshot via CGI, E via the CGI event stream, A via
  ONVIF Profile T (go2rtc shows an IPC-K42 example), P via CGI file search or RTSP
  replay (not verified end to end).
- **KBVision/KBone**: retailer pages say KBVision is made in the Dahua group and
  Wi-Fi models are "KBone" with a KBone app. I could not fetch a vendor spec, so
  whether KBone Wi-Fi cameras enable ONVIF/RTSP by default is **not verified**.
- **Cost / legal**: free; local only. **Fit**: LAN profile (the existing
  `dahua-imou` preset already proves the URL path).

### 2.3 Yoosee / XMEye / ICSee / V380 class

- Yoosee cameras with a standard stream use ONVIF on port 5000, user `admin`, and an
  RTSP/ONVIF password that the user sets in the Yoosee app; battery models often skip
  it. https://business.yoosee.com/blog/yoosee-home-assistant-setup ,
  https://litmusnvr.com/yoosee-pc , https://business.yoosee.com/blog/onvif-android-ip-camera-viewer
  (the first and third are vendor-run marketing blogs; treat as indicative).
  A HACS integration over ONVIF/RTSP exists https://github.com/victorbillyph/Yoosee-hacs-integration
  (licence and activity not checked).
- go2rtc has a `dvrip` source for NetSurveillance/Sofia (XMEye SDK) cameras
  https://github.com/AlexxIT/go2rtc ; which VN brands use DVRIP is **not verified**.
- Evidence of popularity: BBC/Metric (section 1). Cloud storage is a paid upsell in
  these apps, so the free local stream is what Peeper would use.
- **Fit**: LAN profile (ONVIF + RTSP). DVRIP only if ONVIF coverage proves too thin.

### 2.4 TP-Link Tapo

- **Local**: RTSP 554, ONVIF 2020; enable "Third-Party Compatibility" in the Tapo app and
  create a Camera Account (separate from the cloud account), per the `pytapo` docs
  https://github.com/JurajNyiri/pytapo . Newer firmware (for example C200 5.0) needs a
  newer login that uses the TP-Link cloud password for the control API (same source).
- **Library / HA**: `pytapo` (MIT, Python) https://github.com/JurajNyiri/pytapo ; HA
  "Tapo Control" HACS integration (Apache-2.0, release 7.3.13 on 2026-11-27)
  https://github.com/JurajNyiri/HomeAssistant-Tapo-Control ; go2rtc `tapo` source with
  two-way audio https://github.com/AlexxIT/go2rtc .
- **Features**: L via RTSP; Z via ONVIF; E and settings via the pytapo control API;
  A via go2rtc/ONVIF backchannel; battery models need the vendor hub (not verified).
- **Risk**: the control API is reverse-engineered (unofficial); lockout thresholds
  after failed logins are **not verified**. Use ONVIF/RTSP only until that is checked.
- **Cost**: free. **Fit**: LAN profile; a `tapo` preset plus the camera-account hint.

### 2.5 Reolink

- **Local**: RTSP is off by default on many models, must be enabled; main
  `/Preview_01_main`, sub `/Preview_01_sub`; ONVIF/CGI on standalone models; battery
  cameras need a Home Hub/NVR. https://support.reolink.com/hc/en-us/articles/900000617826-Which-Reolink-Products-Support-CGI-RTSP-ONVIF/
- **Library / HA**: `reolink_aio` (MIT, Python 3.11+, release 0.23.2 on 2026-11-23,
  described as officially authorised by Reolink) https://github.com/starkillerOG/reolink_aio ;
  official HA integration https://www.home-assistant.io/integrations/reolink/ .
- **Features**: L, Z, snapshot, E via TCP push/webhook/ONVIF, settings via CGI.
- **Cost**: free. **Fit**: LAN profile (CGI dialect) after the generic gaps are closed.
  Vietnam share: no data.

### 2.6 Xiaomi / Mi Home cameras

- Stock firmware has no RTSP. go2rtc's Xiaomi source streams via the vendor P2P stack
  but needs the Mi account login to fetch keys, sometimes with email/SMS/captcha, and
  internet on every connect. https://github.com/AlexxIT/go2rtc (internal/xiaomi README)
  The v1.10.0 release notes (2026-11-29) show active fixes: cloud login after
  verification, CS2 P2P keepalive, battery cameras behind a hub.
  https://github.com/AlexxIT/go2rtc/releases
- `python-miio` is GPL-3.0 https://github.com/rytilahti/python-miio (reference only).
- **Features (via go2rtc)**: L, A. P, Z, E: not verified.
- **Legal**: unofficial protocol; account use; ToS not verified. Per `AGENTS.md`
  private unofficial APIs are allowed for this private app, but the account-login UX
  and lockout risk make it a late candidate.
- **Fit**: bridge or sidecar (go2rtc, MIT, Windows binary available).

### 2.7 The remaining requested brands

| Brand | Local | Official cloud | Libraries / HA | Verdict |
|---|---|---|---|---|
| **Eufy** | RTSP toggle on camera2, indoor and solo models only | none found | `eufy-security-client` (MIT) archived 2026-09-12; successor `mega-yfue/eufy-sdk` (Apache-2.0, Node >= 24.5) https://github.com/bropat/eufy-security-client , https://github.com/mega-yfue/eufy-sdk | skip: captcha/2FA, cloud/P2P, library churn |
| **Wyze** | RTSP firmware per model; P2P via bridge | official per-user API key (valid 1 year; token 2 days) https://support.wyze.com/hc/en-us/articles/16129834216731 | `docker-wyze-bridge` (AGPL-3.0, pushed 2026-12-03) https://github.com/mrlt8/docker-wyze-bridge ; go2rtc `wyze` | skip for now: AGPL, no VN data |
| **Ring** | none found | no public API found | `ring-client-api` (MIT, TS, pushed 2026-12-03) https://github.com/dgreif/ring ; go2rtc `ring` | skip: unofficial, no VN data |
| **Arlo** | none verified | none found | `pyaarlo` (LGPL-3.0, beta) https://github.com/twrecked/pyaarlo | skip |
| **Blink** | none found | none found | `blinkpy` (MIT) https://github.com/fronzbot/blinkpy | skip: snapshots/clips only |
| **Google Nest** | legacy cams RTSP only in the Nest app; others WebRTC only | SDM API, one-time US$5 per Google account for Device Access https://developers.google.com/nest/device-access/registration | HA `nest` https://www.home-assistant.io/integrations/nest/ ; go2rtc `nest` | skip: fee, WebRTC, 2026-27 retirements (HA docs: legacy `sdm-prod` topics end 2026-11-30, Nest app retires 2027-01-25) |
| **Yi / Kami** | no RTSP on stock firmware; `yi-hack-v4` custom firmware adds it (GPL-3.0) https://github.com/roleoroleo/yi-hack-v4 | not found | yi-hack | skip: needs a firmware flash, so not "free and safe" for an end user |
| **Vivotek** | RTSP `live.sdp`; HA integration (~85 installs) https://www.home-assistant.io/integrations/vivotek/ | not found | HA core | no dedicated provider; works via generic RTSP/ONVIF |
| **Tuya-based cameras** | varies | Tuya IoT platform account | HA Tuya (cloud) https://www.home-assistant.io/integrations/tuya/ | skip: cloud only |
| **Viettel / VNPT / FPT camera, Hanwha, Ebitcam, Wansview, Carecam** | not verified | not verified | none checked | unknown: first test whether ONVIF/RTSP is exposed |

### 2.8 go2rtc as a sidecar

MIT; latest release v1.10.0 (2026-11-29); Windows binary is published;
HTTP API on :1984, RTSP on :8554, WebRTC on :8555; it can re-serve any source as
`rtsp://127.0.0.1:8554/<name>`. Sources include rtsp, onvif, homekit, nest, ring, tapo,
tuya, wyze, xiaomi, kasa, dvrip, isapi, exec, ffmpeg.
https://github.com/AlexxIT/go2rtc , https://github.com/AlexxIT/go2rtc/blob/master/internal/api/README.md

- Good: it turns proprietary P2P/cloud video into plain RTSP, which Peeper's existing
  `SourceDescriptor::Rtsp` already plays. One sidecar bridge could cover Xiaomi, Tapo
  audio, Wyze, Ring and Nest *media*.
- Limits: the README I read documents no events, playback or PTZ for those sources;
  localhost requests skip HTTP auth and `exec` runs commands, so a sidecar must bind to
  127.0.0.1, disable `exec`, and use random ports; it inherits every vendor's breakage.
- Recommendation: use it only for the Xiaomi class (#6), as an optional downloaded
  component, not as the architecture for the top five.

## 3. Cost, legal and risk

| Path | End-user cost | Legal/ToS | Main risk |
|---|---|---|---|
| Local RTSP/ONVIF/ISAPI/CGI on the user's own device (1-5) | none | low: user's own device and credentials | camera toggle (RTSP/ONVIF) must be switched on in the vendor app or web UI; firmware quirks |
| Imou Open API (existing) | free quota only: 30,000 requests/month per App ID (HA docs) | official API, each user's own key | polling can exhaust the quota |
| Unofficial cloud APIs (Xiaomi, Tapo control, Ring, Arlo, Blink, Eufy) | none | ToS not reviewed for any vendor; library READMEs state they are unofficial | account lockout, captcha/2FA, breakage on vendor change |
| Paid/partner (Hik-Connect OpenAPI, Nest SDM) | partner or fee | contract | not free for the end user |

No vendor Terms page was read, so none of the above is a legal opinion; `AGENTS.md`
already records the owner's decision that private use of unofficial APIs is allowed
but outward-facing steps need escalation.

## 4. Fit with Peeper's provider model

Read: `src/camdeck-core/src/traits.rs`, `caps.rs`, `source.rs`; `docs/adr/0002`,
`0006`, `0016`, `0018`; `src/camdeck-bridge/src/proto/methods.rs`;
`src/camdeck-bridge-imou/bridge.toml`; `src/camdeck-lan/`.

- `Provider` / `Device` / capability sub-traits (`LiveStream`, `Ptz`, `Snapshot`,
  `Playback`, `Events`, `QuickControls`, `CameraSettings`, `Maintenance`, ...) are
  brand-blind (`traits.rs:110-367`). A new brand only needs a source descriptor plus
  the optional capabilities it has.
- ADR-0002 settles the split: standard protocols in-process, proprietary or cloud
  brands out of process. All of the top five are standard local protocols with
  documented local HTTP APIs, so they are **LAN profiles**, not bridges. Only Xiaomi
  (#6) needs a bridge or sidecar.
- A bridge is a folder with `bridge.toml` and an executable (ADR-0018); Imou's manifest
  is eight lines (`src/camdeck-bridge-imou/bridge.toml`). The cost of a new bridge is
  still high until the SDK absorbs the duplicated skeleton (see
  `docs/refactor/health-audit-2026-12.md` section 3).
- The LAN provider today (`camdeck-lan`): `live`, `ptz`, `snapshot` only
  (`src/camdeck-lan/src/device.rs:589-598`); no `playback()`, no `events()` (ADR-0016
  deferred ONVIF PullPoint), `talk` reported false (`device.rs:537-542`).
  Brand knowledge is only RTSP path presets (`src/camdeck-lan/presets.toml`) plus a
  manufacturer-to-preset guess (`presets.rs`).

Proposed shape: keep one `lan` provider, add an internal **dialect** per vendor
selected by preset/ONVIF manufacturer (`hikvision`, `dahua`, `reolink`, `tapo`,
`xmeye`). A dialect supplies optional `Events`, `Playback`, `CameraSettings`,
`Maintenance` implementations over the vendor's local HTTP API, behind the existing
`Device::events()/playback()/...` accessors. The UI stays unchanged.

## 5. Gaps in the provider trait and bridge protocol

| ID | Gap | Evidence | Needed by | Proposed change |
|---|---|---|---|---|
| G1 | **No multi-channel devices.** One device = one stream URL; no parent/channel concept. NVR/DVR recorders (common in Vietnam) expose 4-64 channels | `DeviceInfo` has no parent or channel field (`caps.rs:507-517`); `LiveCaps.streams` lists only main/sub of one camera | Hikvision, Dahua | `DeviceInfo.parent`/`channel`, or one `Provider` device that expands to child devices; discovery via ONVIF profiles or ISAPI/CGI channel list |
| G2 | **LAN has no events.** Events exist only for bridges (ADR-0016 explicitly deferred ONVIF) | `device.rs:589-598` has no `events()`; ADR-0016 "LAN (ONVIF PullPoint) events stay out of scope" | all LAN brands | add an `Events` implementation to LAN devices fed by ONVIF PullPoint, ISAPI alert stream, Dahua CGI event stream; emit `ProviderEvent::Alarm`; keep `EventKind` mapping per dialect (ADR-0019 typed kinds already exist) |
| G3 | **LAN has no playback.** `PlaybackCaps { sd, cloud }` exists but LAN never sets it | `device.rs` has no `playback()`; `caps.rs:302-304` | all LAN brands | ONVIF Profile G search/replay, ISAPI `ContentMgmt` search, Dahua `mediaFileFind`; descriptor stays `rtsp` with start/end in the URL, so the media pipeline needs no change |
| G4 | **No battery/sleep model.** No capability or method for "device is asleep, wake before streaming", no battery level beyond `LowBattery` events | only `EventKind::LowBattery` (`caps.rs:135`); no wake in `methods.rs` | Tapo/Reolink battery, EZVIZ battery (HA has `wake_device`), Xiaomi hub cams | add `Capabilities.power { battery_level, sleeps, wake }`, a `device.wake` method (new protocol 1.4 feature) and a "waking" tile state with a longer open timeout (ADR-0021 failure reasons) |
| G5 | **No generic account-scoped quota/poll hints.** Imou's free quota (30,000/month per App ID) cannot sustain 2-minute polling per device | Imou HA docs; protocol has no quota or poll-budget field | Imou (existing), any keyed cloud | manifest field `poll_budget`/`min_poll_seconds`, and let the bridge say "events by push, not poll" |
| G6 | **Login kinds.** Manifest knows `none | password | captcha_sms | app_key` (`src/camdeck-bridge/src/host/manifest.rs`). Xiaomi needs password + email/SMS verification + captcha | `manifest.rs:26-43` | add a login kind `password_verify` (fields plus a `code`/`image` step, both already exist in `login.*` step types, `docs/bridge-protocol.md` 287-291) |
| G7 | **Descriptor kinds.** `hls`, `flv`, `webrtc-whep` are reserved, never played | `docs/bridge-protocol.md:369`; `source.rs` `Http` is "reserved; v1 media returns NotSupported" | Nest, Tuya, Ring-class (not in the top 6) | no work now; the go2rtc sidecar re-serves RTSP, which the pipeline plays |
| G8 | **Two-way audio over the bridge protocol** is reserved and never called | `audio.talk.open` is [reserved] (`docs/bridge-protocol.md:424`) | Tapo, Xiaomi via go2rtc | implement after LAN ONVIF backchannel (ADR-0017) is confirmed shipped; the LAN comment at `device.rs:537-542` says talk is still reported false, which should be reconciled |
| G9 | **Vendor knowledge hardcoded in presets only.** Preset keys, manufacturer matching and serial rules live in `presets.rs`; the app compares serials in `composition/ptz_routing.rs:36` | `presets.rs` `suggest_preset`; health audit section 3 | all | move presets to a data table with `manufacturer_match`, `dialect`, hint i18n keys (not Vietnamese text inside the TOML) |
| G10 | **Camera account vs cloud account.** Tapo, Reolink, Yoosee and Hikvision need a separate camera account or password, set in the vendor app | per-brand sections | Tapo, Yoosee, Hikvision | preset `hint` keys (i18n) telling the user which toggle to switch; no protocol change |

## 6. Recommended work package (docs only; nothing is scheduled)

1. Presets and hints for Hikvision, KBVision, Tapo, Reolink, Yoosee (data only).
2. LAN device growth: G1 (channels), G2 (events), G3 (playback), with tests against a
   fake camera. These three also help EZVIZ and Imou LAN twins.
3. Dialects: Hikvision ISAPI, then Dahua CGI, then Reolink CGI, then Tapo.
4. Battery wake (G4) before any battery-camera brand.
5. Decide the go2rtc sidecar and login UX (G6) before Xiaomi.

Each step needs its own ADR (`docs/adr/0028-` onward) and, per `AGENTS.md`, tests before
behaviour changes.

## Not verified

- Web search failed for most queries, so no independent market-share figure by brand
  (only the Ministry brand list, the 90% Dahua+Hikvision claim and the Metric
  best-seller list from the BBC article).
- Hikvision: default ONVIF state per model/firmware (guides say it needs enabling);
  Hik-Connect OpenAPI terms; playback/two-way-audio details of ISAPI beyond the cited
  guide.
- Dahua: DMSS cloud API; whether KBone Wi-Fi cameras expose ONVIF/RTSP by default;
  CGI playback and event-stream details; `python-amcrest` last commit date.
- Yoosee/XMEye/ICSee/V380: which models expose ONVIF; licence/activity of the HACS
  integration; Viettel/VNPT/FPT/Hanwha/Ebitcam/Wansview/Carecam.
- Tapo and Reolink: lockout thresholds; Terms of Service text (both Terms URLs returned
  404 to the researcher); Reolink cloud API existence.
- Ring/Arlo/Blink local streams; Eufy successor repo activity; Nest Works-with-Nest
  shutdown date; ToS pages of every vendor.
- go2rtc: events/playback/PTZ coverage per source (README only).
- Whether `device.rs:537-542`'s "talk stays false" comment is stale.
