# Investigation report

_No brief was recorded for this investigation._

## What we looked at

- AudioIntercom.dll (pe)
- Client_DataCenter.dll (pe)
- EzvizCfgManager.dll (pe)
- EzvizDeviceDiscover.dll (pe)
- EzvizStudio.exe (pe)
- HCNetSDK.dll (pe)
- HWDecode.dll (pe)
- LibDataAccess.dll (pe)
- LocalDB.dll (pe)
- MsgCenterQt.dll (pe)
- NetStream.dll (pe)
- NetworkApi.dll (pe)
- PlayCtrl.dll (pe)
- PlayCtrlProcess.exe (pe)
- PushClient.dll (pe)
- RTSPClient.dll (pe)
- SPUpDateClientLib.dll (pe)
- Sadp.dll (pe)
- ShowRemConfig.dll (pe)
- VShowToolKit.dll (pe)
- ezrtc.dll (pe)
- libCASClient.dll (pe)

## What we found

_No findings have been recorded yet._

## Open questions

_None outstanding._

## How this was done

- **Mode:** Deep (the original's code and files could be read)
- **Engines:** builtin
- **Limitations:**
  - only strings stored in the file are searched (absence is not proof)
  - toolchain and packer hints come from markers that can be faked or borrowed

## Evidence ledger

- `ev_72bca9b51277c48d1d7677058aa803946f5bf9654a0338a1d0c436c036c07b37` **core_target_triage** — EzvizStudio.exe is a program for Windows, built for x86 (32-bit). It looks like it was made with Qt. Its internal names were removed (stripped), so most functions will have generated names. (Seen it)
- `ev_5109a41750c17c435ef5d02f7dc5d372e4ccdaca92952576211964567465ba54` **native_strings_find** — 28 strings match "(ezviz|ys7|hik)[a-z0-9.-]*\.(com|net|cn)". (Seen it)
- `ev_5123925c1fe2869ff083f862e4d92d0f579be8c22c6ebfd42cec9d2a5a445982` **native_strings_find** — 75 strings match "https?://[^ "]+". (Seen it)
- `ev_887c036b707d94852499b222b1e9a8ef30eafda906514979b906f4f13d1a7fda` **native_strings_find** — 28 strings match "\.(ezviz|ys7|hik|ezvizlife|ezvizru|hik-connect)[a-z0-9.-]*". (Seen it)
- `ev_a20b1bf31bfa4acbee032dbf9b6b661db638e2a4ba785fb42477e88ca86d3bed` **native_strings_find** — 74 strings match "(rtsp|isapi|sadp|onvif|p2p|stun|upnp)". (Seen it)
- `ev_ceaa864368c911576dddc0a46c10730aee20e7de2a3c176cb61f6d8ebc99519b` **native_strings_find** — 1685 strings match "(ptz|talk|intercom|playback|cloud|sdcard|nvr|snapshot|capture|upgrade|alarm|layout|split)". (Seen it)
- `ev_4b4368602831cbd4e932f3ad508f567e0387e97398dd2044425cc243f9722f75` **native_strings_find** — 159 strings match "(QProcess|PlayCtrlProcess|cef|subprocess|QWebView|WebKit)". (Seen it)
- `ev_de89763da860f7990f5a9724e6e3ab0c8d49971314f5fec7c3ccec738ed687ee` **native_strings_find** — 151 strings match "(QTimer|interval|heartbeat|poll|refresh)". (Seen it)
- `ev_f253533d75997cadd3a7c273d4eb3cdd5c8a07c280cfca41ea661853be6ed87d` **native_strings_find** — 9 strings match "\.(ini|xml|db|sqlite|json|dat)$". (Seen it)
- `ev_616dc33631b74c46d7682bcc39a36bb30c3f238573b4939fc9ace4c7d97c5011` **native_strings_find** — 0 strings match "https?://[^ "]+". (Seen it)
- `ev_2e79f9a1ff40e5f44d5cf651d2e381a96636304a52448f0893220f569a8dcd3c` **native_strings_find** — 0 strings match "(ezviz|ys7|hik)[a-z0-9-]*\.(com|net|cn)". (Seen it)
- `ev_ec92b42b0fd6f7fa6540a8c169ceb32ecb968bf80872b1375450f59e45270b51` **native_strings_find** — 0 strings match "^/?(api|v3|v2|service|user|device|camera)/[A-Za-z0-9/_!.-]+". (Seen it)
- `ev_238ec295a634c4faaee816511097b8a83b4a48debceac187b9979e9d2365d541` **native_strings_find** — 89 strings match "(NET_DVR_(Login|RealPlay|PTZ|StartVoiceCom|PlayBack|GetDVRConfig|SetDVRConfig|Capture|FindFile|Upgrade|SetupAlarm|StartListen)[A-Za-z_0-9]*)". (Seen it)
- `ev_96b7d877cf507a6a6971f6493a9ad52f0d72b8a6914761d64acc6eb445338c6d` **native_strings_find** — 72 strings match "(rtsp|ISAPI|8000|554|http)". (Seen it)
- `ev_4e3b705284fe5bf72471e017b92a5dea2f5fd01d50697ac3bca3a8b16083974a` **native_strings_find** — 22 strings match "\.dll$". (Seen it)
- `ev_ac941810f7153bb03738c493d6319bc951ecdfa7e0c1e38242b0a520d3c48ebe` **native_strings_find** — 57 strings match "(sadp|multicast|239\.|37020|upnp|discover|broadcast)". (Seen it)
- `ev_30a7967cca4023cfe69577a2a547b9727e3615321bfac80cfbb09603f1c4921c` **native_strings_find** — 301 strings match "(239\.|37020|multicast|npf|pcap|Probe|SADP)". (Seen it)
- `ev_f03cd1807e8c2cd79ea480d5692301167dd796e83fd028bd3cff18c67a07d4ce` **native_strings_find** — 10 strings match "(CREATE TABLE|INSERT INTO|SELECT|\.db)". (Seen it)
- `ev_7db97336dc2ff49bd4ad676d830e51b2a0e269b0252cf21f079178daff478d46` **native_strings_find** — 87 strings match "(\.ini|\.xml|Cfg_|ConfigMgr_|layout|split|window|Path)". (Seen it)
- `ev_ad36843cc273124c8f674ecebce8a1ad7b188482c09561ce6aa29e50843874e6` **native_strings_find** — 2 strings match "(alarm|push|mqtt|message|https?://)". (Seen it)
- `ev_3a3e085e6ff37d9465a256cde7813537a6d5c8d08f8166dd8a1a341d01eede4b` **native_strings_find** — 596 strings match "(rtsp|p2p|cas|vtdu|vtm|stun|relay|cloud|playback|talk|ptz|https?://)". (Seen it)
- `ev_0747853fecd47f7530c8f4d1784c24888c9526c28ee29e62d7aa6c4f321f190b` **native_strings_find** — 777 strings match "(rtsp|p2p|vtdu|vtm|stun|relay|ptz|talk|port|\.com)". (Seen it)
- `ev_2ad5329c5431cc27e51b7495c16c26d044fc78d0eb4bbec5a70c02c1ae2ec036` **native_strings_find** — 139 strings match "(rtsp|RTSP/1\.0|DESCRIBE|SETUP|PLAY|Authorization|554)". (Seen it)
- `ev_c599ef990136d1229f07517e9a7dd8ec2be9ea15f93f305a72ad72a35a83c779` **native_strings_find** — 132 strings match "(mqtt|push|https?://|\.com)". (Seen it)
- `ev_2a9b61324c1e4ece5d004768aac0d6cd395371eda6bed291519320d596a14abf` **native_strings_find** — 376 strings match "(webrtc|ice|stun|turn|sdp|rtc)". (Seen it)
- `ev_4b6b6bcf9153b9b613d4f529586201560563667ed1ec128deac0a2979c4f6c8e` **native_strings_find** — 31 strings match "(https?://|update|upgrade|\.xml|\.exe)". (Seen it)
- `ev_a6212576ee5213dda88941b6181cada67fa126f65035f7b16d3f04040246576e` **native_strings_find** — 11 strings match "(G711|G722|G726|AAC|opus|talk|intercom|echo)". (Seen it)
- `ev_bafd995c23f04759beaf58f3e1ef5f63a6374f9ef3df0d21918ed3e5fb310f33` **native_strings_find** — 372 strings match "(D3D|DXVA|d3d9|GDI|DirectDraw|HWDecode|hard|H264|H265|HEVC)". (Seen it)
- `ev_8bae9cf2cd9ea791073e3dd214182725f739ef161eb15f3b51b9cf732f14c820` **native_strings_find** — 43 strings match "(D3D|DXVA|d3d9|cuda|nvcuvid|intel|qsv|H264|H265|HEVC)". (Seen it)
- `ev_efb91b2a35227798d699be1a37ee005eebdfd5e224469b3dcce60119da8f4ae6` **native_strings_find** — 147 strings match "(port|socket|tcp|127\.0\.0\.1|localhost|shared|pipe|PlayM4_|render|D3D)". (Seen it)
- `ev_39e516ae8fcb4560b6a926b9b5d66fd218822abff6cae0893d195f5af2f29a0b` **native_strings_find** — 248 strings match "(CREATE TABLE|sqlite|\.db|SELECT|INSERT|layout|device)". (Seen it)
- `ev_445fa2f98e7a044588d28cf4a716a49a9518c6367f7ecfadb2afa69a4aa19c42` **native_strings_find** — 0 strings match "(CREATE TABLE|sqlite|\.db|SELECT|INSERT|sasl|mongo|redis)". (Seen it)
- `ev_5289582887318edce073743ee07d235b4b2d858c63f0d4640aaf948990a8bdb4` **native_strings_find** — 140085 strings match "(NET_DVR_|ISAPI|config|Cfg)". (Seen it)
- `ev_08e88e813b43278fff17d7c4cedd95ed1110937539e92e0d35493f027066e415` **native_strings_find** — 6 strings match "(record|capture|snapshot|avi|mp4|\.jpg|\.bmp)". (Seen it)
- `ev_88be816bb22ed0a367b4c46483f05e388175fc9cceaa31c1647ebbb93fccacaa` **native_strings_find** — 46 strings match "^NET_DVR_[A-Za-z0-9_]+$". (Seen it)
- `ev_75212e672278396c47a8135dd28b441e57ddf64bd0134f900597e5765cc20012` **native_strings_find** — 71 strings match "^PlayM4_[A-Za-z0-9_]+$". (Seen it)
- `ev_21af0b998ba56ee9de193354bbd6e8f5edf6458f13e17415cc663b05a188e5fc` **native_strings_find** — 150 strings match "(HCNetSDK|PlayCtrl\.dll|Sadp|DDiscover_|LocalDB_|ConfigMgr_|NetStream|Client_DataCenter|hplugin)". (Seen it)
- `ev_304836f5a17c79117569a79863f411fbc0ec061065d45de27ed32615240dff38` **native_strings_find** — 491 strings match "(Preview Type|preview_|StreamType|LAN|local preview|direct|VTDU|VTM|relay|ESDK|CAS_)". (Seen it)
- `ev_9e169163db9ff1fea36739f8487ef4e4057e6310ce6794eeb6e5eff88139b3e8` **native_strings_find** — 819 strings match "(layout|Split|screen ?num|wndNum|WndCount|1x1|2x2|3x3|4x4|multi)". (Seen it)
- `ev_2d62f0d1790c1a108be7f3a5489de6ab29ee96b53113b2d40434659df7609111` **native_strings_find** — 189 strings match "(talk|VoiceTalk|intercom|audio)". (Seen it)
- `ev_a07c444b8441a001443a39a3d08c7e5bfebe02056694183a2071940d63b60eff` **native_strings_find** — 427 strings match "(SD card|cloud storage|NVR|playback|record)". (Seen it)
- `ev_a1cc8d50574740b2c8a7bbb45093da3c469f09c06149cacbe783547638cf2161` **native_strings_find** — 5 strings match "^[A-Za-z_]+\(|^NetStream_[A-Za-z0-9_]+". (Seen it)
- `ev_1cffbed758843a1eacc0c6d125137ea3eecac59a2c145db001b728fce91340fd` **native_strings_find** — 0 strings match "^DataCenter_[A-Za-z0-9_]+|^/api/|^/v3/|^/v2/". (Seen it)
- `ev_27270a4580ad155cd3f4720fedce5e02b788313cd3164b0448ccdfea6715484b` **native_strings_find** — 5 strings match "(https?://|\.com)". (Seen it)
- `ev_5caa795a0507d38be16c885b7519e234f89c2b6d10beac5d1a0a5398bf9e840d` **native_strings_find** — 139 strings match "(?i)ptz". (Seen it)
- `ev_1678c61ce3a5f50f47c62bfe04d5dbb5e9a0ec86c1bde979149140dc675141de` **native_strings_find** — 6 strings match "(?i)ptz". (Seen it)
- `ev_3fd290eab3f011b7cda427ac3b734dbf8ebbb0ebaab8be31f6f44f343679b0de` **native_strings_find** — 14 strings match "(?i)ptz". (Seen it)
- `ev_7223866005afec19ee2311b74fc23f8355f1b6c16975f3378b3cd4daa8426db5` **native_strings_find** — 16 strings match "(?i)ptz". (Seen it)
- `ev_490393643738a6ce754e66150154feb2f3663a267992490980d28afae9f141c7` **native_strings_find** — 0 strings match "(?i)(rtsp|:554|ISAPI/Streaming)". (Seen it)

