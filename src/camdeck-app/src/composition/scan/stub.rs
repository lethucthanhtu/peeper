//! A mask detector that answers the same for every frame, for tests.

use std::time::Instant;

use crate::detect::Detection;
use crate::detect::privacy::{MaskDetector, PrivacyError};

/// Answers `self.0` for every frame.
pub(super) struct Stub(pub Result<Vec<Detection>, PrivacyError>);

impl MaskDetector for Stub {
    fn detect_now(
        &mut self,
        _frame: &crate::detect::Bgra<'_>,
        _deadline: Instant,
    ) -> Result<Vec<Detection>, PrivacyError> {
        self.0.clone()
    }
}
