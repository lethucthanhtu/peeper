# EZVIZ cloud alarms/notifications reconnaissance

Added 2026-11-24 for the V3 notification feature. Scope: how the EZVIZ mobile app learns
about motion/person/sound/doorbell alarms, so `camdeck-bridge-ezviz` can offer an `events`
capability without logging in to a real account or calling the real cloud while writing
this document. Same evidence policy as `docs/recon/ezviz-protocols.md`: **Confirmed**
(read directly in upstream source), **Reported-by-users** (community threads/issue
trackers), **Unknown** (needs a probe against a live account — owner action, later step).

Source: pyEzvizApi by RenierM26, Apache-2.0 (`client.py`, `api_endpoints.py`, `mqtt.py`,
`camera.py`, `utils.py`), read as reference only; no code executed, no account used. Same
non-reproduction rule as `ezviz-protocols.md` §8: the MQTT app key/secret and the exact
sign-on nonce scheme are not reproduced here.

## 1. Two ways the EZVIZ app learns about an alarm

| Path | Transport | Status |
|---|---|---|
| **Poll** `GET /v3/alarms/v2/advanced` (`API_ENDPOINT_ALARMINFO_GET`) | HTTPS, same session as everything else in §8 of `ezviz-protocols.md` | **Confirmed** (endpoint, params) |
| **Poll** `GET /v3/unifiedmsg/list` (`API_ENDPOINT_UNIFIEDMSG_LIST_GET`) | HTTPS | **Confirmed** (endpoint); newer, paged, covers more message types than alarms alone |
| **Push** MQTT over TCP port `1882`, after `POST {pushAddr}/v1/getClientId` then `POST {pushAddr}/api/push/start` | MQTT v3.1.1, plain TCP (not TLS) to a `pushX.ezvizlife.com`-style host taken from `service_urls.pushAddr` in the login token | **Confirmed** (registration flow and ports); **Unknown** whether the push host for this account is reachable/allowed under the owner's current "no real cloud calls while writing this" rule |

### 1.1 Poll: `get_alarminfo`

- `GET /v3/alarms/v2/advanced?deviceSerials=<serial>&queryType=-1&limit=<n>&stype=-1`
  (**Confirmed**, `client.py`). `stype=-1`/`queryType=-1` mean "all types". `limit` is the
  page size pyEzvizApi asks for (it defaults to `1`, i.e. "just the latest").
- Response: `meta.code` 200 on success (same envelope as the rest of the account API,
  `ezviz-protocols.md` §8.4). The alarm list is per-serial; a multi-camera account needs
  one call per device, or the unified list below for all devices at once.
- Retries: pyEzvizApi retries while `meta.code == 500` ("server busy"), up to
  `max_retries` (**Confirmed**).

### 1.2 Poll: unified message list

- `GET /v3/unifiedmsg/list` (**Confirmed** endpoint existence; exact query parameters are
  **Reported-by-users**/inferred from the wrapper signature: `serials` CSV, `s_type` filter,
  `limit` 1..50, `date` `YYYYMMDD`, and `end_time` used as a cursor — the previous
  response's `msgId`, with an empty string meaning "most recent"). This is a cursor-paged
  list, newest first, and is the richer source: alarms, chime presses, doorbell calls and
  device messages share one feed with a `type`/`subtype` discriminator
  (`UnifiedMessageSubtype`, **Unknown** exact integer values without a live account; the
  library exposes them as an enum it does not publish the numbers for in the parts read).
- **Chosen for the bridge's polling path** because it already paginates with a stable
  cursor (`msgId`), unlike `get_alarminfo`'s bare `limit`.
- Request and response as pyEzvizApi `get_device_messages_list` sends and reads them
  (2026-11-26, after the owner's poll failed with "response without a result code"):
  the query carries `stype=92` (its default; the bridge sends it), `limit` and `endTime`.
  The list is a top-level `message` array, else `messages`; the bridge also keeps the
  older `data.list`. `time` is epoch milliseconds (seconds when below 1e11, numeric
  strings allowed), else `ext.alarmStartTime`. The local wall clock comes as `timeStr`
  (`yyyy-MM-dd HH:mm:ss`, no zone), else a text `ext.alarmStartTime`. Some epochs are
  the legacy local-clock form (local wall time encoded as if it were UTC; pyEzvizApi
  `_shared/alarm_time.py::normalize_alarm_time`): when the epoch disagrees with the text
  read in the PC's zone but its own UTC wall clock equals the text (within 120 s), the
  bridge uses the text in the PC's zone at that instant (DST-correct). Text with no epoch
  is read the same way; an epoch with no text is taken as UTC (2026-12-06, the owner's
  UTC+7 start-up toasts). Assumption: the text is the camera's local wall clock. A
  genuine UTC epoch sent with text that is also UTC cannot be told apart from the legacy
  form and is shifted by the PC offset too. If the OS cannot give the PC's zone, the text
  is read as UTC and the bridge logs one warn per process. The picture is `pic`, else the first
  `;`-separated entry of `ext.pics`, else `defaultPic`. A body without `meta.code` or
  `resultCode` falls back to a top-level numeric `status` (gateway error bodies); any
  other shape fails with its top-level key names only, never values.
- Second fix (2026-11-26, owner bug report 4: "HTTP 400, no notifications at all").
  pyEzvizApi `get_device_messages_list` always sends `date` (today's local `YYYYMMDD`
  when the caller passes none; only an explicit `""` drops it) and always sends
  `endTime` (`""` = newest). Its common headers include `lang: en`, which the bridge
  lacked. The bridge now sends exactly `stype=92`, `limit=30`, `date`, `endTime` plus
  `lang`; `tests/http_cloud.rs` asserts every parameter and header. A refused call now
  logs `HTTP <status>, code <meta.code>, <cloud message>`, the message cut to 120
  printable characters with every id-like word (digits, five or more characters, or an
  `@`) replaced by `#`.
- Third fix (2026-11-26, the owner's installed app after the second fix). The cloud
  still answered `HTTP 400, code 400, Failed to convert value of type
  'java.lang.String' to required type 'long'; nested exception is
  java.lang.NumberFormatException` on the very first poll: this region's server parses
  `endTime` as a number, so the empty string pyEzvizApi sends (and a text `msgId`
  cursor) cannot be read. The newest page now leaves `endTime` out; on an HTTP 400 it is
  asked once more with "now" in epoch milliseconds. Later pages send
  `CloudAlarm::page_cursor`: the `msgId` when it is all digits, else the alarm time in
  epoch milliseconds; a text cursor is never sent and paging stops when there is none.
- `endTime` pages **back** to older messages. The old poller stored the newest id it had
  seen and passed it as `endTime`, so every poll after the first read alarms older than
  the newest known one and never saw a new alarm. Polls now ask for the newest page of
  today (and of the previous poll's day after midnight) and page back, at most 6 pages,
  only while a full page holds no alarm the bridge already knows.
- History: the first poll after `events.subscribe` reads the last 7 local days
  (pyEzvizApi `UNIFIEDMSG_LOOKBACK_DAYS`), one `date` per day, paging with `endTime`,
  at most 10 pages in all, and sends each alarm once, including alarms an earlier poll
  stored before anyone subscribed. `events.subscribe` and a successful connect wake the
  poller so the history arrives in seconds, not after the 30 s interval.

#### Where the path broke (bridge → host → centre → toast)

| Stage | Problem | Fix |
|---|---|---|
| Bridge → cloud | `unifiedmsg/list` without `date` and `lang`: HTTP 400, no alarm ever fetched | pyEzvizApi request shape |
| Bridge poller | Cursor passed as `endTime` paged to older alarms; new alarms never fetched | newest page plus bounded page-back |
| Bridge → host | No history: the centre started empty after every restart | 7-day history after subscribe |
| Host provider | Event channel of 64 would drop a history burst (listener lag) | capacity 512 |
| App centre | No dedupe by id; insertion order, not time order | `push` dedupes and sorts by time |
| App toast | Any received alarm toasted, so history would flood toasts | toast only alarms newer than app start |
| App log | Alarm log carried device id (serial) and alarm id at info | debug, kind only |

### 1.3 Push: MQTT (channel 99 / "push")

Three-step handshake (**Confirmed**, `mqtt.py`):

1. `POST {pushAddr}/v1/getClientId` with HTTP Basic auth of a static app key/secret pair
   baked into pyEzvizApi (**not reproduced here**, same rule as the featureCode decision in
   `ezviz-protocols.md` §8) → `{ data: { clientId } }`.
2. `POST {pushAddr}/api/push/start` with `{ appKey, clientId, clientType: 5, sessionId,
   username, token: "123456" }` (the session id and username come from the account login
   token) → `{ ticket }`.
3. Connect to `{pushAddr}:1882` over plain TCP with MQTT v3.1.1, `clientId` as the MQTT
   client id, the static app key as username and the static app secret as password
   (**Confirmed** shape; the `ticket` from step 2 is stored but, per the DeepWiki source
   read, not sent as the MQTT password — the static secret is). Subscribe to
   `{appKey}/#`, QoS 2.
4. Payloads are a proprietary comma-separated `ext` string decoded positionally
   (`EXT_FIELD_NAMES`), **Confirmed** fields include `device_serial` (index 2),
   `alert_type_code` (index 4), `time` (index 1) and `msgId` (index 15). The exact
   `alert_type_code` → human alarm kind table is **Unknown** without a live payload capture
   (pyEzvizApi's mapping was not fully read; reproducing a vendor code table from the
   library's internals would cross into copying the thing we are told not to reproduce, so
   the bridge does not hardcode it — see §3).
5. `pushAddr` is **not** `api*.ezvizlife.com`; it is a separate push domain the account
   token hands back after login (observed name pattern `pushX.ezvizlife.com` in community
   write-ups, **Reported-by-users**; the exact value for the owner's account is **Unknown**
   until a real login is run).

### 1.4 Decision: poll, not push, for v1 of this feature

The bridge polls `/v3/unifiedmsg/list` instead of opening the MQTT channel, for three
reasons that follow directly from the evidence above and from `AGENTS.md`'s "owner allows
private cloud APIs, but reverse engineering is for understanding, not for recreating a
vendor's exact security surface" framing:

1. **Offline-testable.** Polling is an ordinary HTTPS GET, so it fits the existing
   `CloudApi`/`HttpApi`/`FakeApi` seam (`ezviz-protocols.md` §8, `architecture.md` §2.1) and
   the existing wiremock-based test story. MQTT needs a second protocol stack
   (a TCP+MQTT client) inside a crate whose only allowed external deps are
   `reqwest`/`rustls`/`tokio`/`serde`/… (`architecture.md` §2 table) — adding an MQTT crate
   is a workspace-dependency change this task should not make unilaterally.
2. **The MQTT payload decode table is the one piece of pyEzvizApi internals this recon
   could not fully verify from the parts read (`alert_type_code` meanings).** Shipping a
   guessed table risks silently mis-classifying alarms; a guessed poll response field is at
   least self-describing JSON.
3. **Rate budget.** Polling `unifiedmsg/list` every 30–60 s per account is well inside the
   documented personal-tier limits (`ezviz-protocols.md` §5.3: 20 calls/min/device on the
   free trial), unlike a background MQTT connection that stays open for the app's lifetime.

**Follow-up** (recorded, not built here): if the owner later confirms the `pushAddr`/MQTT
handshake against the real account and wants push latency, add a `camdeck-bridge-ezviz`
MQTT client behind a feature flag once the `alert_type_code` table is confirmed from a real
payload capture (never guessed). Until then every `event.alarm` the bridge emits comes from
the poller in §2.

## 2. What the bridge polls and how it maps to `EventKind`

Since v3.1 the kinds are typed and brand-agnostic (`camdeck_core::caps::EventKind`, ADR-0019).
The bridge reads the code from `ext.alarmType` (an object or a JSON string), else
`subType`, else `alertType`; the title from `title`, else `detail`, else `sampleName`.
`camdeck_bridge_ezviz::alarms::classify_kind(code, title)` then applies, in order:

1. the numeric table below;
2. text hints in the code (`camdeck_bridge::proto::alarm_kinds::kind_from_text`);
3. text hints in the title (so a generic code titled "Human detected" becomes `person`);
4. `motion` for the generic codes `""`, `0`, `0000`, `9904`, `2401`;
5. otherwise the raw code, which the app shows as a generic "Alert" with the code in a
   tooltip. Nothing is dropped.

Sources: **C1** = open.ys7 alarm-type list (<https://open.ys7.com/help/en/480>),
**C2** = OpenSDK header `OpenNetStreamDefine.h`
(<http://open.ys7.com/doc/en/pc/_open_net_stream_definel_8_8h.html>),
**C3** = pyEzvizApi (`constants.py`, `intercom_events.py`, `devices/camera.py`),
**I** = inferred from the app's message-filter type names (not seen in a live payload).

| EZVIZ code | Meaning | `EventKind` | Status |
|---|---|---|---|
| 10000 | PIR | `pir` | confirmed (C1, C2) |
| 10001 | Emergency button | `emergency` | confirmed (C1, C2) |
| 10002 | Motion detection | `motion` | confirmed (C1, C2) |
| 10003 | Baby cry | `baby_cry` | confirmed (C1, C2) |
| 10004 | Magnetic contact | `door_contact` | confirmed (C1, C2) |
| 10005 | Smoke detector | `smoke` | confirmed (C1, C2) |
| 10006 | Gas detector | `gas` | confirmed (C1, C2) |
| 10008 | Water leak | `water_leak` | confirmed (C1, C2) |
| 10009 | Emergency button alarm | `emergency` | confirmed (C1) |
| 10010 | PIR alarm | `pir` | confirmed (C1) |
| 10011 | Video tampering | `tamper` | confirmed (C1) |
| 10012 | Video loss | `video_loss` | confirmed (C1) |
| 10013 | Line crossing | `line_crossing` | confirmed (C1) |
| 10014 | Intrusion | `intrusion` | confirmed (C1) |
| 10015 | Face detection | `face` | confirmed (C1) |
| 10016 | Doorbell | `doorbell` | confirmed (C1) |
| 10019 | Open/close detector | `door_contact` | confirmed (C1) |
| 10020 | Scene change | `scene_change` | confirmed (C1) |
| 10021 | Defocus | `tamper` | confirmed (C1) |
| 10022 | Audio exception | `sound` | confirmed (C1) |
| 12021 | Sensor tampered | `tamper` | confirmed (C1) |
| 2701 | Doorbell ring (`subType`) | `doorbell` | confirmed (C3) |
| 2402 | Motion (filter type) | `motion` | inferred (I) |
| 2403 | Person (filter type) | `person` | inferred (I) |
| 2404 | Vehicle (filter type) | `vehicle` | inferred (I) |
| 2405 | Sound (filter type) | `sound` | inferred (I) |
| 10018, 10023-10025 | Curtain, baggage, object removal, parking | `Other(code)` | confirmed codes, no camdeck kind |
| any other | - | `Other(code)` | shown as "Alert" + code |

Text hints (inferred; the H8c titles still need a live check) are lowercase substrings,
e.g. `human`/`person` -> `person`, `vehicle`/`car` -> `vehicle`, `pet`/`animal` -> `pet`,
`crossline`/`tripwire` -> `line_crossing`, `intrusion`/`region` -> `intrusion`,
`ringing`/`visitor`/`intercom` -> `doorbell`, `sdcard`/`storage` -> `storage`,
`battery` -> `low_battery`, `cover`/`shelter` -> `tamper`, `motion` -> `motion`; the full
list is `TEXT_HINTS` in `src/camdeck-bridge/src/proto/alarm_kinds.rs`.
The specific kinds win over the generic ones (the table in `alarm_kinds.rs` is ordered).

### 2.1 Imou

The Imou bridge maps its string message types through the same text hints
(`camdeck_bridge_imou::alarms::classify_kind`); sources: Imou open-platform docs and
Imou-Home-Assistant.

| Imou type | `EventKind` | Status |
|---|---|---|
| `videoMotion`, `md`, empty | `motion` | confirmed |
| `humanDetect` | `person` | confirmed |
| `faceDetect` | `face` | confirmed |
| `crossLine` | `line_crossing` | confirmed |
| `crossRegion` | `intrusion` | confirmed |
| `babyCry` | `baby_cry` | confirmed |
| `audioAbnormal` | `sound` | confirmed |
| numeric Imou types | `Other(code)` | not mapped (no public table) |

### 2.2 Notification defaults

Every kind notifies by default, matching the EZVIZ app, except `online` ("back online"),
which the EZVIZ app does not push by default (inferred). Settings has one switch per kind
plus one for unknown codes (`other`). The config keeps the old allow-list `kinds` for the
first five kinds and adds the deny-list `off_kinds` for everything else, so old files keep
their choices and new kinds start on.

**Unverified against a live account** (same caveat style as `ezviz-protocols.md` §8.6):
the exact field name and string spellings of the sub-type in a real `unifiedmsg/list`
response; whether `get_alarminfo`'s per-device call is still needed as a fallback for
accounts/firmwares that do not populate the unified list; the real per-call and per-day
rate limit behaviour (observed only as documented limits, not probed); whether a picture
URL in the message is directly fetchable with the session header or needs a signed
one-time URL (`ezviz-protocols.md` §8 describes a comparable pattern for the `encryptkey`
media call, so the bridge's `events.picture` assumes a similarly-authenticated `GET` and
the real response will confirm or correct this on the owner's first live run).

## 3. Rate limits and polling interval

- Documented personal-tier limit: 20 calls/min/device, 10 000 calls/day for the whole
  account (`ezviz-protocols.md` §5.3, **Confirmed** from the pricing page). One
  `unifiedmsg/list` call per account (not per device) stays far under this even at a 30 s
  interval (2 880 calls/day for one account).
- The bridge's poller (§4) starts at 30 s and backs off on error exactly like the existing
  2-minute device-list poll (`devices.rs`, `POLL_EVERY`) backs off on a failed refresh:
  doubling, capped at 5 min, reset after a success. This reuses the shape already in the
  codebase rather than inventing a new backoff policy.

## 4. Where this lands in the bridge

- New module `src/camdeck-bridge-ezviz/src/alarms.rs`: an `AlarmBook` (per-account cache of
  the newest alarms, newest first, capped at 200 per device, deduplicated by alarm id —
  mirrors `devices.rs`'s `DeviceBook` shape) plus the poller task that calls `CloudApi`,
  maps vendor payload to `EventKind` per §2, and feeds new alarms through the same
  `tokio::sync::mpsc` the account manager already uses for `devices.changed`-style
  notifications.
- `CloudApi` gets one new method, `alarms(session, date, end_time) -> Vec<CloudAlarm>`, with an
  `HttpApi` implementation calling `/v3/unifiedmsg/list` and a `FakeApi` implementation
  returning scripted fixture alarms (so the poller, the dedup and the backoff are testable
  without a network, the same pattern `api::fake` already uses for login/devices/PTZ).
- `events.picture` is served by a capped-size fetch (≤ 2 MB decoded, same ceiling as
  `snapshot.get` in `docs/bridge-protocol.md` §8) through the same `CloudApi` seam; the
  `FakeApi` path returns a small fixture PNG so tests never touch a network.
- Encrypted pictures (image encryption ON) arrive as `hikencodepicture` + 32 hex characters
  (`md5hex(md5hex(code))`) + AES-128-CBC ciphertext (PKCS7, IV `"01234567"` + 8 zero bytes,
  key = verification code zero-padded or truncated to 16 bytes), per pyEzvizApi. The bridge
  checks the hash first, so a wrong code is reported as `EncryptionKeyWrong` without guessing.
  Verified with fake codes only; the real cloud has not been exercised.
- The first release failed every real picture with "vendor error", so the fetch is now more
  tolerant (best-effort, the real cause is not proven): it follows a few redirects (each hop
  is fetched plainly, without the session header, over `https` to a public host only),
  upgrades an `http` URL to `https`, opens a `mutichhikpic` framed multi-image body (first
  image) and ignores bytes after the image. A failure logs a warn `alarm picture failed` with
  the stage (`url`, `fetch`, `status`, `body` or `decrypt`), the HTTP status, the content
  type, the size, the redirect count and the body kind. It never logs the URL (signed token),
  the key or any bytes.

## 5. Explicitly out of scope here

- Real MQTT push (§1.4).
- Per-alarm video clip download (`cloud_video_download` in the CLI reference) — only the
  still picture is wired up; a "watch the clip" affordance is a later task.
- LAN/ONVIF motion events (`PullPoint`/`BaseNotification`) — tracked separately; see
  `docs/recon/ezviz-protocols.md` §6 table row "Events (motion/human)" (`Unknown` on the
  H8c without an on-device probe). If a LAN camera has a cloud twin, the twin's cloud
  alarms are shown and no separate ONVIF subscription is added in this change, per the
  "LAN tile with cloud twin uses the twin's events, no duplicates" rule.
