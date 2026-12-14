# UI output check

How a built screen is checked against its approved mockup before a slice is called done. The 2D
map is the worked case: [map2d-output-check](map2d-output-check.md).

The approved mockup (HTML, notes and one PNG per frame) is kept by the owner, outside the repo.
Do not copy it, or its PNGs, into the repo.

## Roles

- **Writer**: builds the screen and fixes deviations. The writer never judges its own output.
- **Reviewer**: did not write the code. Compares each rendered frame with the mockup frame and
  fills the check table.
- **Second reviewer**: runs on a different model or by a different person. Fills the same table
  on its own, before it reads the first reviewer's table.
- **Visual pass**: one more reviewer that only looks at each PNG for defects of its own: cut
  captures, overlapping text or controls, clipped labels, empty space where content should be.
  It does not compare with the mockup.

## Steps

1. **Render.** Draw every frame the code has with the screen's harness (for the 2D map, the
   command in [map2d-output-check](map2d-output-check.md#render-the-frames)). The harness writes
   one PNG per frame and a `manifest.json` that names the mockup frame, the slice and the
   status (`rendered` or `not-built`) of each. With the mockup folder given, it also writes a
   side-by-side image per frame: the mockup on the left, the build on the right.
2. **Compare.** Each reviewer fills the check table below for every frame in the manifest.
3. **Record deviations.** Each deviation names the frame, the element, the mockup value, the
   build value and a severity.
4. **Fix and rerun.** The writer fixes, renders again, and the reviewers check the changed
   frames again. Repeat until no deviation is open.
5. **Keep the table.** The final table goes into the slice report, next to the slice's tests.

## Check table

One row per frame and aspect. Status is `pass`, `deviation` or `not-built`. The rows below are
an example of the format, not findings.

| Frame | Aspect | Status | Element | Mockup | Build | Severity |
| --- | --- | --- | --- | --- | --- | --- |
| `placed` | layout | `pass` | | | | |
| `placed` | sizes | `deviation` | side panel width | 360 px | 300 px | minor |

Aspects, each checked for every rendered frame:

- **Layout**: what sits where, alignment, order, what is visible without scrolling.
- **Sizes**: widths, heights, padding and gaps, in pixels at one pixel per point.
- **Colours and contrast**: fills, text and accent colours, states (hover is not drawn), and
  contrast of text on its background.
- **Text and i18n**: every label in the mockup's language; the other language must fit too.
- **States**: the state the frame shows (empty, running, failed, offline) and what each control
  offers in it.
- **Numbers**: counts, percents, units and their rounding.

Severity:

- **blocker**: wrong meaning, a missing action the frame needs, or unreadable text.
- **major**: a visible layout, size or colour difference a user would notice.
- **minor**: a small offset or spacing difference.

## Rules for reviewers

- A frame title with "(proposed: ...)" in the mockup marks something the code does not have.
  Mark it `not-built`, not a deviation.
- A state the harness lists as `not-built` is not faked and not a deviation. Its evidence in the
  manifest says where to look.
- Before calling a label invented, grep the i18n files and the components for it. The label may
  come from shared code.
- Before claiming a size or padding deviation, read the value in the mockup's CSS. Do not measure
  it from the PNG alone.
- Check meaning, not only copy: the same words on a control that does something else is a
  deviation.
- A line or seam that only shows in the harness's PNG (for the 2D map, at the tile edges) is a
  harness bug. Report it to the writer of the harness, not as a deviation of the screen.
