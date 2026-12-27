//! The frames of the approved 2D map mockup and what the harness draws for each. The same table
//! is in `docs/design/map2d-output-check.md`; a test keeps the two in step.

#[cfg(feature = "map-shots")]
use crate::i18n::Lang;

/// A Map screen state the fixture can build from the code as it is today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scene {
    /// Cameras added, no map built, no camera live.
    Empty,
    /// A build running, three of seven cameras analysed.
    Scanning,
    /// The Gate camera turning by itself, before the build starts.
    ScanningPtz,
    /// A built map: seven cameras placed, two of them indoors, four areas, the Gate camera
    /// selected.
    Placed,
    /// The built map with story tracking on, after people walked from the Gate camera to the Yard
    /// and Side cameras: one person is on the way, another crosses the Garden camera.
    Predict,
    /// The same walks with the prediction switched off.
    PredictOff,
    /// The same walks with story tracking switched off.
    TrackingOff,
    /// The built map with three blind spots the owner drew.
    Blind,
    /// The built map with the Kitchen camera selected, the build guessing it is outside.
    Correct,
    /// The built map after the owner said the Kitchen camera is inside.
    CorrectDone,
    /// The built map with the last rebuild failed.
    ScanFailed,
    /// The first build failed: no map to keep.
    ScanFailedNoMap,
    /// A built map the build is unsure of: a rough scale, rough heights and fields of view for
    /// the Side and Garden cameras, the Garden camera selected.
    LowConfidence,
    /// The same rough scale with the Side and Garden cameras still in the tray.
    LowConfidenceTray,
    /// The Gate camera's field-of-view number editor.
    #[cfg(feature = "map-shots")]
    NumberEdit,
    /// The same editor after an invalid number.
    #[cfg(feature = "map-shots")]
    NumberError,
}

/// What the harness does with a frame.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(feature = "map-shots"), allow(dead_code))]
pub(super) enum Status {
    /// Drawn from the real Map screen code with the fixture `Scene`.
    Rendered(Scene),
    /// The code has no such state yet; `evidence` says where to look.
    NotBuilt { evidence: &'static str },
}

/// One frame of the mockup.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    /// The frame id, also the PNG name (`<id>.png`).
    pub id: &'static str,
    /// The mockup PNG it is compared with.
    pub mockup: &'static str,
    /// The build slice that owns the state.
    pub slice: &'static str,
    /// The state the harness draws, or the state the mockup shows when it is not built.
    pub state: &'static str,
    pub status: Status,
}

impl Frame {
    /// The language the frame is drawn in: `run`, or English for the frame that shows English.
    #[cfg(feature = "map-shots")]
    pub fn lang(&self, run: Lang) -> Lang {
        if self.id == "predict-en" {
            Lang::En
        } else {
            run
        }
    }

    /// `rendered` or `not-built`, as in the manifest and the doc table.
    pub fn status_word(&self) -> &'static str {
        match self.status {
            Status::Rendered(_) => "rendered",
            Status::NotBuilt { .. } => "not-built",
        }
    }
}

/// Every frame of the mockup, in its order.
pub(super) const FRAMES: &[Frame] = &[
    Frame {
        id: "index",
        mockup: "map2d-index.png",
        slice: "S1",
        state: "contents and legend of the mockup",
        status: Status::NotBuilt {
            evidence: "a page of the mockup itself, not a screen of the app",
        },
    },
    Frame {
        id: "empty",
        mockup: "map2d-empty.png",
        slice: "S1, S4",
        state: "seven cameras, no map, none live",
        status: Status::Rendered(Scene::Empty),
    },
    Frame {
        id: "scanning",
        mockup: "map2d-scanning.png",
        slice: "S4",
        state: "build running, 3 of 7 analysed",
        status: Status::Rendered(Scene::Scanning),
    },
    Frame {
        id: "scanning-ptz",
        mockup: "map2d-scanning.png",
        slice: "S4",
        state: "Gate camera turning by itself over a saved map, build not started",
        status: Status::Rendered(Scene::ScanningPtz),
    },
    Frame {
        id: "placed",
        mockup: "map2d-placed.png",
        slice: "S1, S3",
        state: "seven cameras placed, two indoors, Gate camera selected",
        status: Status::Rendered(Scene::Placed),
    },
    Frame {
        id: "blind",
        mockup: "map2d-blind.png",
        slice: "S6",
        state: "placed, three owner-drawn blind spots",
        status: Status::Rendered(Scene::Blind),
    },
    Frame {
        id: "predict",
        mockup: "map2d-predict.png",
        slice: "S2",
        state: "prediction for the Gate camera",
        status: Status::Rendered(Scene::Predict),
    },
    Frame {
        id: "predict-en",
        mockup: "map2d-predict-en.png",
        slice: "S2",
        state: "prediction, English",
        status: Status::Rendered(Scene::Predict),
    },
    Frame {
        id: "correct",
        mockup: "map2d-correct.png",
        slice: "S1",
        state: "Kitchen camera selected, guessed outside",
        status: Status::Rendered(Scene::Correct),
    },
    Frame {
        id: "correct-done",
        mockup: "map2d-correct-done.png",
        slice: "S1",
        state: "Kitchen camera set inside by the owner",
        status: Status::Rendered(Scene::CorrectDone),
    },
    Frame {
        id: "p-off",
        mockup: "map2d-p-off.png",
        slice: "S2",
        state: "prediction off",
        status: Status::Rendered(Scene::PredictOff),
    },
    Frame {
        id: "p-tracking-off",
        mockup: "map2d-p-off.png",
        slice: "S2",
        state: "story tracking off",
        status: Status::Rendered(Scene::TrackingOff),
    },
    Frame {
        id: "e-scan",
        mockup: "map2d-e-scan.png",
        slice: "S4",
        state: "placed, last rebuild failed",
        status: Status::Rendered(Scene::ScanFailed),
    },
    Frame {
        id: "e-scan-nomap",
        mockup: "map2d-e-scan.png",
        slice: "S4",
        state: "first build failed, no map",
        status: Status::Rendered(Scene::ScanFailedNoMap),
    },
    Frame {
        id: "e-low",
        mockup: "map2d-e-low.png",
        slice: "S1",
        state: "seven cameras placed, rough scale, Side and Garden cameras unsure",
        status: Status::Rendered(Scene::LowConfidence),
    },
    Frame {
        id: "e-low-tray",
        mockup: "map2d-e-low.png",
        slice: "S1",
        state: "rough scale, Side and Garden cameras in the tray",
        status: Status::Rendered(Scene::LowConfidenceTray),
    },
    Frame {
        id: "e-off",
        mockup: "map2d-e-off.png",
        slice: "S1, S3",
        state: "cameras offline",
        status: Status::NotBuilt {
            evidence: "no offline state: `sitemap_view/result.rs` only counts cameras skipped offline",
        },
    },
    Frame {
        id: "e-stale",
        mockup: "map2d-e-stale.png",
        slice: "S3",
        state: "map out of date",
        status: Status::NotBuilt {
            evidence: "no stale-map state: the Map screen never reads the age of the map; no `stale` in `ui/sitemap_view*` or `ui/map*` outside the 3D cache",
        },
    },
];

#[cfg(test)]
mod tests {
    use super::{FRAMES, Status};

    const DOC: &str = include_str!("../../../../../../docs/design/map2d-output-check.md");

    /// The rows of the frame table in the doc: every line that starts with "| `".
    fn doc_rows() -> Vec<Vec<String>> {
        DOC.lines()
            .filter(|l| l.starts_with("| `"))
            .map(|l| {
                l.trim_matches('|')
                    .split(" | ")
                    .map(|c| c.trim().trim_matches('`').to_owned())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn the_doc_table_lists_the_same_frames() {
        let rows = doc_rows();
        let want: Vec<Vec<String>> = FRAMES
            .iter()
            .map(|f| {
                vec![
                    f.id.to_owned(),
                    f.mockup.to_owned(),
                    f.slice.to_owned(),
                    f.state.to_owned(),
                    f.status_word().to_owned(),
                ]
            })
            .collect();
        assert_eq!(rows, want, "docs/design/map2d-output-check.md frame table");
    }

    #[test]
    fn ids_are_unique_and_every_unbuilt_frame_says_why() {
        let mut ids: Vec<_> = FRAMES.iter().map(|f| f.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), FRAMES.len());
        for f in FRAMES {
            if let Status::NotBuilt { evidence } = f.status {
                assert!(!evidence.is_empty(), "{}", f.id);
            }
        }
    }
}
