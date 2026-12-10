//! Synthetic panorama scenes and a fake open-loop PTZ camera for tests (ADR-0046 section 9).
//!
//! Everything is generated from a seed: textured noise, hard-edged shapes and a horizon
//! gradient, so every region has features and nothing repeats. No real pictures, no camera, no
//! clock reads: [`FakeClock`] is advanced by the test.

mod camera;
mod panorama;
mod scan;
mod view;

pub use camera::{FakeCommand, FakePtzCamera, FakePtzConfig, LoggedCommand};
pub use panorama::Panorama;
pub use scan::{WriteError, jpeg_round_trip, sweep_right, write_scan};
pub use view::{ViewOptions, render_view};
