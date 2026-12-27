//! Shots of the Map screen for the output check (`docs/design/map2d-output-check.md`).
//!
//! With the `map-shots` feature, the ignored `render_map_shots` test renders each built frame from
//! the real Map screen and a fixed demo site as a 1440 x 900 dark-theme PNG, then writes a
//! `manifest.json`. Frames that the code does not render yet are recorded as `not-built`, not
//! simulated. The main frames use `MAP_SHOTS_LANG`, except `predict-en`, which is always English;
//! the four camera-number examples are always rendered in both English and Vietnamese. Without
//! the feature, the frame table, demo site, documentation check and state id-clash test still run.
//!
//! - `MAP_SHOTS_DIR`: the output folder (default `<target dir>/map-shots`);
//! - `MAP_SHOTS_LANG`: `vi` (default) or `en`;
//! - `MAP_SHOTS_MOCKUPS`: a folder with the mockup PNGs; when set, a `<id>-pair.png` puts the
//!   mockup left of each shot.

mod areas;
mod demo;
mod drawn;
mod explain;
mod fixture;
mod frames;
mod id_clash;
mod low;
#[cfg(feature = "map-shots")]
mod pair;
mod place;
mod predicted;
#[cfg(feature = "map-shots")]
mod render;
mod rings;
pub(super) mod sweep;
mod walks;

#[cfg(feature = "map-shots")]
#[test]
#[ignore = "writes PNG files; run on demand with --ignored"]
fn render_map_shots() {
    use std::path::PathBuf;

    use frames::{FRAMES, Scene, Status};

    use crate::i18n::Lang;

    let dir = std::env::var_os("MAP_SHOTS_DIR").map_or_else(
        || {
            let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
                || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"),
                PathBuf::from,
            );
            target.join("map-shots")
        },
        PathBuf::from,
    );
    let (lang, code) = match std::env::var("MAP_SHOTS_LANG").as_deref() {
        Ok("en") => (Lang::En, "en"),
        _ => (Lang::Vi, "vi"),
    };
    let mockups = std::env::var_os("MAP_SHOTS_MOCKUPS").map(PathBuf::from);
    std::fs::create_dir_all(&dir).expect("the output folder");

    let mut entries = Vec::new();
    for f in FRAMES {
        let mut entry = serde_json::json!({
            "id": f.id,
            "mockup": f.mockup,
            "slice": f.slice,
            "state": f.state,
            "status": f.status_word(),
        });
        match f.status {
            Status::Rendered(scene) => {
                let pic = render::render(fixture::shot(scene, f.lang(lang))).expect("a drawn shot");
                let file = format!("{}.png", f.id);
                pic.image.save(dir.join(&file)).expect("the PNG written");
                entry["file"] = file.into();
                entry["size"] = serde_json::json!([render::WIDTH, render::HEIGHT]);
                entry["frames"] = pic.frames.into();
                entry["settled"] = pic.settled.into();
                if let Some(m) = mockups
                    .as_ref()
                    .map(|d| d.join(f.mockup))
                    .filter(|m| m.exists())
                {
                    let pair = format!("{}-pair.png", f.id);
                    pair::write(&m, &pic.image, &dir.join(&pair)).expect("the pair written");
                    entry["pair"] = pair.into();
                }
                println!(
                    "{:<13} rendered in {} frames, settled {}",
                    f.id, pic.frames, pic.settled
                );
            }
            Status::NotBuilt { evidence } => {
                entry["evidence"] = evidence.into();
                println!("{:<13} NOT BUILT (slice {}): {evidence}", f.id, f.slice);
            }
        }
        entries.push(entry);
    }
    let editor_dir = dir.join("camera-number");
    std::fs::create_dir_all(&editor_dir).expect("the camera-number output folder");
    for (editor_lang, editor_code) in [(Lang::En, "en"), (Lang::Vi, "vi")] {
        for (state, scene) in [("open", Scene::NumberEdit), ("error", Scene::NumberError)] {
            let picture = render::render(fixture::shot(scene, editor_lang))
                .expect("a drawn camera-number shot");
            let file = format!("camera-number-{editor_code}-{state}.png");
            picture
                .image
                .save(editor_dir.join(&file))
                .expect("the camera-number PNG written");
            println!(
                "{file}: rendered in {} frames, settled {}",
                picture.frames, picture.settled
            );
        }
    }
    let manifest = serde_json::json!({ "lang": code, "frames": entries });
    let text = serde_json::to_string_pretty(&manifest).expect("the manifest");
    std::fs::write(dir.join("manifest.json"), text + "\n").expect("the manifest written");
    println!("map shots in {}", dir.display());
}
