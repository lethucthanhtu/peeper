# EZVIZ Studio baseline (read-only inspection, 2026-11-23)

The running EZVIZ Studio was inspected read-only. Nothing was clicked, modified or launched. Credentials are encrypted in Studio's config and were not recorded.

## RAM baseline to beat (working set, 2 cameras live)
| Process | WS | Private |
|---|---|---|
| EzvizStudio.exe (Qt, 128 threads) | 149 MB | 319 MB |
| PlayCtrlProcess.exe (decoder) | 199 MB | 398 MB |
| QCefAppx64 + 5 CEF children | ~63 + 5x28-51 MB | |
| startUp / SPUpDateServer / conhost | 19 / 18 / 11 MB | |
| **Total** | **~650 MB** | |

CamDeck targets G1 of 80 MB (or ~110 MB if raised after S1). Even at 110 MB that is about 6x less than Studio.

## Cameras (LAN)
- 2x **CS-H8c-R100-1K2WKFL** (two LAN IPs).
- Open ports: 554 (RTSP), 80, 443, 8000 (Hik SDK).
- RTSP OPTIONS returns 200 (DESCRIBE/SETUP/PLAY/GET_PARAMETER).
- ONVIF `/onvif/device_service` answers GetSystemDateAndTime. Other ONVIF calls need auth.
- Capability XML (Studio cache, `Abilities/<model+serial>/DeviceSoftHardware.xml`):
  - RtspSupport=1, RtpoverRtsp=1, RtspoverHttp=1.
  - MultipleStream=1, **SubStreamSupport=1**.
  - MaxPreviewNum=6, PTZ=1, IPv6=1, AudioTalk=1, SD=1.
  - Device RAM 64 MB.
- So the planned LAN path (RTSP via retina plus ONVIF) is viable. The sub stream is available for small tiles, which is the S1 RAM lever.

## How Studio itself connects (we do NOT replicate this)
- It uses the proprietary SDK on TCP 8000 (HCNetSDK.dll) to both cameras.
- It does SADP-style discovery on UDP 37020.
- It uses a cloud relay (165.154.105.71:8820) plus 443/80.
- It uses local IPC to PlayCtrlProcess on 127.0.0.1:50000/50001/51000.

## Unknowns (need camera credentials, owner-side)
- The exact main/sub codec (H.264 vs H.265) and resolution. Check with an authenticated RTSP DESCRIBE once the owner has prepared the H8c (firmware ≥ V5.3.8, LAN Live View on).
- The firmware version.
