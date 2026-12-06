# EZVIZ cloud talk protocol: static analysis of Studio (2026-12)

Read-only static analysis of the Studio talk stack (`hplugin\netstream\`: `NetStream.dll`, `libCASClient.dll`, `tts_client_lib.dll`, `TTSClient.dll`, `AudioIntercom.dll`). Nothing was run or copied; no secrets. Addresses are virtual addresses with the DLL image base, for re-checking. Context and the fix plan for the LAN talk bug are in `docs/research/device-bugs-2026-12.md`. Earlier overview: `docs/recon/ezviz-talk.md`.


Files (all read in place under `E:\Applications\Ezviz Studio\hplugin\netstream\`, 32-bit PE): `NetStream.dll`, `libCASClient.dll`, `tts_client_lib.dll`, `TTSClient.dll` (38 KB loader shim). `AudioIntercom.dll` only captures the PC microphone (`AUDIOCOM_CreateCaptureHandle`) and does not touch the network. No vendor bytes were copied. Addresses are VAs with the DLL image base, for re-checking.

## 5.1 Transport selection. Confirmed

`NetStream.dll` `CVoiceTalkSession` (strings at `0x1013b7f8..0x1013c3b8`):
- `TaskStartTalk_V17` calls "Voice Talk Get OperationCode" (`0x100b657d`), then picks one of: **TALK_VTDU** (TTS relay, the V17 path, device info parsed by `ParserJsonVoiceTalkDeviceInfoV17`, keys `UUID`, `ttsIP`, `ttsPort`, `AudioType`, `NATType`) or **TALK_TCP** (legacy `CASClient_VoiceTalkStartEx`). The branch is `cmp [session+0x3e3c0], 2/3` (`0x100b8c18..0x100b8c2d`).
- A JSON status carries `TalkType`, `FirstFail`, `Mode`, `Ret`, `Err`, `ClientNatType`: P2P is tried first, VTDU is the fallback. **Inferred** from the field names and the `CASClient_StartP2PVoiceTalk` / `CP2PV3Client::SendTalkVoiceData` strings.
- Three transports therefore exist: (a) TTS relay over TLS (current), (b) legacy CAS TCP talk (`CTalkClient`, `CTransferClient::TalkStart`), (c) P2P v3 (`CASClient_StartP2PVoiceTalk`). None uses RTSP. Studio never uses the camera's local RTSP backchannel (ezviz-studio-inspection.md:16-19). **Confirmed**.

## 5.2 TTS URL and start message. Confirmed

Parsed with `sscanf` in `tts_client_lib.dll` (`0x10062470`, `0x100624d0`); built by `NetStream` (`0x1013bf18`, TLS variant `0x1013c1d0`):

```
tts://<ttsIP>:<ttsPort>/talk?dev=<serial>&chann=<n>&encodetype=<id>&authssn=<session>&cln=<client type>&biz=NULL[&tls=<0|1>][&devecdh=<base64 key>]
```

`MakeStartMsgEx` (`0x10004880..0x10004c6e`) builds a CRLF-delimited JSON-like body: `{ "url":"<the URL above>", "timestamp":"<ms>", "uuid":"<UUID from the cloud>" }` (constants `0x100626cc`, `0x100626a8`, `0x10062694`, `0x10062690`, `0x1006268c`). `uuid` and `timestamp` come from the cloud reply (log string `vtdu talk, timestamp:%lld, uuid:%s`, `0x1013c2b9`).

## 5.3 Wire framing. Confirmed (field meaning of the 2nd and 3rd words is Inferred)

All integers big-endian (`HPR_Htonl` imports). Control frame, 16 bytes then body:
- Request header `{ type, 4, 0, body_len }` with `type = 1` (plain body) or `5` (body ECDH-encrypted) (`0x10004967..0x10004c58`, `0x10004b23..`).
- Response header read in `SendAndWaitResponse` (`0x100060d0`): four `ntohl` words; word 0 must be `2` or `4` (else error `-0x6b`), word 3 is the body length (cap `0x200`), then the body is read (`0x10006232..0x100062fa`).
- Audio frame (`0x100045b0`, via `TTSCLN_InputAudioData` with default `0x4100`; `InputAudioDataEx` accepts `0x4100`, `0x4200`, `0x4201` only, `0x1000b6f0..`): 16-byte header `{ type = 3 (7 if ECDH), 0x4100|0x4200|0x4201, 0, payload_len }` followed by the encoded audio. The second word is a media/codec class. Its exact meaning is **Guess** (0x4100 is the default, likely G.711 class; 0x4200/0x4201 likely AAC and Opus).

## 5.4 Codec ids (`encodetype`). Confirmed

The name-to-id parser at `0x100041cb..0x10004538` of `tts_client_lib.dll`:

| id | name | id | name | id | name |
|---|---|---|---|---|---|
| 0 | G722 | 8 | G726_A | 0x11 | AAC_32 |
| **1** | **G711_MU (PCMU)** | 9 | G726_16 | 0x12 | AAC_64 |
| **2** | **G711_A (PCMA)** | 0xA | G729 | 0x13-0x15 | OPUS_8/16/48 |
| 3 | G723 | 0xB | ADPCM | 0x16-0x17 | G729_A/B |
| 4 | MP1L2 | 0xC | AMR_NB | 0x18-0x1A | PCM, MP3, AC3 |
| 5 | MP2L2 | 0xD | RAW_DATA8 | 0x1B | G726_32 |
| 6 | G726 | 0xE | RAW_UDATA16 | 0x63 | RAW |
| 7 | AAC | 0xF/0x10 | MP2L2_32/64 | | |

The device's accepted talk codec is its ability `AudioType` (parsed from device info JSON). The H8c's own preferred codec is not known statically. The H8c's local backchannel offers PCMU 8 kHz and a 16 kHz `MPEG4-GENERIC` (probable AAC-LC), so G.711 (encodetype 1) is the safe pick for a cloud implementation too. **Inferred**.

## 5.5 Security layer. Confirmed

- TLS 1.3 via bundled mbedtls (`TlsSetup`, `TlsHandshake`, `0x10062c10..`), server cert name checked against a whitelist: `ezvizlife.com`, `ys7.com`, `hik-connect.com`, `guardingvision.com`, `ezvizru.com` (`TlsCheckDomainWhitelist`, `0x10062b34`; `NetStream` adds a Windows chain check, `TTSTlsCertificateFunc`).
- Optional per-session ECDH (`&devecdh=`, `TalkEncEcdhEncryData`, `libecdhcryption=v1.3.5` in the selftest output): body type 5, audio type 7. The device public key comes with the cloud reply.
- Studio refuses when the cert is not in the whitelist, so a re-implementation must connect to the real TTS host (it cannot be pointed at a fake host), and tests need a pure-TCP fake that skips TLS.

## 5.6 What is still unknown (blocks a cloud talk implementation)

1. The cloud REST call that returns `ttsIP/ttsPort/UUID/AudioType/PublicKey` ("V17" voice-talk JSON). It is not in any native Studio DLL (no endpoint strings). It lives in the CEF/web layer or in the Client_DataCenter path. **Unknown**; needs a capture of the owner's own session, or a decompile of `Client_DataCenter.dll`, not done.
2. The meaning of the response body (`Ret`) and the keep-alive/stop frames of the TTS channel (only `SwitchMic` is visible: `0x100623e8`).
3. The legacy `CTalkClient` header (`0x2801` constant, `0x10079692`) and P2P v3 voice framing. Not recovered, and not needed if the TTS path works for the H8c.
4. Whether the H8c uses VTDU, P2P or TTS in practice (ezviz-talk.md open question 3). Not answerable statically.

Estimate to ship cloud talk: still about 7 to 12 engineer-days after item 2.1 (unchanged from `docs/recon/ezviz-talk.md`). `helpers/ezviz-cas` has no talk code (`src/vtm.rs` is live/playback only), so a new `tts.rs` plus bridge methods `audio.talk.open` (protocol 1.2) would be new work. It matters only for the three cloud-only tiles.

