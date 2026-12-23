//! No frame reaches the disk unless the mask search finished, and what is written is masked.

use std::path::Path;

use camdeck_core::ids::DeviceId;
use camdeck_pano::manifest::{
    Anchor, MANIFEST_FILE, MaskClass, ScanManifest, ScanMode, StartOrigin,
};
use image::RgbImage;
use time::macros::datetime;

use super::super::store::{ScanFolder, ScanStart};
use super::super::stub::Stub;
use super::*;
use crate::detect::{Class, Detection, NormRect};

const RED: [u8; 3] = [200, 20, 20];

fn folder(root: &Path) -> ScanFolder {
    let device = DeviceId::new("cam-a");
    let start = ScanStart {
        device: &device,
        mode: ScanMode::Preset,
        home_preset: 1,
        hfov_prior_deg: 90.0,
        origin: StartOrigin::Dialog,
    };
    ScanFolder::create(root, &start, datetime!(2026-12-10 08:00:00 UTC), [1, 2, 3]).expect("folder")
}

fn meta() -> FrameMeta {
    FrameMeta {
        index: 0,
        anchor: Anchor::Preset(2),
        settle_ms: 1200,
        unstable: false,
        pulse: None,
        measured_shift: None,
    }
}

fn person() -> Detection {
    Detection {
        rect: NormRect::new(0.25, 0.25, 0.75, 0.75),
        class: Class::Person,
        score: 0.3,
    }
}

fn work(root: &Path, answer: Result<Vec<Detection>, PrivacyError>) -> Work {
    Work {
        folder: Some(folder(root)),
        detector: Some(Box::new(Stub(answer))),
    }
}

fn no_load() -> Result<Box<dyn MaskDetector>, PrivacyError> {
    panic!("the loaded detector is used")
}

fn frame() -> RgbImage {
    RgbImage::from_pixel(64, 48, image::Rgb(RED))
}

fn frames_on_disk(w: &Work) -> usize {
    let dir = w.folder.as_ref().expect("folder").dir().join("frames");
    std::fs::read_dir(dir).expect("frames dir").count()
}

fn manifest(w: &Work) -> ScanManifest {
    let path = w.folder.as_ref().expect("folder").dir().join(MANIFEST_FILE);
    ScanManifest::from_json(&std::fs::read_to_string(path).expect("read")).expect("parse")
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 12)
}

#[test]
fn a_saved_frame_is_masked_on_disk() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut w = work(tmp.path(), Ok(vec![person()]));
    let rec = save(&mut w, no_load, &meta(), frame()).expect("saved");
    assert_eq!(rec.file, "frames/00.jpg");
    assert_eq!(rec.masks.len(), 1);
    assert_eq!(rec.masks[0].class, MaskClass::Person);

    let path = w.folder.as_ref().expect("folder").dir().join(&rec.file);
    let on_disk = image::open(path).expect("jpeg").to_rgb8();
    assert!(near(on_disk.get_pixel(32, 24).0, super::super::mask::GREY));
    assert!(near(on_disk.get_pixel(2, 2).0, RED));
    assert_eq!(manifest(&w).frames, vec![rec]);
}

#[test]
fn a_failed_search_writes_nothing() {
    for err in [PrivacyError::Model("broken".into()), PrivacyError::Deadline] {
        let tmp = tempfile::tempdir().expect("tmp");
        let mut w = work(tmp.path(), Err(err));
        assert_eq!(
            save(&mut w, no_load, &meta(), frame()),
            Err(SaveFailure::Privacy)
        );
        assert_eq!(frames_on_disk(&w), 0);
        assert!(manifest(&w).frames.is_empty());
    }
}

#[test]
fn a_missing_model_writes_nothing() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut w = Work {
        folder: Some(folder(tmp.path())),
        detector: None,
    };
    let res = save(&mut w, || Err(PrivacyError::Missing), &meta(), frame());
    assert_eq!(res, Err(SaveFailure::Privacy));
    assert_eq!(frames_on_disk(&w), 0);
}

#[test]
fn the_model_is_loaded_once_per_scan() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut w = Work {
        folder: Some(folder(tmp.path())),
        detector: None,
    };
    let load = || Ok(Box::new(Stub(Ok(Vec::new()))) as Box<dyn MaskDetector>);
    save(&mut w, load, &meta(), frame()).expect("first");
    let next = FrameMeta { index: 1, ..meta() };
    save(&mut w, no_load, &next, frame()).expect("second");
    assert_eq!(frames_on_disk(&w), 2);
}

#[test]
fn without_a_folder_the_save_fails_as_storage() {
    let mut w = Work {
        folder: None,
        detector: Some(Box::new(Stub(Ok(Vec::new())))),
    };
    assert_eq!(
        save(&mut w, no_load, &meta(), frame()),
        Err(SaveFailure::Storage)
    );
}
