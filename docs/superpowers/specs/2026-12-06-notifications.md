# Notifications: preview toasts, quiet startup, event-kind settings

Status: accepted (owner backlog 5.1.5, 5.1.6). Date: 2026-12-06.

## 1. Preview image in toasts

- A toast for a camera event shows a picture when Peeper has one:
  - **Cloud alarms** with `has_picture`: the event picture the bridge already fetches.
  - **Local detection** (motion/person inside the detection area): the frame the
    detector just analysed. The worker keeps a small RGB copy of that frame only
    when it found something.
- Every picture is decoded, downscaled to fit 364x180 (aspect kept) and written as
  JPEG to `<data>/toast-cache/`. The file name is a hash of the alarm id, so ids
  (which can carry device serials) never reach the file system. The toast uses the
  local file path. No vendor or cloud URL goes into the toast XML or the logs.
- The cache is pruned on every write: files older than 7 days go, then the oldest
  files go until at most 300 are left.
- No picture, an empty picture or one that does not decode: the plain text toast.

## 2. Quiet startup

- **Old event**: an event stamped before the moment Peeper started
  (`AppState::started_at`). Old events never show their own toast; they still fill
  the notification centre as before.
- **Missed event**: an old event stamped after the *last-seen marker* and that
  would have toasted (notifications on, camera on, kind on). The marker is the
  file `<data>/notify-seen` holding unix seconds. Peeper rewrites it every
  10 s while it runs and once on a clean exit, so it says when Peeper last ran.
- **History batch**: per camera, the 2 minutes after its first old event
  arrives. The batch opens whenever history arrives, so a slow login (MFA,
  captcha) still gets its summary. Old events that arrive after the batch has
  closed (a reconnect) are not counted. Inside an open batch, an event stamped up
  to 5 minutes in the future (later than it arrived) also counts as old, so a
  camera clock that runs ahead does not toast its history one by one. An event
  stamped by the time it arrives, or a camera with no open batch, is live.
  With no marker (first run, or the first run after this change) nothing counts
  as missed.
- New setting Settings > Notifications > **At startup** (`at_startup` in
  `[notifications]`):
  - `summary` (default): about 10 s after the first missed event arrives, one toast
    "N events while Peeper was closed". Nothing when N = 0 or Do Not Disturb is on.
  - `nothing`: no startup toast.
- Old config files without the key load with `summary`.

## 3. Settings > Notifications redesign (ui-dna §3.7)

- Cards in order: General (on/off, Do Not Disturb, At startup), then one card per
  event group (People & movement, Sound & doors, Safety, Camera & system), then
  Cameras.
- Every event kind is one `toggle_row`: label, a one-line description, switch on the
  right, AccessKit `Switch` with the kind name. Rows share the settings row height.
- The Cameras card says that event kinds apply to all cameras and a camera switch
  silences that one camera.
