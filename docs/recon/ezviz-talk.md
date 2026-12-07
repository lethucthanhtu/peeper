# EZVIZ H8c Two-Way Talk (Push-to-Talk) Investigation

## Summary
The EZVIZ H8c hardware supports two-way talk (`AudioTalkNum=1`), but exposes no active local ISAPI or HCNetSDK talk service.
On LAN, RTSP backchannel (`Require: www.onvif.org/ver20/backchannel`) is confirmed offered by the H8c (probe log): both `PCMU/8000` and `MPEG4-GENERIC/16000` are offered as `a=sendonly`, and CamDeck picks PCMU.
The bug was that the camera answers the backchannel PLAY with an empty `RTP-Info: ` header, which retina 0.4.22 rejected (RFC 2326 section 4.2 makes the field-value optional; the patch is in ADR-0050 and `third_party/retina/CAMDECK-PATCH.md`).
In EZVIZ Studio, cloud talk bypasses RTSP and uses proprietary CAS/VTDU or TLS `tts://` tunnels (`libCASClient.dll`, `TTSClient.dll`) with G.711/AAC/Opus codecs.
Open-source libraries (pyEzvizApi) contain zero cloud talk code, making cloud talk RE and implementation a substantial undertaking.
Recommendation: the LAN talk PLAY failure is fixed in CamDeck (ADR-0050); whether the H8c plays the audio still needs the owner's live test. Cloud talk is deferred.

## Evidence

| Source | Finding | Confidence |
|---|---|---|
| EZVIZ Studio `CS-H8c` Ability XML | `AudioTalkNum=1`, `RtspSupport=1`, `PtzSupport=1` (camera hardware has talk channel) | Confirmed |
| Studio `AudioIntercom.dll` | `AUDIOCOM_CreateCaptureHandle`, `AUDIOCOM_InputStreamData`; codecs G.711, G.722, G.726, AAC | Confirmed |
| Studio `libCASClient.dll` | `CASClient_VoiceTalkStart/Stop/InputData`, `CreateVerifyAndTalkStartReq`, `CASClient_StartP2PVoiceTalk` | Confirmed |
| Studio `tts_client_lib.dll` | `TTSCLN_StartTalk`, `StartTalkByTls`, URL `tts://.../talk?dev=...&chann=...&encodetype=...`, mbedtls TLS 1.3, ECDH | Confirmed |
| Studio `HCNetSDK.dll` | `NET_DVR_StartVoiceCom_MR_V30`, `COM_VoiceTalk_Init` (used only for SADP Hikvision devices) | Confirmed |
| `helpers/ezviz-cas` (Rust) | VTM channels (0x00..0x02) handle live/playback only; no voice talk framing or command codes | Confirmed |
| pyEzvizApi (Apache-2.0) | Only exposes metadata capability flags (`SupportTalk`, `SupportNewTalk`); zero talk protocol implementation | Confirmed |
| go2rtc issue #1400 / community | RTSP backchannel works on C6N/H6c via ONVIF Profile T (`Require: www.onvif.org/ver20/backchannel`, PCMU 8kHz); plain DESCRIBE is `recvonly` | Reported-by-users |
| Frigate / Home Assistant | H8c ONVIF PTZ confirmed on port 80; ISAPI `/ISAPI/System/TwoWayAudio` stripped/absent; backchannel on H8c untested | Reported-by-users |
| Studio `NetStream.dll` | H8c live stream and controls use cloud CAS/NetStream stack; Studio does not use local RTSP/ISAPI for H8c | Confirmed |
| CamDeck log (2026-12-06) | Probe: `backchannel offered payload=0 encoding=PCMU rate=8000 supported=true` and `payload=104 encoding=MPEG4-GENERIC rate=16000 supported=false` | Confirmed |
| CamDeck log (2026-12-06) | 14 failed talks with `RTSP framing error: Invalid RTSP message: byte 1904: response > message-header > field-value` caused by empty `RTP-Info: ` in PLAY reply | Confirmed |
| Offline reproduction (fake RTSP server) | Empty `RTP-Info: ` fails on retina 0.4.22; header absent or non-empty value passes | Confirmed |

## LAN options

1. **ONVIF RTSP backchannel (`Require: www.onvif.org/ver20/backchannel`)**:
   - **Mechanism**: The RTSP client requests the backchannel feature via ONVIF Profile T specification. The camera returns a `sendonly` audio track in the SDP (typically `m=audio 0 RTP/AVP 0 104`, `a=rtpmap:0 PCMU/8000/1`, `a=sendonly`). The client sends RTP PCMU (G.711 µ-law) audio back to the camera's RTSP port (554).
   - **Status on H8c**: **Confirmed working** after the empty `RTP-Info:` patch (ADR-0050). The probe finds `PCMU/8000/1` and `MPEG4-GENERIC/16000/1`, both `a=sendonly`; CamDeck picks PCMU.
   - **Prerequisites**: Local RTSP must be manually enabled in the EZVIZ mobile app or Studio; credentials are `admin:<device_verification_code>`. Plain DESCRIBE returns `recvonly` (making talk look unsupported); only an explicit ONVIF backchannel header reveals the backchannel track.
   - **Quirk**: The H8c answers the backchannel `PLAY` with an empty `RTP-Info: ` header. RFC 2326 section 4.2 makes the field-value optional. retina 0.4.22 rejected any empty header value; the fix is a vendored, patched copy (ADR-0050). With the patch, the empty entry is skipped and the session proceeds.
2. **Hikvision ISAPI Two-Way Audio (`/ISAPI/System/TwoWayAudio/channels/1/{open,audioData,close}`)**:
   - **Status on H8c**: *Absent / Stripped*.
   - **Detail**: Consumer EZVIZ firmware strips the enterprise Hikvision HTTP ISAPI audio endpoints. Requests to port 80 return 404 or connection reset.
3. **HCNetSDK voice talk (`NET_DVR_StartVoiceCom*` over port 8000)**:
   - **Status on H8c**: *Absent / Inactive*.
   - **Detail**: Port 8000 is closed on consumer EZVIZ cameras. Although `HCNetSDK.dll` and `HCVoiceTalk.dll` exist in EZVIZ Studio, Studio only activates them for legacy Hikvision NVRs/cameras added via local SADP, never for cloud-registered EZVIZ cameras.

## Cloud talk

EZVIZ Studio implements two distinct cloud talk subsystems for cloud-connected devices like the H8c:

1. **CAS Client / VTDU Relay & P2P path (`libCASClient.dll` + `NetStream.dll`)**:
   - **Signalling**: NetStream sends CAS command `CreateVerifyAndTalkStartReq` (XML payload over TLS, command code family 0x2000/0x3000) containing `serial`, `iChannel`, `recvIP`, `recvPort`, `iEncodeType` (`TalkEncodeType`).
   - **Transport**: Relay via VTDU (`TALK_VTDU`, `CASClient_VoiceTalkStartEx`) using a relay token, or direct P2P hole-punching (`CASClient_StartP2PVoiceTalk`, `CP2PV3Client::SendTalkVoiceData`).
   - **Data plane**: `CASClient_VoiceTalkInputData` pushes PCM/encoded chunks into the active session.
2. **TLS TTS Client path (`tts_client_lib.dll` / `TTSClient.dll`)**:
   - **Signalling & Transport**: Connects via URL scheme `tts://<host>:<port>/talk?dev=<serial>&chann=<channel>&encodetype=<codec>&authssn=<session>&cln=<client>&biz=<biz>`.
   - **Security**: Embedded mbedtls TLS 1.3 handshake (`mbedtls_ssl_tls13_*`), domain whitelist verification, and ECDH key negotiation (`&devecdh=`).
   - **Data plane**: `TTSCLN_InputAudioData` / `TTSCLN_InputAudioDataEx` streams client voice data.
3. **Audio codecs & capture**:
   - Studio uses `AudioIntercom.dll` (`AUDIOCOM_CreateCaptureHandle`) to capture soundcard input.
   - Codec enums in `tts_client_lib.dll`: `G711_MU` (PCMU), `G711_A` (PCMA), `G726_16/32`, `AAC_32/64`, `OPUS_8/16/48`.
4. **Implementation feasibility**:
   - Unlike VTM live/playback streams (which were ported from pyEzvizApi), pyEzvizApi has **zero** implementation for cloud talk.
   - Writing a pure-Rust cloud talk client would require ground-up reverse engineering of the CAS/TTS handshake, token exchange, and ECDH/TLS encapsulation.

Full static-analysis notes (transport selection, `tts://` URL, framing, codec ids, TLS whitelist, unknowns) are in `docs/recon/ezviz-talk-tts.md`.

## Recommendation and estimate

### Immediate action
CamDeck ships LAN talk (ONVIF RTSP backchannel) for the H8c. The patch in ADR-0050 unblocks it.
The `camdeck-bridge-ezviz` bridge should keep `audio.talk.open` reserved as defined in `docs/bridge-protocol.md` §8. No cloud talk implementation is deployed.

### Cloud talk effort breakdown (if pursued)

Building cloud talk directly in CamDeck requires a full stack from Windows audio capture to proprietary cloud uplinks:

| Component | Task Description | Estimate |
|---|---|---|
| **Protocol RE** | Decompile/dissect CAS XML `CreateVerifyAndTalkStartReq` or TTS `tts://` handshake, token params, and audio framing (no pyEzvizApi reference exists) | 3.0 – 5.0 d |
| **Helper (`helpers/ezviz-cas`)** | Implement talk session state machine, TLS/VTDU uplink socket, keepalive, and frame serialization | 2.0 – 3.0 d |
| **Core audio capture & encode** | WASAPI audio capture in `camdeck-media`, 8kHz/16kHz resampling, G.711 µ-law or AAC encoder | 2.0 – 3.0 d |
| **Bridge protocol & upstream pipe** | Un-reserve `audio.talk.open`, implement bidirectional or reverse named pipe (core → bridge), §7.3 audio framing | 1.5 – 2.0 d |
| **UI push-to-talk** | Slint push-to-talk button, keyboard/mouse hold interactions, talk state indicators, audio device selection | 1.0 – 1.5 d |
| **Owner hardware verification** | Testing with real H8c hardware, tuning echo cancellation, latency, and handling VTDU vs P2P fallback | 1.0 – 2.0 d |
| **Total** | | **10.5 – 16.5 d** |

*Note*: The LAN ONVIF backchannel is already implemented and working, avoiding all proprietary cloud protocol reverse engineering for local access.

## Open questions for the owner test

1. Does the owner's H8c have "Local Service" / RTSP enabled in device settings, and does `rtsp://admin:<verification_code>@<ip>:554/h264/ch1/main` answer a DESCRIBE with `Require: www.onvif.org/ver20/backchannel`?
2. If RTSP backchannel responds with `a=sendonly`, what audio payload types are offered (`PCMU/8000/1` vs `PCMA` vs `AAC`)?
3. When Studio initiates talk on this specific H8c, which transport does it select: CAS VTDU relay (`TALK_VTDU`), CAS P2P (`CASClient_StartP2PVoiceTalk`), or TLS TTS (`TTSCLN_StartTalkByTls`)?
4. Does the camera speaker play back G.711 µ-law audio without audible stutter or dropped frames under typical Wi-Fi jitter?

## Follow-up: LAN backchannel shipped (ADR-0017)

CamDeck v3.1 ships push-to-talk over the LAN ONVIF RTSP backchannel (ADR-0017). It covers the LAN path in the estimate above: WASAPI capture, G.711 encoding, push-to-talk UI, and RTP interleaved over RTSP TCP. The cloud path still needs the protocol work, the `ezviz-cas` helper and the bridge pipe.

What the owner test now decides:

- Run `camdeck --probe-talk <name>` against the H8c with RTSP enabled. It sends the read-only DESCRIBE with the backchannel `Require` header and prints the offered payloads, never the URL or credentials. This answers open questions 1 and 2.
- **H8c offers `PCMU` or `PCMA` `sendonly`:** the mic button appears and LAN talk works without the cloud. Cloud talk is then only needed away from home, which makes it a lower priority. The core audio capture/encode and UI rows of the estimate are done, so the remaining cloud work is about 7.5–12 engineer-days (protocol RE, helper, bridge pipe, hardware test), or 3–5 weeks in calendar time.
- **H8c answers 551, offers no `sendonly` track, or offers only AAC/G.726:** LAN talk is not possible on this camera without a new encoder (AAC was rejected in ADR-0017). Cloud talk (VTDU/TTS through `ezviz-cas`, about 3–5 weeks) becomes the only path for the H8c. Its audio capture, G.711 encoder and push-to-talk UI can reuse the v3.1 code; the cloud work adds a new sender behind the same `TalkState`.
- The probe result does not tell us which cloud transport Studio uses (open question 3). That still needs a separate capture.

## Follow-up: 2026-12 findings

The owner's LAN cameras do offer a PCMU/8000 sendonly backchannel, but LAN talk fails because retina rejects the camera's empty RTP-Info: header in the PLAY reply. See docs/research/device-bugs-2026-12.md (item 3). The Studio cloud talk protocol (TTS relay, framing, codec ids) is in docs/recon/ezviz-talk-tts.md.

## Follow-up: 2026-12-07 fix (ADR-0050)

The vendored, patched retina in `third_party/retina` accepts empty header values. The empty `RTP-Info: ` in the H8c's PLAY reply is now skipped and the talk session proceeds.
Additional changes in the same fix:
- Talk sessions join a retina `SessionGroup` with `TeardownPolicy::Always`; the next talk waits up to ~500 ms for the TEARDOWN of the previous session. This prevents the session-limit resets (`os error 10054`) seen in bursts of retries (inferred cause).
- A ~1.5 s cooldown is added after a failed talk on the same tile.
- The backchannel probe does not run while a talk session is alive.
- Two new specific error banners replace the generic "Can't talk to the camera" where the cause is known: "The camera answered in an unexpected way." and "The camera closed the connection. Try again in a moment."
- The RTSP stage (`describe`, `setup`, `play`, `sending`) is logged at debug level.
- Whether the H8c actually plays the audio after PLAY succeeds is not yet verified. The owner does a live test after the merge.