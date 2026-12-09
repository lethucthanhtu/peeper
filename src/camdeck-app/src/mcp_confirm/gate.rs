//! The per-frame flow for AI agent tool calls: switches first, then the confirmation queue, then
//! the guarded run. The panic latch lives here. The gate is generic over the app so it is tested
//! without a window; [`crate::app::CamDeckApp`] only hands jobs and answers to it.

use std::time::Instant;

use camdeck_config::model::McpConfirmation;
use camdeck_mcp_proto::Call;
use tokio::runtime::Handle;

use super::queue::{Admission, Confirmation, PromptQueue};
use crate::mcp::{self, Job};
use crate::ui::mcp_confirmation::{Choice, Prompt};

/// The settings that decide what happens to a call. A change drops every session allowance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub allow: bool,
    pub control: bool,
    pub mode: McpConfirmation,
}

/// What one step needs from the app that owns the gate.
pub struct Env<'a, A> {
    pub policy: Policy,
    pub handle: &'a Handle,
    /// The plain-words action shown in a prompt.
    pub describe: &'a dyn Fn(&A, &Call) -> String,
    /// Called when a prompt was queued, so a hidden or idle window wakes up to show it.
    pub repaint: &'a dyn Fn(),
    pub now: Instant,
}

/// Switches, confirmation and the panic latch for agent calls.
pub struct McpGate {
    queue: Box<dyn Confirmation>,
    broken: bool,
    policy: Option<Policy>,
}

impl Default for McpGate {
    fn default() -> Self {
        Self::with_queue(Box::<PromptQueue>::default())
    }
}

impl McpGate {
    /// A gate over `queue` (tests pass a fake).
    pub fn with_queue(queue: Box<dyn Confirmation>) -> Self {
        McpGate {
            queue,
            broken: false,
            policy: None,
        }
    }

    /// A tool call panicked: every call is refused until Peeper restarts.
    pub fn broken(&self) -> bool {
        self.broken
    }

    /// The prompts to show, oldest first.
    pub fn prompts(&self) -> Vec<Prompt> {
        self.queue.prompts()
    }

    /// Notes the current settings; a change drops every session allowance, even when no call came
    /// in between.
    pub fn observe(&mut self, policy: Policy) {
        self.apply_policy(policy);
    }

    /// Forgets a closed connection.
    pub fn close_session(&mut self, session: u64) {
        self.queue.close_session(session);
    }

    /// Forgets every session allowance (the HTTP token was replaced).
    pub fn reset_sessions(&mut self) {
        self.queue.reset_sessions();
    }

    /// Runs, queues or refuses `jobs`, then times out old prompts. True when a call panicked.
    #[must_use = "after a panic the app must stop the HTTP server"]
    pub fn process<A>(
        &mut self,
        app: &mut A,
        jobs: Vec<Job>,
        env: &Env<'_, A>,
        run: &mut impl FnMut(&mut A, Job),
    ) -> bool {
        self.apply_policy(env.policy);
        let mut tripped = false;
        for job in jobs {
            if self.refused(&job, env.policy) {
                self.reject(job, env.policy);
                continue;
            }
            let admission = {
                let shared: &A = app;
                self.queue.admit(
                    env.policy.mode,
                    job,
                    &|call| (env.describe)(shared, call),
                    env.now,
                )
            };
            match admission {
                Admission::Run(job) => tripped |= self.run(app, job, env, run),
                Admission::Queued => (env.repaint)(),
            }
        }
        self.queue.expire(env.now);
        tripped
    }

    /// Applies the user's answer to a prompt. The switches and the panic latch are checked again,
    /// because they may have changed while the prompt was open. True when a call panicked.
    #[must_use = "after a panic the app must stop the HTTP server"]
    pub fn resolve<A>(
        &mut self,
        app: &mut A,
        answer: (u64, Choice),
        env: &Env<'_, A>,
        run: &mut impl FnMut(&mut A, Job),
    ) -> bool {
        self.apply_policy(env.policy);
        let Some(job) = self.queue.answer(answer.0, answer.1, env.now) else {
            return false;
        };
        if self.refused(&job, env.policy) {
            self.reject(job, env.policy);
            return false;
        }
        self.run(app, job, env, run)
    }

    /// Answers a call that may not run: the panic latch gives the internal error, a switch gives
    /// the message that names it.
    fn reject(&self, job: Job, policy: Policy) {
        if self.broken {
            mcp::refuse(job);
        } else if let Err(failure) = job.call.check_gate(policy.allow, policy.control) {
            let _ = job.reply.send(Err(failure));
        }
    }

    fn refused(&self, job: &Job, policy: Policy) -> bool {
        self.broken || job.call.check_gate(policy.allow, policy.control).is_err()
    }

    fn apply_policy(&mut self, policy: Policy) {
        if self.policy.is_some_and(|seen| seen != policy) {
            self.queue.reset_sessions();
        }
        self.policy = Some(policy);
    }

    fn run<A>(
        &mut self,
        app: &mut A,
        job: Job,
        env: &Env<'_, A>,
        run: &mut impl FnMut(&mut A, Job),
    ) -> bool {
        if !mcp::guarded(app, env.handle, job, &mut *run) {
            return false;
        }
        self.broken = true;
        for waiting in self.queue.drain() {
            mcp::refuse(waiting);
        }
        true
    }
}
