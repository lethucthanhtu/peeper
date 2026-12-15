//! The calls of the one automatic sign-in: the [`SignIn`] seam and the single attempt.

use std::collections::{BTreeMap, HashMap, HashSet};

use camdeck_bridge::host::provider::BridgeProvider;
use camdeck_bridge::host::{FieldKind, LoginField, LoginStep};
use camdeck_core::error::Error;
use camdeck_core::traits::BoxFuture;
use secrecy::SecretString;

/// The calls of a sign-in; [`BridgeProvider`] in the app, a fake in tests.
pub(in crate::composition) trait SignIn: Send + Sync {
    fn start(&self) -> BoxFuture<'_, Result<LoginStep, Error>>;
    fn submit<'a>(
        &'a self,
        login_id: &'a str,
        values: BTreeMap<String, SecretString>,
        secret_fields: &'a HashSet<String>,
    ) -> BoxFuture<'a, Result<LoginStep, Error>>;
    /// Ends a started sign-in that will not go on.
    fn cancel<'a>(&'a self, login_id: &'a str) -> BoxFuture<'a, ()>;
}

impl SignIn for BridgeProvider {
    fn start(&self) -> BoxFuture<'_, Result<LoginStep, Error>> {
        Box::pin(self.start_login())
    }

    fn submit<'a>(
        &'a self,
        login_id: &'a str,
        values: BTreeMap<String, SecretString>,
        secret_fields: &'a HashSet<String>,
    ) -> BoxFuture<'a, Result<LoginStep, Error>> {
        Box::pin(self.submit_login(login_id, values, secret_fields))
    }

    fn cancel<'a>(&'a self, login_id: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if self.login_cancel(login_id).await.is_err() {
                tracing::debug!("cancelling a synced cloud sign-in failed");
            }
        })
    }
}

/// How the one sign-in ended.
#[derive(Debug)]
pub(in crate::composition) enum Outcome {
    /// The account is signed in.
    Done,
    /// The vendor asks for more (SMS code, CAPTCHA): this step goes to the dialog.
    Verify(LoginStep),
    /// Anything else. Nothing is retried.
    Failed,
}

/// Starts one sign-in and submits `values` once.
pub(in crate::composition) async fn sign_in_once(
    s: &dyn SignIn,
    mut values: HashMap<String, SecretString>,
) -> Outcome {
    tracing::info!("synced cloud sign-in: login start");
    let (login_id, fields) = match s.start().await {
        Ok(LoginStep::UserInput {
            login_id, fields, ..
        }) => (login_id, fields),
        Ok(_) => return settled_error("unexpected_step"),
        Err(e) => return settled_error(code(&e)),
    };
    let mut sent = BTreeMap::new();
    for f in &fields {
        let Some(v) = values.remove(&f.name) else {
            s.cancel(&login_id).await;
            return settled_error("field_missing");
        };
        sent.insert(f.name.clone(), v);
    }
    let secret: HashSet<String> = (fields.iter())
        .filter(|f| matches!(f.kind, FieldKind::Secret | FieldKind::Captcha))
        .map(|f| f.name.clone())
        .collect();
    tracing::info!("synced cloud sign-in: submit sent");
    let refused = match s.submit(&login_id, sent, &secret).await {
        Ok(LoginStep::Complete { .. }) => {
            tracing::info!("synced cloud sign-in: settled ok");
            return Outcome::Done;
        }
        Ok(step) if asks_more(&step, &fields) => {
            tracing::info!("synced cloud sign-in: settled, the vendor asks for a code");
            return Outcome::Verify(step);
        }
        Ok(_) => "refused".to_owned(),
        Err(e) => code(&e).to_owned(),
    };
    s.cancel(&login_id).await;
    settled_error(&refused)
}

/// Logs how a sign-in failed, by the bridge's error code only, and answers [`Outcome::Failed`].
fn settled_error(code: &str) -> Outcome {
    tracing::info!(code, "synced cloud sign-in: settled error");
    Outcome::Failed
}

/// A short, value-free name for `e`: the vendor's own code, or the kind of error.
fn code(e: &Error) -> &str {
    match e {
        Error::Vendor { code, .. } => code,
        Error::Auth { .. } => "auth",
        Error::Offline { .. } => "offline",
        Error::Timeout => "timeout",
        Error::RateLimited { .. } => "rate_limited",
        Error::Incompatible { .. } => "incompatible",
        Error::Protocol(_) => "protocol",
        _ => "other",
    }
}

/// Whether `step` asks for a field the first step did not (an SMS code, a CAPTCHA). The same
/// fields again mean the vendor refused the values.
fn asks_more(step: &LoginStep, first: &[LoginField]) -> bool {
    let LoginStep::UserInput { fields, .. } = step else {
        return false;
    };
    (fields.iter()).any(|f| !first.iter().any(|g| g.name == f.name))
}

#[cfg(test)]
#[path = "bridge_replay_sign_in_tests.rs"]
mod tests;
