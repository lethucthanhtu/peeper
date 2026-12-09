//! The queue of tool calls waiting for the user's answer, and what the user has already allowed.
//!
//! Owns the mode policy, the 60 second timeout, the stale-call check and the per-connection
//! "allow for this session" memory. It does no drawing and knows nothing about app state.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use camdeck_config::model::McpConfirmation;
use camdeck_mcp_proto::{Call, ErrorCode, Failure};

use crate::mcp::Job;
use crate::ui::mcp_confirmation::{Choice, Prompt};

/// How long a prompt waits before the call is answered with a timeout. The app's own call limit
/// ([`crate::mcp::CALL_TIMEOUT`]) and the proxy's ([`peeper_mcp::CALL_TIMEOUT`]) must outlast it.
pub const PROMPT_TIMEOUT: Duration = Duration::from_secs(60);

const _: () = assert!(PROMPT_TIMEOUT.as_secs() < crate::mcp::CALL_TIMEOUT.as_secs());
const _: () = assert!(crate::mcp::CALL_TIMEOUT.as_secs() < peeper_mcp::CALL_TIMEOUT.as_secs());

/// What a call does to the camera app: read it, or change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    Read,
    Control,
}

impl Class {
    /// The class of `call`. `Call::needs_control` has no wildcard arm, so a new tool must be
    /// classified before it compiles.
    pub fn of(call: &Call) -> Class {
        if call.needs_control() {
            Class::Control
        } else {
            Class::Read
        }
    }
}

/// Whether `call` needs the user's confirmation in `mode`. `hello` is only the handshake.
pub fn confirmation_required(mode: McpConfirmation, call: &Call) -> bool {
    match mode {
        McpConfirmation::Never => false,
        McpConfirmation::Control => call.needs_control(),
        McpConfirmation::All => !call.is_hello(),
    }
}

/// What to do with a job after it was offered to the queue.
pub enum Admission {
    /// No question needed: run it now.
    Run(Job),
    /// A prompt was queued; the job is kept until it is answered, denied or times out.
    Queued,
}

/// The seam between the gate and the queue, so the gate can be tested with a fake.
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
    /// Takes the user's choice for prompt `id`. Returns the job to run when the prompt was still
    /// waiting, its agent is still there and its time has not run out; a denial, a timeout and a
    /// call the agent gave up on are answered or dropped here and return `None`.
    fn answer(&mut self, id: u64, choice: Choice, now: Instant) -> Option<Job>;
    /// Times out the prompts that waited too long and drops those whose agent has gone.
    fn expire(&mut self, now: Instant);
    /// Forgets a closed connection: its allowances and its waiting prompts.
    fn close_session(&mut self, session: u64);
    /// Forgets every "allow for this session" answer (the rules or the token changed).
    fn reset_sessions(&mut self);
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

/// The real [`Confirmation`]: a first-in first-out queue of prompts and the session allowances.
#[derive(Default)]
pub struct PromptQueue {
    pending: HashMap<u64, Pending>,
    order: Vec<u64>,
    /// `(connection, class)` pairs the user allowed. A control grant also covers reads.
    allowed: HashSet<(u64, Class)>,
    next_id: u64,
}

impl PromptQueue {
    fn remove(&mut self, id: u64) -> Option<Pending> {
        self.order.retain(|queued| *queued != id);
        self.pending.remove(&id)
    }

    fn is_allowed(&self, session: u64, class: Class) -> bool {
        self.allowed.contains(&(session, class))
            || self.allowed.contains(&(session, Class::Control))
    }
}

fn timed_out(job: Job) {
    let _ = job.reply.send(Err(Failure::new(
        ErrorCode::Timeout,
        "The AI agent request timed out while waiting for confirmation.",
    )));
}

impl Confirmation for PromptQueue {
    fn admit(
        &mut self,
        mode: McpConfirmation,
        job: Job,
        describe: &dyn Fn(&Call) -> String,
        now: Instant,
    ) -> Admission {
        let class = Class::of(&job.call);
        if !confirmation_required(mode, &job.call)
            || (job.remember && self.is_allowed(job.session, class))
        {
            return Admission::Run(job);
        }
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = self.next_id;
        let prompt = Prompt {
            id,
            client: job.client.clone(),
            action: describe(&job.call),
            can_remember: job.remember,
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

    fn answer(&mut self, id: u64, choice: Choice, now: Instant) -> Option<Job> {
        let pending = self.remove(id)?;
        if pending.job.is_stale() {
            return None;
        }
        if pending.deadline <= now {
            timed_out(pending.job);
            return None;
        }
        match choice {
            Choice::Deny => {
                let _ = pending.job.reply.send(Err(Failure::new(
                    ErrorCode::Disabled,
                    "The AI agent request was denied by the user.",
                )));
                None
            }
            Choice::Session => {
                if pending.job.remember {
                    self.allowed
                        .insert((pending.job.session, Class::of(&pending.job.call)));
                }
                Some(pending.job)
            }
            Choice::Once => Some(pending.job),
        }
    }

    fn expire(&mut self, now: Instant) {
        let due: Vec<u64> = self
            .order
            .iter()
            .copied()
            .filter(|id| {
                self.pending
                    .get(id)
                    .is_some_and(|p| p.deadline <= now || p.job.is_stale())
            })
            .collect();
        for id in due {
            if let Some(pending) = self.remove(id)
                && !pending.job.is_stale()
            {
                timed_out(pending.job);
            }
        }
    }

    fn close_session(&mut self, session: u64) {
        self.allowed.retain(|(s, _)| *s != session);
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

    fn reset_sessions(&mut self) {
        self.allowed.clear();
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
