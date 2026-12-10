//! The Build-map state machine: pure, it only returns effects for the app to carry out.

use std::collections::BTreeSet;

use super::question::{Answer, pick_question};
use super::{
    Build, BuildEffect, BuildMsg, BuildState, Confirmed, Frames, Outcome, STILL_SPACING_S,
    STILLS_PER_CAMERA,
};
use crate::key::CameraKey;

/// Feed one message to the build and get the effects to run, in order.
pub fn update(b: &mut Build, m: BuildMsg) -> Vec<BuildEffect> {
    match m {
        BuildMsg::Start { cams, offline } => start(b, cams, &offline),
        BuildMsg::Grabbed { cam, frames } => grabbed(b, cam, frames),
        BuildMsg::Analysed { cam, ok } => analysed(b, &cam, ok),
        BuildMsg::Solved(inputs) => solved(b, &inputs),
        BuildMsg::Answered(a) => answered(b, a),
        BuildMsg::Cancel => cancel(b),
        BuildMsg::Failed(why) => fail(b, why),
    }
}

fn start(b: &mut Build, cams: Vec<CameraKey>, offline: &[CameraKey]) -> Vec<BuildEffect> {
    if b.is_busy() {
        return Vec::new();
    }
    *b = Build::default();
    let online: Vec<CameraKey> = cams
        .iter()
        .filter(|c| !offline.contains(c))
        .cloned()
        .collect();
    if online.is_empty() {
        b.state = BuildState::Failed("No camera has a picture to build from.".to_string());
        return Vec::new();
    }
    // An offline camera is not asked for a picture. It stays in `cams`, so a place it had from
    // an earlier build is kept.
    for cam in cams.iter().filter(|c| offline.contains(c)) {
        b.outcomes.insert(cam.clone(), Outcome::Offline);
    }
    b.waiting = online.iter().cloned().collect();
    b.cams = cams;
    b.state = BuildState::Capturing;
    online
        .into_iter()
        .map(|cam| BuildEffect::GrabStills {
            cam,
            n: STILLS_PER_CAMERA,
            spacing_s: STILL_SPACING_S,
        })
        .collect()
}

fn grabbed(b: &mut Build, cam: CameraKey, frames: Frames) -> Vec<BuildEffect> {
    if b.state != BuildState::Capturing || !b.waiting.remove(&cam) {
        return Vec::new();
    }
    // Night and infrared frames say nothing about the ground plane: skip the camera. It still
    // goes in the site file, at its last place or on the unlinked row.
    match frames {
        Frames::Day => b.usable.push(cam),
        Frames::Night => {
            b.outcomes.insert(cam, Outcome::Night);
        }
        Frames::Unavailable => {
            b.outcomes.insert(cam, Outcome::NoPicture);
        }
    }
    if !b.waiting.is_empty() {
        return Vec::new();
    }
    if b.usable.is_empty() {
        return draft(b);
    }
    b.state = BuildState::Analysing {
        done: 0,
        of: b.usable.len(),
    };
    b.pending = b.usable.iter().cloned().collect();
    b.usable.iter().cloned().map(BuildEffect::Analyse).collect()
}

fn analysed(b: &mut Build, cam: &CameraKey, ok: bool) -> Vec<BuildEffect> {
    let BuildState::Analysing { done, of } = b.state else {
        return Vec::new();
    };
    if !b.pending.remove(cam) {
        return Vec::new();
    }
    let outcome = if ok {
        Outcome::Placed
    } else {
        Outcome::NoGround
    };
    b.outcomes.insert(cam.clone(), outcome);
    let done = done + 1;
    if done < of {
        b.state = BuildState::Analysing { done, of };
        return Vec::new();
    }
    draft(b)
}

/// Every camera is looked at: place them all, even when none was measured, so each one is in
/// the site file. The stills are no longer needed.
fn draft(b: &mut Build) -> Vec<BuildEffect> {
    b.state = BuildState::Draft;
    vec![BuildEffect::Solve(None), BuildEffect::DeleteStills]
}

fn solved(b: &mut Build, inputs: &super::QuestionInputs) -> Vec<BuildEffect> {
    if b.state != BuildState::Draft {
        return Vec::new();
    }
    let question = if b.asked { None } else { pick_question(inputs) };
    match question {
        Some(q) => {
            b.asked = true;
            b.state = BuildState::Asking(q.clone());
            vec![BuildEffect::Save, BuildEffect::Ask(q)]
        }
        None => {
            b.state = BuildState::Ready;
            vec![BuildEffect::Save]
        }
    }
}

fn answered(b: &mut Build, a: Answer) -> Vec<BuildEffect> {
    let BuildState::Asking(q) = &b.state else {
        return Vec::new();
    };
    let value = match a {
        Answer::Yes => q.guess(),
        Answer::Value(v) => match q.accept(v) {
            Some(v) => v,
            None => return Vec::new(),
        },
        Answer::Skip => {
            b.state = BuildState::Ready;
            return Vec::new();
        }
    };
    let confirmed = Confirmed {
        question: q.clone(),
        value,
    };
    b.state = BuildState::Draft;
    vec![BuildEffect::Solve(Some(confirmed))]
}

fn cancel(b: &mut Build) -> Vec<BuildEffect> {
    b.state = match b.state {
        BuildState::Capturing | BuildState::Analysing { .. } | BuildState::Draft => {
            // A stopped build placed nothing: its partial counts would mislead.
            b.outcomes.clear();
            BuildState::Idle
        }
        // The draft is already saved: closing the card keeps it, as a skip does.
        BuildState::Asking(_) => BuildState::Ready,
        BuildState::Idle | BuildState::Ready | BuildState::Failed(_) => b.state.clone(),
    };
    b.waiting = BTreeSet::new();
    vec![BuildEffect::DeleteStills]
}

fn fail(b: &mut Build, why: String) -> Vec<BuildEffect> {
    b.state = BuildState::Failed(why);
    b.outcomes.clear();
    vec![BuildEffect::DeleteStills]
}
