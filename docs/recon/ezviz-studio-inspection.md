# EZVIZ Studio — static inspection (Craft Anything)

- **Target:** `E:\Applications\Ezviz Studio` (read-only; never run).
- **Tool:** Craft Anything CLI, `--deep`, project `ezviz-lite.cany`. Commands used: `core_target_triage` and `native_strings_find`, run from `%TEMP%` without `--allow-run`.
- **Evidence ids:** `ev_xxxxxxxx…` is the 8-character prefix of a Craft Anything evidence record. Full ids are in [craft-anything-report.md](craft-anything-report.md). `0x…` is the address of the string inside the binary.
- **Redaction:** device serials, user ids, keys and passwords are redacted or described only by structure.
- **Limitation:** this is static string evidence only. A string being present shows what the code can do, not what it does at runtime. Where a statement is an inference, it is marked *(inferred)*.

## 0. Summary for CamDeck

| Question | Answer |
|---|---|
| App stack | Qt 4 (QtGui4/QtWebKit4), x86 32-bit, stripped (`ev_72bca9b5` triage). A CEF x64 helper is used for pay/trial pages. A separate PlayCtrl process handles decoding. |
| Local device access | Hikvision **HCNetSDK** (`NET_DVR_Login_V40`, `RealPlay_V40`, `PlayBackByTime_V40`, `StartVoiceCom_MR_V30`; `ev_88be816b`). Devices are found with **SADP** through `EzvizDeviceDiscover.dll` → `sadp/Sadp.dll` (WinPcap/npf) (`ev_ac941810`, `ev_30a7967c`). |
| Cloud-bound access (H8c) | The EZVIZ **netstream** plugin: `NetStream.dll` → `libCASClient.dll` (CAS signalling, P2P/UDT, STUN), VTDU relay, `ezrtc`, and `PushClient` (MQTT) (`ev_3a3e085e`, `ev_0747853f`, `ev_c599ef99`). |
| H8c LAN live view | Netstream picks a "direct" path first: `direct-status … 1-Lan, 2-Upnp, 3-p2p` (NetStream `0x1012c820`). In the exe this appears as "Preview Type: UPNP Direct / Old P2P / Pre Connect P2P" (`ev_a20b1bf3`). VTDU (cloud relay) is the fallback: `StartPlayByVtdu()` (`ev_a1cc8d50`). The protocol is EZVIZ-private, not RTSP. The exe holds no `rtsp` or `:554` string (`ev_49039364`, n=0). |
| H8c PTZ | `CASClient_PtzCtrl` / `CASClient_PtzPresetCtrl`. These are sent either to the CAS server (`SendTransferDataToCAS`) or straight to the device (`SendDataToDev devIP:devPort`) (`ev_3fd290ea`, `ev_1678c61c`). The exe does **not** reference `NET_DVR_PTZControl` (absent from the 46 `NET_DVR_*` names, `ev_88be816b`). |
| What the H8c itself supports | The cached ability XML (`Abilities/CS-H8c-<serial>/DeviceSoftHardware`) has `RtspSupport=1`, `RtpoverRtspSupport=1`, `PtzSupport=1`, `AudioTalkNum=1`, `SubStreamSupport=1` and `MaxPreviewNum=6`. RTSP is therefore available on the device even though Studio does not use it. |
| Implication | CamDeck can do H8c live view **in-process over RTSP** (standard; local verification code as password), plus ONVIF/ISAPI for PTZ if the firmware exposes them (to verify on the device). The EZVIZ cloud path (CAS/P2P/VTDU) would be a separate **out-of-process bridge** built only on the official EZVIZ Open Platform API. It must not be reimplemented (AGENTS.md). |

## 1. Feature inventory → implementing binary

| Feature | Implemented in | Evidence |
|---|---|---|
| Live view (local SDK) | `EzvizStudio.exe` → `HCNetSDK.dll` (`NET_DVR_RealPlay_V40/V30`, `SetRealDataCallBack`), with `HCNetSDKCom/HCPreview.dll` | `ev_88be816b`, `ev_21af0b99` (`GetHCNetSDKDso().DVR_RealPlay_V40 error`), `ev_4e3b7052` |
| Live view (cloud device) | `hplugin/netstream/NetStream.dll` → `libCASClient.dll` (P2P), VTDU, `libstreamclient`, `ezrtc.dll` | `ev_3a3e085e`, `ev_0747853f`, `ev_a1cc8d50` (`StartPlayByVtdu()`) |
| Decode / render | `PlayCtrl.dll` (PlayM4_*; D3D9/D3D11, `HXVA`, `SuperRender`) + `HWDecode.dll` (DXVA2, forked FFmpeg "hikffmpeg", H.264/HEVC) | `ev_75212e67` (71 PlayM4_* names in exe), `ev_bafd995c`, `ev_8bae9cf2` |
| Out-of-process playback | `EzvizPlayctrlProcess/win32|win64/PlayCtrlProcess.exe` (PlayM4_* + local TCP msg/play server ports) | `ev_efb91b2a`, `ev_4b436860` |
| Grid layouts | exe: `CQLayoutChangeFm`, `slotchangeLayout(int)`, `signalLayoutMaximize(PlayerWidget*)`, `iVIPWndCount`; `EzvizCfgManager.dll`: `LayoutCount`, `config\PlayScene_%1.ini` | `ev_9e169163`, `ev_7db97336` |
| Playback: SD card / NVR | HCNetSDK `NET_DVR_FindFile_V30/V40`, `PlayBackByTime_V40`, `PlayBackControl_V40`, `PlayBackByName`; UI "micro SD Card", `PlayBackCalendar` | `ev_88be816b`, `ev_a07c444b` |
| Playback: cloud | NetStream `CDownloagFileMgr::StartGetCloudStream`, `Open_Cloud`; Client_DataCenter query `deviceSerial=%s&channelNo=%d&searchDate=%s&videoType=%d…` | `ev_3a3e085e`, `ev_39e516ae` |
| Multi-window playback (paid) | exe: "Multi-view Playback", "up to 4 windows", "Free users are only allowed to play back one channel", `multiWindowTrialed` | `ev_9e169163`, `ev_a07c444b` |
| PTZ | UI `CMainPtzControlDlg`, `CPTZControlFm`, `slotPTZCtrl(QString,QString,QString,int,int)`; transport `NetStream CV17DevConfig::TaskPtzCtrl` → `libCASClient CASClient_PtzCtrl/PtzPresetCtrl`; DataCenter capability keys `ptz_top_bottom`, `ptz_left_right`, `ptz_preset` | `ev_5caa795a`, `ev_1678c61c`, `ev_3fd290ea`, `ev_72238660` |
| Two-way audio | exe → `AudioIntercom.dll` (`AUDIOCOM_CreateCaptureHandle`; codecs G.711/G.722/G.726/AAC); SDK `NET_DVR_StartVoiceCom_MR_V30`, `VoiceComSendData`; cloud `NetStream StartTalk/StopTalk` | `ev_2d62f0d1`, `ev_a6212576`, `ev_3a3e085e` |
| Alarms / events | exe `CAlarmWarnFm`, `MsgProcessMgr::ProcRefreshSessionAndRestartAlarmServer`; push `PushClient.dll` + `paho-mqtt3c.dll` (MQTT subscribe/messageArrived); `MsgCenterQt.dll` (message manager) | `ev_ceaa8643`, `ev_de89763d`, `ev_c599ef99`, `ev_ad36843c` |
| Snapshot | `NET_DVR_CaptureJPEGPicture(_NEW)`, `PlayM4_GetJPEG`, `PlayM4_ConvertToJpeg/Bmp`; path `/Path/PhotoPath` | `ev_88be816b`, `ev_75212e67`, `ev_7db97336` |
| Local recording | UI "Start/Stop Recording", "Save records to"; path `/Path/RecordPath` | `ev_a07c444b`, `ev_7db97336` |
| SADP discovery | `EzvizDeviceDiscover.dll` (`DDiscover_*` API, `CSadpConfig`, `SADP_Start_V40`, `SADP_SendInquiry`, `SADP_ModifyDeviceNetParam`, `SADP_ResetDefaultPasswd`) → `sadp/Sadp.dll` (installs/starts the `npf` packet-capture service) | `ev_21af0b99`, `ev_ac941810`, `ev_30a7967c` |
| Local device DB | `LocalDB.dll` → `sqlite3.dll`: tables `LocalDeviceDB`, `CAMERA_TABLE`, `RECORD_TABLE` | `ev_f03cd180` |
| Device remote config | `RemConfig/ShowRemConfig.dll` (51 MB; `NetworkConfig`, `WirelessNetworkConfig`, `importIPCConfigFile`, alarm-host/RS485…) over HCNetSDK `Get/SetDVRConfig`; cloud: DataCenter `HandleModifyDeviceConfig`; ISAPI `PUT /ISAPI/EZVIZ/IPC/System/servicesSwitch?format=json` | `ev_52895828`, `ev_39e516ae`, `ev_a20b1bf3` |
| Cloud login / account | exe (`https://api.ezvizlife.com`, `refreshSession`, `https://%1/auth?ss=%2&un=%3&returnUrl=%4`); `hplugin/Client_DataCenter/Client_DataCenter.dll` (`DCBusiness_V3GetUserDeviceResources`, `HandleAddDevice/DeleteDevice/ModifyDeviceName`) | `ev_5123925c`, `ev_de89763d`, `ev_39e516ae` |
| Paid cloud / VIP | exe `CDeviceCloudServer`, `VTDU_Trial_Dialog`, "VTDU Live View and Playback Limit", `slotTimerRefreshVipInfo`; CEF pay page `qCefPayDlg` | `ev_ceaa8643`, `ev_304836f5`, `ev_4b436860` |
| Device firmware upgrade | `NET_DVR_Upgrade`, `GetUpgradeProgress/State`; UI "Upgrading failed. Connect the device in LAN and try again." | `ev_88be816b`, `ev_304836f5` |
| App self-update | `SPUpDateClientLib.dll` (named pipes `shipin7_update_*`, `SPUpDateServer.exe`, `startUp.exe`, `UpdateConfig.xml`, `updatePackageUrl/Md5`) | `ev_4b6b6bcf` |
| Logging | `hlog.dll` + `log4cxx` (exe, CASClient, PushClient, NPQos…) | grep cross-ref; see §3 |

## 2. Protocols

### 2.1 Local (LAN)

| Protocol | Where | Evidence / notes |
|---|---|---|
| HCNetSDK private protocol (TCP 8000 by default) | `HCNetSDK.dll` + `HCNetSDKCom/*` (HCPreview, HCPlayBack, HCVoiceTalk, HCAlarm, HCCoreDevCfg, HCGeneralCfgMgr) | `ev_238ec295` (Login_V30/V40, PTZControl(WithSpeed), PTZPreset/Cruise, FindFile_V30/V40/V50), `ev_4e3b7052`. The port is not stored as a string. 8000 is the SDK default *(inferred)*. |
| RTSP | Inside HCNetSDK (`CRtspProtocolInstance`, DESCRIBE/SETUP/PLAY/TEARDOWN errors, `NET_DVR_GetRtspConfig`) and in netstream `RTSPClient.dll` (`CRtspSession::Describe/Setup/Play`, `Authorization:`) | `ev_96b7d877`, `ev_2ad5329c`. Not referenced directly by the exe (`ev_49039364`, n=0). |
| ISAPI (HTTP/XML/JSON) | HCNetSDK tunnels ISAPI: `ISAPI/System/deviceInfo`, `/capabilities`, `/IO/inputs`, `/ContentMgmt/Storage/hdd`, `/Video/inputs/channels`, `/Security/capabilities`, `NET_DVR_SDKChannelToISAPI`; exe calls `/ISAPI/EZVIZ/IPC/System/servicesSwitch?format=json` (`CNetSDKMgr::TransformIsapiStdXMLConfig`) | `ev_96b7d877`, `ev_a20b1bf3` |
| SADP (Hikvision discovery, raw Ethernet/multicast) | `sadp/Sadp.dll` via WinPcap `npf` driver (`InstallNPFService`, `StartNPFService`); `NpfOccupy.xml` | `ev_30a7967c`. No `239.` / `37020` literal was found, so the multicast group and port are not confirmed from strings. |
| UPnP | H8c ability `UPNPSupport=1`; netstream NAT type `11-UPNP_NET` | ability XML; NetStream `0x1012c820` |
| Local IPC | Main exe ↔ `PlayCtrlProcess.exe` over loopback TCP (`m_pMsgServer/m_pPlayServer GetServerPort`, `SyncConnectToLocalServer`, `SendServicePortInfo`) | `ev_efb91b2a` |

### 2.2 Cloud / P2P (described only; not to be reimplemented)

| Item | Evidence |
|---|---|
| REST API host `https://api.ezvizlife.com` (exe `0x807840`), regional `.ezvizru.com`; redirect on login ("redirect required, retrying with new domain") | `ev_5123925c`, `ev_887c036b`, `ev_de89763d` |
| Static/aux hosts: `log.ys7.com`, `statics.ys7.com`, `izhstatic.ys7.com`, `devpic.ezvizlife.com/device/image/%1/1.png`, `https://%s/statistics.do` | `ev_5123925c`, `ev_887c036b` |
| Web pages: `/studio/gotoRegist`, `/service/cloudService!gotoCloudService.action`, `/camera/cameraAction!goDeviceInfo.action?deviceSerial=%2` | `ev_5123925c` |
| CAS signalling server (`CasIp`, `CASPort`), STUN (`stunAddr1/2`, `stunPort1/2`, `SetStunInfo`), P2P hole punching over UDT/IPv6 (`p2p_guess_peer_reflex_addr`, `p2p_stream_recv_udt_routine`) | `ev_3a3e085e`, `ev_0747853f`, `ev_a20b1bf3` |
| Stream modes: `DIRECT_UPNP_V17`, `P2P_V16`, `P2P_V17`, `P2P_PRE_V17`, VTDU relay; statistic `studio_video_preview_p2p_result` | `ev_a20b1bf3`, `ev_3a3e085e` |
| Push: MQTT (`paho-mqtt3c`, `CMQTTClientWrapper::subscribe`) | `ev_c599ef99` |
| Real-time media: `ezrtc.dll` (RTCP, NetEQ, channel subscribe; WebRTC-like) and `srt.dll` | `ev_2a9b6132` |
| Hosts not found in `NetworkApi.dll` (0 hits for URL patterns; its strings may be built at runtime or stored as UTF-16). Not investigated further. | `ev_616dc336`, `ev_2e79f9a1`, `ev_ec92b42b` |

### 2.3 Which path for an H8c

- **Live view on the LAN:** the H8c is added as a cloud device, so it goes through NetStream. NetStream logs `direct-status:%d[-1-Unkown, 0-Unsupport, 1-Lan, 2-Upnp, 3-p2p]` and `iNatType:%d[10-LAN_NET,11-UPNP_NET,…]`, and the exe labels the result "Preview Type: UPNP Direct / Old P2P / Pre Connect P2P". The order is LAN direct, then UPnP, then P2P, then VTDU relay *(inferred from the enum order and the `StartPlayByVtdu` fallback)*. The wire protocol is the EZVIZ private stream protocol, not RTSP. HCNetSDK `RealPlay_V40` is used for devices added locally through SADP (`CLANDevicePage`, `LocalDeviceDB`).
- **PTZ:** `CASClient_PtzCtrl`. This sends either to the CAS server or straight to `devIP:devPort` (`SendDataToDev`). It is EZVIZ-private either way. HCNetSDK has `NET_DVR_PTZControl`, but the exe does not import it by name.
- **For CamDeck:** use RTSP for live view (H8c `RtspSupport=1`), and test ONVIF on the device for PTZ. The private CAS/P2P paths are off-limits.

## 3. Why it is heavy

| Cause | Evidence |
|---|---|
| **Two UI engines plus Chromium.** Qt4 QtWebKit4 (12.2 MB DLL) is used for the in-app web views. A separate Chromium (`cef/QCefAppx64.exe` + libcef, **358 MB on disk**) runs only for pay/trial H5 pages (`qCefPayDlg`, `CefProcessManager`, `cef/warmup.html` pre-warm, `[KIRO_CEF]` IPC). | `ev_4b436860`; triage imports |
| **Extra decoding process with a duplicated runtime.** `Ev_LoadSubprocessThread` starts `EzvizPlayctrlProcess/win64|win32/PlayCtrlProcess.exe` (config switch `ConfigMgr_GetPlayInSubprocessCfg`). Both copies ship their own Qt5 and OpenCV 4.8 (`opencv_world480`, `opencv_videoio_ffmpeg480`): 112 MB win32 + 46 MB win64. | `ev_4b436860`, `ev_efb91b2a`, `du` |
| **Three vendor media stacks.** HCNetSDK (+ 18 MB `HCNetSDKCom`), PlayCtrl (4.9 MB) + HWDecode (forked FFmpeg, DXVA2) + SuperRender/HXVA (D3D9/D3D11), and netstream (CAS, P2P, RTSP, SRT, ezrtc) are all loaded together. | `ev_bafd995c`, `ev_8bae9cf2`, `ev_3a3e085e` |
| **32-bit main process.** x86 limits the address space to about 2–4 GB, so the exe pushes decoding to the x64 subprocess. | `ev_72bca9b5` |
| **Polling timers.** `slotTimerRefreshVipInfo`, `refreshSession`, `slotRefreshDevices`, `DDiscover_RefreshServer`, `ProcRefreshSessionAndRestartAlarmServer`, MQTT keep-alive, P2P `p2p_keeplive_routine` and `p2p_connection_status_check_routine`. | `ev_de89763d`, `ev_c599ef99`, `ev_0747853f` |
| **Verbose logging.** `log4cxx.properties` sets rootLogger to `TRACE`; appenders default (DEBUG), PLUG (TRACE) and VTDU (TRACE), 10 MB × 2 backups each. `hlog2.log` is also written. The `log/` folder is 37 MB. | config file (structure read) |
| **Packet-capture driver.** SADP installs and starts the `npf` (WinPcap) kernel service. | `ev_30a7967c` |
| **Large config UI.** `RemConfig/` (51 MB) is a generic Hikvision remote-config module covering NVRs, alarm hosts and RS485, far more than an H8c needs. | `ev_52895828` |
| **Leftovers.** 20 `*1.dll`, `*1.exe` and `is-*.tmp` duplicates (19 MB) remain from earlier installer runs. | `ls`/`du` |

## 4. Config and data files (structure only)

| File | Structure | Importable into CamDeck? |
|---|---|---|
| `config/AppConfig.ini` | `[UserData]` UserId, Company · `[Path]` RecordPath, PhotoPath · `[Alarm]` Sound · `[UserConfig]` BUBBLE_SHOW, VIPDLG, ShowVipFlag · `[Time]`, `[KeyPressEvent]`, `[LocalOperation]` | **Yes:** `RecordPath` and `PhotoPath` as defaults. |
| `config/DevInfoConfig.ini` | `[DevInfo]` with one key per device (key = serial suffix, redacted) | Partly: it lists the devices. |
| `config/PlayScene_<user>.ini` | Read by `EzvizCfgManager` (`LayoutCount`, `ConfigMgr_ClearWidowPlayDev`). The window→device layout is stored here. The local copy is empty. | **Yes** (layout) when present. Format: INI, key `LayoutCount` + per-window device. |
| `config/<hash>_UserCache.ini` | `[MultiPlaybackIn]` bused | No |
| `LocalConfig.xml` | `/UserData/Device@Key,PermanentKey` | **No:** the attributes look like device keys (secrets). Do not import. |
| `UserConfig.xml` | `/UserData/Device@Key,Name,PermanentKey` | Only `Name` (device display name). Skip the key attributes. |
| `LoginTrace.xml` | `/Users/User@name` | No (account names) |
| `CrashReportConfig.ini` | `[CrashReporter]` BeAutoRestart, RestartCount, ServerAddr/Site/Port, TestServer*, ClientName | No |
| `NpfOccupy.xml` | `/NpfApp/result` | No |
| `Abilities/CS-H8c-<serial>/*.xml` | AccessProtocol, DeviceNetwork, DeviceSoftHardware, Event, IPCFrontParameter, NetApp, Record | **Useful as a capability reference** (RTSP/PTZ/talk/SD support flags) |
| LocalDB (sqlite, `LocalDB.dll`) | `LocalDeviceDB(Series, SerialNO, MAC, IPv4Address, IPv4SubnetMask, DeviceType, Port, NumberOfEncoders, NumberOfHardDisk, DeviceSoftw…)`, `CAMERA_TABLE(KEY, NAME, USERID)`, `RECORD_TABLE(KEY, NAME, USERID, TIME, INNER, OUTER)` | **Yes:** `LocalDeviceDB` IPv4 address and port are a good LAN device-list seed. The DB file was not found in the install folder; it is probably in the user profile (not inspected). |

Import plan *(proposal)*: a one-time importer would read device names (UserConfig `Name`), LAN addresses (LocalDeviceDB IPv4/Port) and layout (PlayScene `LayoutCount`). Secrets (verification code, PermanentKey) must be re-entered by the user into CamDeck's secret store and never copied over.

## 5. Disk size per component (MB, `du -sm`)

| Component | MB | Notes |
|---|---:|---|
| **Total install** | **752** | 110 top-level entries |
| `cef/` | 358 | Chromium Embedded (x64), used only for pay/trial pages |
| `EzvizPlayctrlProcess/` | 157 | win32 112 + win64 46; each has Qt5 + OpenCV 4.8 + FFmpeg |
| `RemConfig/` | 51 | Hikvision remote config UI |
| `log/` | 37 | TRACE logs |
| `hplugin/` | 18 | netstream 13 (CAS, P2P, RTSP, SRT, ezrtc, MQTT) + Client_DataCenter |
| `HCNetSDKCom/` | 18 | HCNetSDK components |
| `plugins/` | 17 | Qt plugins |
| duplicates `*1.dll`, `*1.exe`, `is-*.tmp` | 19 | installer leftovers |
| `CoverImg/` | 8 | device thumbnails |
| `sadp/` | 2 | SADP + npf |
| Root binaries | — | QtWebKit4 12.2, QtGui4 8.0, EzvizStudio.exe 5.2, PlayCtrl 4.8, QtCore4 2.4, SuperRender 1.3, HWDecode 1.3, QtNetwork4 1.0, HCNetSDK 0.8, AudioIntercom 0.4, libcurl 0.3, EzvizCfgManager 0.2, LocalDB 0.04, NetworkApi 0.03 |

About 70% of the footprint (CEF + PlayCtrlProcess + RemConfig + logs) is unrelated to showing an RTSP stream.

## Open items

- Confirm on a real H8c that RTSP and ONVIF are enabled and reachable on the LAN, and whether ONVIF PTZ works. This needs owner action and must not be done by running Studio.
- Find where LocalDB's sqlite file lives in the user profile. Inspect its structure only.
- Find where `NetworkApi.dll` gets its hosts; try a UTF-16 string search if it matters.
