//! PTZ panorama scan (ADR-0046, ADR-0064 P1).
//!
//! The pure core lives here: the budget, the plan, the route and the state machine. The
//! controller never touches a camera, a clock or a file; the composition layer runs its
//! actions and feeds the results back.

mod alerts;
mod budget;
mod controller;
mod feature;
mod plan;
mod reduce;
mod route;
mod run;
mod sweep;
mod thumb;
mod types;

pub(in crate::state) use alerts::on_alarm;
pub use budget::{MoveLedger, ScanBudget};
pub use controller::ScanController;
pub use feature::{ALERT_QUIET, DETECT_GRACE, ScanEffect, ScanEvent, ScanOrigin, ScanState};
pub use plan::{
    ConfigMode, DEFAULT_HFOV_DEG, MAX_ROWS, MAX_STOPS, NumberedPreset, PlanError, PlanKind,
    PlanSummary, RelativePlan, ScanConfig, ScanPlan, can_scan, plan,
};
pub(crate) use reduce::reduce_at;
pub(in crate::state) use reduce::{
    hold_stream, on_eco, on_recording, on_removed, on_stream, reduce, take_over,
};
pub use thumb::{PixelLayout, THUMB_H, THUMB_W, is_still, thumbnail};
pub use types::{
    AbortReason, FrameMeta, HomeCheck, SaveFailure, ScanAction, ScanInput, ScanPhase, ScanReport,
    ScanStatus, ScanStep, StartError,
};

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use testing::make_scannable;
