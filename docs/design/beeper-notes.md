# Beeper Desktop notes

What we took from Beeper Desktop's sidebar and title bar for the Hearth shell. Read only: the
app's CSS was inspected, nothing was run or copied. Every value below maps to an existing theme
token; no new colours.

## What Beeper does

| Area | Beeper | Camdeck mapping |
|---|---|---|
| Row | 32 px pill rows, 13 px name, 12 px detail | Camera row keeps two lines (name, state), `radius::CONTROL` |
| Section header | Muted 12 px, padding 12/9/6, no accent | Group header: `text_muted` caption with count, same row shape |
| Badge | 8 px dot, one colour per state | `status_dot` / `StatusTone` (also used in the bridges popup) |
| Header | 36 px high, 28 px toggle top-left, pill search | Rail toggle top-left, search in the camera list (the title bar pill was removed) |
| Hover | 0.1 s transition | `hover_fade`, `HOVER_FADE_SECS` = 0.1 |
| Density | 2 / 4 / 6 / 8 px steps | `space::XS / SM / MD / LG` |
| Modal | Centred 13 px / 600 header, 10 px frame radius | `modal.rs` frame and header (unchanged) |

## Applied

- Title bar: notification and preset-schedule buttons next to the window controls. (A search pill was here until it was removed; it only opened the camera list.)
- Sidebar: the home button is gone; the toggle sits where it was.
- Camera list: hover tint fades in over 0.1 s; the selected bar sits inside the rounded row.
- Accounts and bridges popup: one card per bridge, status chip and dot, wrapped action row.

## Not applied

- 32 px single-line rows: a camera row carries a state word under the name, which operators
  read at a glance, so the two-line 46 px row stays.
- Sentence-case section headers: the Hearth mockup uses capitals with a count.
