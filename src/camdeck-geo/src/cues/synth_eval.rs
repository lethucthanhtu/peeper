//! Accuracy evaluation of [`estimate`](super::estimate) on the synthetic 2.5D yard.
//!
//! A perception adapter turns the truth of a [`Yard3d`](crate::synth::Yard3d) into a
//! [`CueSet`](super::CueSet) the way a real detector would see it: positions carry noise, cut-offs
//! come from ray geometry, and clutter that must not become a structure is mixed in. The metrics
//! then score the [`Findings`](super::Findings) against the yard's truth structures.
//!
//! Modelling assumptions (stated once, used by every module here):
//! - The ground is flat for the geometry of cut-offs, ground edges and top edges. The yard's real
//!   ground slope (a few percent) is ignored, a small honest mismatch.
//! - Structure evidence (ground edges, corners, top edges) and cut-offs come from the cameras'
//!   PTZ aiming: a camera may turn toward anything within [`geom::SEE_RANGE_M`] metres with a
//!   clear line of sight. Home-view fields of view are only enforced for the person-box
//!   calibration and the frame exits, where the picture itself matters. Looking only along the
//!   home heading, the route cameras never see the wall or the building at all.
//! - The indoor supplemental camera has no cue: it is not one of the site's cameras.
//! - The solid occluder is not turned into cues: it is not a truth structure.

mod adapter;
mod cutoffs;
mod faces;
mod geom;
mod metrics;
mod people;
mod rng;
mod scene;
mod tests;
