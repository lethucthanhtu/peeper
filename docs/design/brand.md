# Peeper brand

Peeper (formerly CamDeck) is "Beeper for cameras": one friendly window onto the cameras at home.
Assets live in `assets/brand/`; `scripts/brand-export.py` regenerates every PNG and the ICO.

## The name

"Peek" is a quick, harmless look; "peep" is also the small sound a chick makes; "-er" and the
vowel pattern echo Beeper. The risk is "Peeping Tom". Everything below is built so that Peeper
is a look at *your own home*: warm, open, daylight, never a keyhole or an eye.

## The mark

**A house that is also a chat bubble, with one lit window.**

- House silhouette = home, safe, yours. The bubble tail = the Beeper idea: your home talks to you.
- The amber window is a rounded 16:10 screen: it is both a lit window and a live camera tile.
- No eye, lens, pupil, binocular, keyhole or crack. A rounded rectangle cannot read as a gaze.
- Flat, two colours, one shape plus one rectangle. Edges sit on a 4-unit grid of a 64 grid, so
  the 16 and 32 px renders land on whole pixels. Checked at 16/24/32/256 on light and dark.
- `peeper-mark-mono.svg` is one colour with the window as a hole (tray; works on any taskbar).

## Palette

| Role | Name | Hex | Notes |
| --- | --- | --- | --- |
| Primary | Peeper Blue | `#2563D9` | White text on it 5.43:1 (AA). On Cream 5.13:1, on white 5.43:1. On Night only 3.45:1, so use for shapes and large text there, never body text. |
| Primary on dark | Sky | `#6FA3FF` | Links and accent text on Night 7.46:1, on Surface 6.87:1. |
| Accent | Porch Amber | `#FFB938` | The lit window. Ink on Amber 9.29:1. Never text on light (1.62:1). Brand-only: not a status colour. |

| Neutral (light) | Hex | Contrast on Cream `#FBF8F3` |
| --- | --- | --- |
| Cream (background) | `#FBF8F3` | - |
| Paper (surface) | `#FFFFFF` | - |
| Ink (text) | `#1B2230` | 15.04:1 |
| Slate (secondary text) | `#596273` | 5.80:1 (6.14:1 on Paper) |
| Line (borders, decorative) | `#E4DED3` | not text |

| Neutral (dark) | Hex | Contrast on Night `#101216` |
| --- | --- | --- |
| Night (background) | `#101216` | - |
| Surface | `#181B21` | - |
| Ink (text) | `#F1EFEA` | 16.31:1 |
| Mist (secondary text) | `#A3AAB6` | 8.02:1 (7.38:1 on Surface) |
| Line | `#2A2F37` | not text |

Note for the theme work: `theme.rs` `ACCENT_FILL` (`#2868D6`) is already close to Peeper Blue,
and `ACCENT` (`#5B9BFF`) to Sky. The light neutrals are warm-tinted on purpose (homely, not clinical).
Status colours (online green, warning amber, danger red) stay as in `theme.rs`; the brand amber
must not be used for status.

## Typography

Wordmark: **Nunito ExtraBold (800)**, "Peeper" in title case, tracking -1%. Rounded terminals
match the soft mark; Nunito (SIL OFL) covers full Vietnamese diacritics. The wordmark is
converted to outlines in the SVGs, so no font is needed at runtime. The app UI keeps its existing
UI font; the brand font is for the logo, store and marketing text only.

## Files

`peeper-mark.svg`, `peeper-mark-mono.svg`, `peeper-wordmark-{light,dark}.svg`,
`peeper-lockup-{light,dark}.svg` (`light` = for light backgrounds, `dark` = for dark backgrounds),
`png/peeper-mark-{16,24,32,48,64,128,256,512}.png`, `png/peeper-mark-mono-{black,white}-{16,24,32}.png`
(tray), `peeper.ico` (16/24/32/48/64/256, PNG-encoded entries).

## Use

- **Clear space:** one lit-window height (about a third of the mark's height) on every side.
- **Minimum size:** mark 16 px (title bar, tray); lockup 24 px tall; wordmark alone 64 px wide.
  Below 24 px use the mark alone.
- **Do:** use the colour mark on Cream, Paper, Night or Surface; use the mono mark for the tray
  and one-colour print; keep the window amber and the house blue.
- **Don't:** add an eye, lens, pupil, shadow, gradient or glow; recolour the window blue or the
  house amber; rotate, stretch or outline the mark; put the colour mark on a busy photo or on
  Peeper Blue; set the wordmark in another font.

## Tagline

- Vietnamese: **Ngó nhà, mọi lúc.**
- English: **Peek at home, anytime.**

## Microcopy tone

- Speak like a person at home, not a security console: "Cổng trước đã sẵn sàng", not "Stream established".
- Say what happened and what to do next, in one short sentence; no blame ("Chưa kết nối được. Thử lại nhé?").
- Calm, not alarmist: alarms state the fact and the place ("Có chuyển động ở Sân sau"), no capitals, no exclamation marks.
- Always "your home / nhà bạn", never "target", "surveillance" or "monitoring subjects".
- Vietnamese first and fully diacritic-correct; English is the same sentence, not a translation exercise.

## Rejected concepts

- **Chick** ("peep" the bird): cute, but a mascot with eyes drifts toward toy/pet and away from cameras.
- **Lens / aperture ring or an eye**: the category cliché and exactly the "peeping" reading to avoid.
- **Door ajar with light spilling out**: friendly in theory, but a crack you look through is the keyhole idea again.
- **House with a triangle roof over a round window**: it reads as the all-seeing eye; the rounded rectangle window fixes that.
