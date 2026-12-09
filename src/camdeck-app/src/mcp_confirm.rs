//! Confirmation of AI agent tool calls (ADR-0062).
//!
//! Owns the policy (which calls need a question for a given mode), the queue of calls waiting for
//! an answer, the per-connection "allow for this session" memory and the 60 second timeout. It
//! does no drawing and touches no app state; [`crate::app::CamDeckApp`] only forwards jobs to it
//! and runs what it hands back. The panic latch and the two Settings switches are checked by the
//! caller before a job gets here and again when an answer comes back, so they always win.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use camdeck_config::model::McpConfirmation;
use camdeck_mcp_proto::{Call, ErrorCode, Failure};

use crate::mcp::Job;
use crate::ui::mcp_confirmation::{Choice, Prompt};

/// How long a prompt waits before the call is answered with a timeout.
pub const PROMPT_TIMEOUT: Duration = Duration::from_secs(60);

/// Whether `call` needs the user's confirmation in `mode`. `hello` is only the handshake.
pub fn confirmation_required(mode: McpConfirmation, call: &Call) -> bool {
    match mode {
        McpConfirmation::Never => false,
        McpConfirmation::Control => call.needs_control(),
        McpConfirmation::All => !call.is_hello(),
    }
}

/// What to do with a job after it was offered to the gate.
pub enum Admission {
    /// No question needed: run it now.
    Run(Job),
    /// A prompt was queued; the job is kept until it is answered, denied or times out.
    Queued,
}

/// The seam between the app and the confirmation logic, so the app can be tested with a fake.
pub trait Confirmation {
    /// Decides whether `job` runs now or waits for the user. `describe` turns the call into the
    /// plain-words action shown in the prompt.
    fn admit(
        &mut self,
        mode: McpConfirmation,
        job: Job,
        describe: &dyn Fn(&Call) -> String,
        now: Instant,
    ) -> Admission;
    /// Takes the user's choice for prompt `id`. Returns the job to run (or to refuse) when the
    /// prompt was still waiting; a denial is answered here and returns `None`.
    fn answer(&mut self, id: u64, choice: Choice) -> Option<Job>;
    /// Answers every prompt older than [`PROMPT_TIMEOUT`] with a timeout failure.
    fn expire(&mut self, now: Instant);
    /// Forgets a closed connection: its session allowance and its waiting prompts.
    fn close_session(&mut self, session: u64);
    /// Takes every waiting job (the panic latch refuses them).
    fn drain(&mut self) -> Vec<Job>;
    /// The prompts to show, oldest first.
    fn prompts(&self) -> Vec<Prompt>;
}

struct Pending {
    job: Job,
    prompt: Prompt,
    deadline: Instant,
}

/// The real [`Confirmation`]: a FIFO of prompts and the session allowances.
#[derive(Default)]
pub struct PromptQueue {
    pending: HashMap<u64, Pending>,
    order: Vec<u64>,
    session_allows: HashSet<u64>,
    next_id: u64,
}

impl PromptQueue {
    fn remove(&mut self, id: u64) -> Option<Pending> {
        self.order.retain(|queued| *queued != id);
        self.pending.remove(&id)
    }
}

impl Confirmation for PromptQueue {
    fn admit(
        &mut self,
        mode: McpConfirmation,
        job: Job,
        describe: &dyn Fn(&Call) -> String,
        now: Instant,
    ) -> Admission {
        if !confirmation_required(mode, &job.call) || self.session_allows.contains(&job.session) {
            return Admission::Run(job);
        }
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = self.next_id;
        let prompt = Prompt {
            id,
            client: job.client.clone(),
            action: describe(&job.call),
        };
        self.order.push(id);
        self.pending.insert(
            id,
            Pending {
                job,
                prompt,
                deadline: now + PROMPT_TIMEOUT,
            },
        );
        Admission::Queued
    }

    fn answer(&mut self, id: u64, choice: Choice) -> Option<Job> {
        let pending = self.remove(id)?;
        match choice {
            Choice::Deny => {
                let _ = pending.job.reply.send(Err(Failure::new(
                    ErrorCode::Disabled,
                    "The AI agent request was denied by the user.",
                )));
                None
            }
            Choice::Session => {
                self.session_allows.insert(pending.job.session);
                Some(pending.job)
            }
            Choice::Once => Some(pending.job),
        }
    }

    fn expire(&mut self, now: Instant) {
        let expired: Vec<u64> = self
            .order
            .iter()
            .copied()
            .filter(|id| self.pending.get(id).is_some_and(|p| p.deadline <= now))
            .collect();
        for id in expired {
            if let Some(pending) = self.remove(id) {
                let _ = pending.job.reply.send(Err(Failure::new(
                    ErrorCode::Timeout,
                    "The AI agent request timed out while waiting for confirmation.",
                )));
            }
        }
    }

    fn close_session(&mut self, session: u64) {
        self.session_allows.remove(&session);
        let gone: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, p)| p.job.session == session)
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.remove(id);
        }
    }

    fn drain(&mut self) -> Vec<Job> {
        let order = std::mem::take(&mut self.order);
        order
            .into_iter()
            .filter_map(|id| self.pending.remove(&id))
            .map(|p| p.job)
            .collect()
    }

    fn prompts(&self) -> Vec<Prompt> {
        self.order
            .iter()
            .filter_map(|id| self.pending.get(id))
            .map(|p| p.prompt.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_mcp_proto::{PROTOCOL, Reply};
    use tokio::sync::oneshot;

    type Answer = oneshot::Receiver<Result<Reply, Failure>>;

    fn job(call: Call, session: u64) -> (Job, Answer) {
        let (reply, answer) = oneshot::channel();
        (
            Job {
                call,
                client: "agent".into(),
                session,
                reply,
            },
            answer,
        )
    }

    fn describe(call: &Call) -> String {
        call.name().to_owned()
    }

    fn admit(q: &mut PromptQueue, mode: McpConfirmation, job: Job, now: Instant) -> Option<Job> {
        match q.admit(mode, job, &describe, now) {
            Admission::Run(job) => Some(job),
            Admission::Queued => None,
        }
    }

    #[test]
    fn mode_by_action_matrix() {
        let hello = Call::Hello {
            client: "x".into(),
            protocol: PROTOCOL,
        };
        let read = [Call::AppStatus, Call::ListCameras, Call::GetEco];
        let control = [
            Call::SetEco { on: true },
            Call::Recording {
                camera: "c".into(),
                on: true,
            },
        ];
        for call in read.iter().chain(&control).chain([&hello]) {
            assert!(!confirmation_required(McpConfirmation::Never, call));
        }
        for call in &read {
            assert!(!confirmation_required(McpConfirmation::Control, call));
            assert!(confirmation_required(McpConfirmation::All, call));
        }
        for call in &control {
            assert!(confirmation_required(McpConfirmation::Control, call));
            assert!(confirmation_required(McpConfirmation::All, call));
        }
        assert!(!confirmation_required(McpConfirmation::Control, &hello));
        assert!(!confirmation_required(McpConfirmation::All, &hello));
    }

    #[test]
    fn calls_that_need_no_question_run_at_once() {
        let mut q = PromptQueue::default();
        let (j, _a) = job(Call::AppStatus, 1);
        assert!(admit(&mut q, McpConfirmation::Control, j, Instant::now()).is_some());
        assert!(q.prompts().is_empty());
    }

    #[test]
    fn timeout_answers_with_a_timeout_failure_and_clears_the_prompt() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut q = PromptQueue::default();
        let start = Instant::now();
        let (j, a) = job(Call::SetEco { on: true }, 1);
        assert!(admit(&mut q, McpConfirmation::Control, j, start).is_none());
        q.expire(start + PROMPT_TIMEOUT - Duration::from_millis(1));
        assert_eq!(q.prompts().len(), 1, "still waiting before the deadline");
        q.expire(start + PROMPT_TIMEOUT);
        let failure = rt.block_on(a).unwrap().unwrap_err();
        assert_eq!(failure.code, ErrorCode::Timeout);
        assert!(failure.message.contains("waiting for confirmation"));
        assert!(q.prompts().is_empty());
    }

    #[test]
    fn deny_answers_disabled_and_returns_no_job() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut q = PromptQueue::default();
        let (j, a) = job(Call::SetEco { on: true }, 1);
        assert!(admit(&mut q, McpConfirmation::Control, j, Instant::now()).is_none());
        let id = q.prompts()[0].id;
        assert!(q.answer(id, Choice::Deny).is_none());
        let failure = rt.block_on(a).unwrap().unwrap_err();
        assert_eq!(failure.code, ErrorCode::Disabled);
        assert!(failure.message.contains("denied by the user"));
        assert!(q.answer(id, Choice::Once).is_none(), "an id answers once");
    }

    #[test]
    fn session_allow_covers_only_that_connection_until_it_closes() {
        let mut q = PromptQueue::default();
        let now = Instant::now();
        let (j, _a) = job(Call::SetEco { on: true }, 1);
        assert!(admit(&mut q, McpConfirmation::Control, j, now).is_none());
        let id = q.prompts()[0].id;
        assert!(q.answer(id, Choice::Session).is_some());

        let (same, _b) = job(Call::SetEco { on: false }, 1);
        assert!(admit(&mut q, McpConfirmation::Control, same, now).is_some());
        let (other, _c) = job(Call::SetEco { on: true }, 2);
        assert!(admit(&mut q, McpConfirmation::Control, other, now).is_none());

        q.close_session(1);
        let (again, _d) = job(Call::SetEco { on: true }, 1);
        assert!(admit(&mut q, McpConfirmation::Control, again, now).is_none());
        q.close_session(2);
        assert_eq!(
            q.prompts().len(),
            1,
            "closing a connection drops its prompts"
        );
    }

    #[test]
    fn once_does_not_remember_and_prompts_keep_arrival_order() {
        let mut q = PromptQueue::default();
        let now = Instant::now();
        let (a, _ra) = job(Call::SetEco { on: true }, 1);
        let (b, _rb) = job(Call::SetEco { on: false }, 1);
        assert!(admit(&mut q, McpConfirmation::Control, a, now).is_none());
        assert!(admit(&mut q, McpConfirmation::Control, b, now).is_none());
        let ids: Vec<u64> = q.prompts().iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids[0] < ids[1]);
        assert!(q.answer(ids[0], Choice::Once).is_some());
        assert_eq!(q.prompts().len(), 1);
        let drained = q.drain();
        assert_eq!(drained.len(), 1);
        assert!(q.prompts().is_empty());
    }
}
