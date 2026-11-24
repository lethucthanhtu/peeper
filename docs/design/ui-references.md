# UI references for the CamDeck V2 redesign

Desktop and mobile camera viewers we studied before the V2 redesign. Each entry gives a link, a
one-line summary, and what CamDeck adopts (or explicitly avoids). Nothing here is copied: we take
interaction patterns, not artwork, names or layouts.

| Product | Link | In one line | What CamDeck adopts |
|---|---|---|---|
| EZVIZ PC Studio | <https://www.ezviz.com/data-download> | The incumbent desktop client our users come from: device list on the left, split grid, toolbar under the video. | Left device list with online dots; 1/4/9 split buttons; double-click a tile to fill the window. We avoid its light chrome, tiny icons and modal-heavy settings. |
| EZVIZ mobile app | <https://www.ezviz.com/app> | Card list of cameras; a camera opens into a live view with a round PTZ pad and snapshot/record under it. | The round D-pad with a centre dot, and "snapshot" as one obvious camera icon. Plain status words ("Ngoại tuyến") over error codes. |
| UniFi Protect | <https://ui.com/camera-security> | Dark, quiet live view; tile chrome only on hover; one blue accent. | Near-black tile background, chrome that appears on hover, a single blue accent, a "Liveview" grid picker as a segmented control. |
| Frigate | <https://frigate.video> | Open-source NVR with a web UI: camera grid, state badges, events timeline. | Small status badges per tile, a calm empty state, keyboard-friendly layout. The timeline is the model for the later playback screen (placeholder now). |
| Blue Iris UI3 | <https://ipcamtalk.com/wiki/ip-cam-talk-cloud-and-blue-iris-ui3/> | Dense power-user web UI for Blue Iris with keyboard PTZ and a right-click menu per camera. | Arrow-key PTZ on the selected tile, speed control, a context menu to assign a camera to an empty slot. |
| Synology Surveillance Station | <https://www.synology.com/surveillance> | Desktop-like client: collapsible left panel, layout picker, per-tile overlay toolbar. | Collapsible left sidebar, toolbar actions acting on the selected tile, per-tile hover bar (fullscreen, snapshot). |
| Hikvision iVMS-4200 | <https://www.hikvision.com/en/support/download/software/ivms4200-series/> | Classic Windows VMS: device tree, window-division picker, tile toolbar with PTZ panel. | Window-division vocabulary (1/4/9), PTZ speed slider. We avoid its separate docked PTZ panel and dense toolbars. |
| HikCentral Professional | <https://www.hikvision.com/en/products/software/hikcentral/> | Enterprise VMS successor with a cleaner dark theme and status colours. | Status colour scale (online green, warning amber, danger red, offline grey) used only for state, never decoration. |

## Principles drawn from the set

1. Video first: tiles are near-black, chrome is thin and appears on hover or selection.
2. One accent (blue) for selection and the primary action; green/amber/red only for camera state.
3. Every failure state says what happened in Vietnamese and offers the one action that fixes it.
4. Mouse and keyboard both work: click selects, double-click or Esc toggles fullscreen, arrows drive PTZ.
