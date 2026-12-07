# EZVIZ Studio static RE: image flip and mirror

Read-only static analysis of `E:\Applications\Ezviz Studio` (2026-12-06; binary never executed, folder untouched, all real identifiers redacted). Companion design and fix plan: [flip-mirror.md](../research/flip-mirror.md).

## 1. Cached H8c hardware ability XML

In `E:\Applications\Ezviz Studio\Abilities\CS-H8c-R100-1K2WKFL<SERIAL>\`:

- `IPCFrontParameter.xml` lists hardware mirror support in two stream/profile blocks:
  ```xml
  <Mirror>
      <Range>0,1,2,3</Range>
      <Default>0</Default>
  </Mirror>
  ```
  Standard Hikvision/EZVIZ IPC enum: `0` = normal, `1` = left-right (horizontal), `2` = up-down (vertical), `3` = centre (180° flip).
- `DeviceSoftHardware.xml` reports `RtspSupport=1`, `PtzSupport=1`, `MultipleStreamSupport=1`, `SubStreamSupport=1`.

The H8c hardware supports 180° flip (as well as horizontal and vertical mirror).

## 2. Capability gating in EZVIZ Studio

- `hplugin\Client_DataCenter\Client_DataCenter.dll` (`0x10031ae4..0x10031b8e`) maps device JSON capability flags onto fields of the device struct:
  - `ptz_top_bottom` -> `[dev + 0x3e8]`
  - `ptz_left_right` -> `[dev + 0x3ec]`
  - `ptz_preset` -> `[dev + 0x3f0]`
  - `ptz_center_mirror` (`0x000a8018`, `0x000a58b4`, `0x000a4804`) -> `[dev + 0x3f4]`
  - `ptz_close_scene` -> `[dev + 0x3f8]`
- `EzvizStudio.exe` (`0x004310b0..0x0043110c`, xrefs `0x58b37f`, `0x594924`) inspects `supportExt` and `ptz_center_mirror` to show/enable `PBtn_CenterMirror` (`"Flip"` at `0x0036d68d`, `"Image Flipping"` at `0x0037eebd`).
- In the v3 pagelist API (`GET /v3/userdevices/v1/resources/pagelist`), the corresponding `supportExt` key is `"37"` (`SupportMirrorCenter`), matching `pyEzvizApi` and `src/camdeck-bridge-ezviz/src/api/http/controls.rs:26`.

## 3. HTTP client (`LibDataAccess.dll`) has no flip endpoint

Scanning all 90+ URL path strings in `hplugin\Client_DataCenter\LibDataAccess.dll` (`0x000129b4..0x000134a0`) finds `v3/userdevices/v1/resources/pagelist`, `api/device/configMotionDetectArea`, `api/camera/setVideoLevel`, `api/device/preset/*`, and related calls, with **zero** HTTP paths mentioning `mirror`, `flip`, `ImageFlip`, `iot-feature`, or `basics/v1`.

EZVIZ Studio does not flip cameras over HTTPS; it uses CAS `DisplayCtrl`.

## 4. End-to-end CAS `DisplayCtrl` call chain

Disassembly (`llvm-objdump`, x86) traces `PBtn_CenterMirror` straight to the wire XML:

1. **UI slot (`EzvizStudio.exe`):**
   - `PBtn_CenterMirror` (`0x4ca108`) -> `signalClickCenterMirror()` (`0x003e839a`) -> `slotClickCenterMirror()` (`0x5136c4..0x51373e`).
   - Pushes action `"START"` (`0x8205f0`) and command `"CENTER"` (`0x8205f8`), then calls `0x50fd00`.
2. **Command router (`EzvizStudio.exe` `0x50fd00`):**
   - At `0x50fd36`, compares command against `"CENTER"` (`0x81fd5c`) and branches to `0x4d9ee0` (DisplayCtrl) rather than PTZ movement (`UP`/`DOWN`/`LEFT`/`RIGHT` at `0x529b8e..0x529bc6`).
3. **Plugin IPC (`EzvizStudio.exe` `0x5bf7cf` -> `0x5ce080`):**
   - `0x5cdc50` builds JSON `{"Serial":"<serial>","Channel":<int>,"Command":"CENTER"}`.
   - `0x5cdd90` builds server JSON `{"casIP":"<ip>","casPort":<port>}`.
   - Dispatches plugin command `0x21` (`0x5ce1e8`) to `NetStream.dll` (`464C80B1-EC7B-4a68-B25F-3246CDEA3554`).
4. **NetStream (`hplugin\netstream\NetStream.dll`):**
   - `CV17DevConfig::ParseJsonDisplayInfo` (`0x100b38e0..0x100b3ba0`) parses `Serial`, `Channel`, and `Command`.
   - `CV17DevConfig::TaskDisplayCtrl` (`0x100b3560..0x100b38d0`) obtains the device `OperationCode` from CAS and calls `CASClient_DisplayCtrl` (`0x1013d8b4`).
5. **CAS wire payload (`hplugin\netstream\libCASClient.dll`):**
   - `CreateDisplayCtrlReq` (`0x1000d1e0..0x1000d380`) emits:
     ```xml
     <?xml version="1.0" encoding="utf-8"?>
     <Request>
       <OperationCode><operation_code></OperationCode>
       <Mirror Command="CENTER" Channel="1"/>
     </Request>
     ```
   - `CASClient_DisplayCtrl` (`0x10036d60..0x100370d2`) sends that XML over:
     - CAS relay (`SendTransferDataToCAS` at `0x10036f4e`): command ID `0x3466`.
     - Direct to device (`SendDataToDev` at `0x10036f88`): command ID `0x2036`.
   - `ParseDisplayCtrlRsp` (`0x10016570..0x100166fe`) parses:
     ```xml
     <Response>
       <Result>0</Result>
       <Detail Channel="1" Command="CENTER"/>
     </Response>
     ```

`Command="CENTER"` is a stateless 180° toggle; CAS exposes no read-state query for mirror orientation.

## 5. Local renderer transforms (`PlayCtrl.dll`)

`PlayCtrl.dll` exports `PlayM4_SetRotateAngle`, `PlayM4_SetOverlayFlipMode`, and `MP_SetReverseDisplayBuf`. Those transform local display buffers only and do not alter camera orientation.

## 6. 0.5.11 live failure and the IoT `ImageFlip` schema (2026-12-07)

On the owner's real H8c, 0.5.11 sent the IoT write and the cloud answered HTTP 200 with `meta.code 400 "Incorrect request parameter."`. The bridge did not log `msgDetail`, so the exact reason was invisible.

- **Schema (pyEzvizApi fixture):** the IoT feature `VideoAdjustment.ImageFlip` has two fields: `enabled` (bool) and `imageFlipStyle` (enum `LEFTRIGHT`, `UPDOWN`, `CENTER`, `AUTO`). 0.5.11 sent `{"value":{"enabled":<bool>}}` and left the style out.
- **Hypothesis (not verified live):** the missing `imageFlipStyle` is what the cloud rejected as an incorrect parameter. Secondary hypotheses: a wrong `resourceIdentifier` or `localIndex`, or an H8c that has no IoT `ImageFlip` at all.
- **Fix:** the IoT body is now `{"value":{"enabled":<bool>,"imageFlipStyle":"<style>"}}`. The style is the one read back from the device's own `ImageFlip` value when it is one of the four known names, otherwise `CENTER` (180 degrees, matching Studio's `Mirror Command="CENTER"`). Unknown or junk values are dropped, never forwarded.
- **Fallback:** when the IoT write is refused with vendor code `400`, the bridge tries the legacy `PUT /v3/basics/v1/devices/{serial}/1/CENTER/mirror` once. That result stays latched and unverified, and there is no retry loop. Other vendor errors do not fall back.
- **Diagnostics:** the refusal log now carries a masked `msgDetail` (serials, ids and long tokens hidden). The bridge logs `image flip written` with `path:iot` or `path:legacy`, and `image flip iot refused, trying legacy`.
- **Studio:** Studio has no IoT flip. It sends only the CAS `DisplayCtrl` `Mirror Command="CENTER"` (section 4), and the cached H8c ability XML lists `Mirror` range `0,1,2,3` (section 1).

### Imou

- `DV1019` and `DV1026` from `frameReverseStatus` / `modifyFrameReverseStatus` mean the capability or function is not supported. The Imou bridge maps both to `NotSupported`, so the Flip control reports "not supported" instead of a raw vendor error. `DV1020` and `DV1009` are left unchanged.
- **Deprecation note:** the legacy `frameReverseStatus` endpoint may be deprecated by the vendor in favour of the v2 `device.property.get/set` calls on `image.orient.enabled` (integer `0` normal, `1` reversed). The bridge does not use that path yet.
