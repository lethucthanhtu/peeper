//! Tests of the confirmation flow with a fake app: no window, no real queue timing.

use std::time::{Duration, Instant};

use camdeck_config::model::McpConfirmation as Mode;
use camdeck_mcp_proto::{Call, ErrorCode, Failure, PROTOCOL, Reply};
use tokio::sync::oneshot;

use super::queue::{Admission, Class, Confirmation, PROMPT_TIMEOUT, PromptQueue};
use super::{Env, McpGate, Policy, confirmation_required};
use crate::mcp::Job;
use crate::ui::mcp_confirmation::Choice;

type Answer = oneshot::Receiver<Result<Reply, Failure>>;

/// What the fake app saw.
#[derive(Default)]
struct App {
    ran: Vec<&'static str>,
    panic_on: Option<&'static str>,
}

fn job_on(call: Call, session: u64, remember: bool) -> (Job, Answer) {
    let (reply, answer) = oneshot::channel();
    (
        Job {
            call,
            client: "agent".into(),
            session,
            remember,
            reply,
        },
        answer,
    )
}

fn job(call: Call) -> (Job, Answer) {
    job_on(call, 1, true)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime")
}

fn policy(mode: Mode) -> Policy {
    Policy {
        allow: true,
        control: true,
        mode,
    }
}

fn run_fake(app: &mut App, job: Job) {
    app.ran.push(job.call.name());
    if app.panic_on == Some(job.call.name()) {
        panic!("a bug in a tool handler");
    }
    let _ = job.reply.send(Ok(Reply::Done {
        message: "ok".into(),
    }));
}

struct Fixture {
    gate: McpGate,
    app: App,
    rt: tokio::runtime::Runtime,
    now: Instant,
    repaints: std::cell::Cell<u32>,
}

impl Fixture {
    fn new() -> Self {
        Fixture {
            gate: McpGate::default(),
            app: App::default(),
            rt: runtime(),
            now: Instant::now(),
            repaints: std::cell::Cell::new(0),
        }
    }

    fn process(&mut self, policy: Policy, jobs: Vec<Job>) -> bool {
        let Fixture {
            gate,
            app,
            rt,
            now,
            repaints,
        } = self;
        let env = Env {
            policy,
            handle: rt.handle(),
            describe: &|_, call| call.name().to_owned(),
            repaint: &|| repaints.set(repaints.get() + 1),
            now: *now,
        };
        gate.process(app, jobs, &env, &mut run_fake)
    }

    fn resolve(&mut self, policy: Policy, id: u64, choice: Choice) -> bool {
        let Fixture {
            gate,
            app,
            rt,
            now,
            repaints,
        } = self;
        let env = Env {
            policy,
            handle: rt.handle(),
            describe: &|_, call| call.name().to_owned(),
            repaint: &|| repaints.set(repaints.get() + 1),
            now: *now,
        };
        gate.resolve(app, (id, choice), &env, &mut run_fake)
    }
    fn only_prompt(&self) -> u64 {
        let prompts = self.gate.prompts();
        assert_eq!(prompts.len(), 1, "exactly one prompt is waiting");
        prompts[0].id
    }

    fn answer(&self, answer: Answer) -> Result<Reply, Failure> {
        self.rt.block_on(answer).expect("answered")
    }
}

/// The calls that change something. Pinned, so a new control tool shows up here.
fn control_calls() -> Vec<Call> {
    vec![
        Call::FocusCamera { camera: "c".into() },
        Call::SetLayout {
            grid: Some(4),
            page: None,
        },
        Call::Recording {
            camera: "c".into(),
            on: true,
        },
        Call::SetEco { on: true },
        Call::SetDetection {
            camera: "c".into(),
            on: true,
        },
        Call::PtzMove {
            camera: "c".into(),
            pan: 1.0,
            tilt: 0.0,
            zoom: 0.0,
            duration_ms: 100,
        },
        Call::PtzGoto {
            camera: "c".into(),
            preset: "p".into(),
        },
    ]
}

fn read_calls() -> Vec<Call> {
    vec![
        Call::AppStatus,
        Call::ListCameras,
        Call::Snapshot { camera: "c".into() },
        Call::RecentAlarms {
            limit: 5,
            pictures: false,
        },
        Call::GetEco,
        Call::UpdateStatus,
    ]
}

#[test]
fn every_mode_asks_for_exactly_the_calls_it_should() {
    let hello = Call::Hello {
        client: "x".into(),
        protocol: PROTOCOL,
    };
    for call in control_calls() {
        assert_eq!(Class::of(&call), Class::Control, "{}", call.name());
        assert!(call.needs_control());
        assert!(!confirmation_required(Mode::Never, &call));
        assert!(confirmation_required(Mode::Control, &call));
        assert!(confirmation_required(Mode::All, &call));
    }
    for call in read_calls() {
        assert_eq!(Class::of(&call), Class::Read, "{}", call.name());
        assert!(!call.needs_control());
        assert!(!confirmation_required(Mode::Never, &call));
        assert!(!confirmation_required(Mode::Control, &call));
        assert!(confirmation_required(Mode::All, &call));
    }
    for mode in [Mode::Never, Mode::Control, Mode::All] {
        assert!(!confirmation_required(mode, &hello));
    }
}

#[test]
fn never_runs_everything_at_once() {
    let mut f = Fixture::new();
    let (c, _a) = job(Call::SetEco { on: true });
    let (r, _b) = job(Call::AppStatus);
    assert!(!f.process(policy(Mode::Never), vec![c, r]));
    assert_eq!(f.app.ran, ["set_eco_mode", "app_status"]);
    assert!(f.gate.prompts().is_empty());
}

#[test]
fn control_mode_asks_for_control_and_lets_reads_through() {
    let mut f = Fixture::new();
    let (r, _a) = job(Call::AppStatus);
    let (c, _b) = job(Call::SetEco { on: true });
    f.process(policy(Mode::Control), vec![r, c]);
    assert_eq!(f.app.ran, ["app_status"]);
    assert_eq!(f.gate.prompts().len(), 1);
    assert_eq!(f.repaints.get(), 1, "a queued prompt wakes the window");
}

#[test]
fn all_mode_asks_for_reads_too() {
    let mut f = Fixture::new();
    let (r, _a) = job(Call::AppStatus);
    f.process(policy(Mode::All), vec![r]);
    assert!(f.app.ran.is_empty());
    assert_eq!(f.gate.prompts().len(), 1);
}

#[test]
fn switches_off_refuse_without_a_prompt() {
    let mut f = Fixture::new();
    let off = Policy {
        allow: false,
        control: false,
        mode: Mode::All,
    };
    let (r, a) = job(Call::AppStatus);
    f.process(off, vec![r]);
    assert_eq!(f.answer(a).unwrap_err().code, ErrorCode::Disabled);
    let no_control = Policy {
        allow: true,
        control: false,
        mode: Mode::All,
    };
    let (c, b) = job(Call::SetEco { on: true });
    f.process(no_control, vec![c]);
    assert_eq!(f.answer(b).unwrap_err().code, ErrorCode::ControlDisabled);
    assert!(f.gate.prompts().is_empty() && f.app.ran.is_empty());
}

#[test]
fn allow_once_runs_the_call_and_is_not_remembered() {
    let mut f = Fixture::new();
    let (first, a) = job(Call::SetEco { on: true });
    f.process(policy(Mode::Control), vec![first]);
    let id = f.only_prompt();
    f.resolve(policy(Mode::Control), id, Choice::Once);
    assert!(f.answer(a).is_ok());
    let (second, _b) = job(Call::SetEco { on: false });
    f.process(policy(Mode::Control), vec![second]);
    assert_eq!(f.gate.prompts().len(), 1, "asked again");
}

#[test]
fn deny_answers_denied_and_runs_nothing() {
    let mut f = Fixture::new();
    let (c, a) = job(Call::SetEco { on: true });
    f.process(policy(Mode::Control), vec![c]);
    let id = f.only_prompt();
    f.resolve(policy(Mode::Control), id, Choice::Deny);
    let failure = f.answer(a).unwrap_err();
    assert!(failure.message.contains("denied by the user"));
    assert!(f.app.ran.is_empty() && f.gate.prompts().is_empty());
}

#[test]
fn a_prompt_that_waited_too_long_times_out_and_never_runs() {
    let mut f = Fixture::new();
    let (c, a) = job(Call::SetEco { on: true });
    f.process(policy(Mode::Control), vec![c]);
    let id = f.only_prompt();
    f.now += PROMPT_TIMEOUT - Duration::from_millis(1);
    f.process(policy(Mode::Control), Vec::new());
    assert_eq!(
        f.gate.prompts().len(),
        1,
        "still waiting before the deadline"
    );
    // The click lands after the deadline but before the next expiry pass.
    f.now += Duration::from_millis(1);
    f.resolve(policy(Mode::Control), id, Choice::Once);
    let failure = f.answer(a).unwrap_err();
    assert_eq!(failure.code, ErrorCode::Timeout);
    assert!(failure.message.contains("waiting for confirmation"));
    assert!(f.app.ran.is_empty());
}

#[test]
fn expiry_alone_times_a_prompt_out_with_no_click() {
    let mut f = Fixture::new();
    let (c, a) = job(Call::SetEco { on: true });
    f.process(policy(Mode::Control), vec![c]);
    f.now += PROMPT_TIMEOUT;
    f.process(policy(Mode::Control), Vec::new());
    assert_eq!(f.answer(a).unwrap_err().code, ErrorCode::Timeout);
    assert!(f.gate.prompts().is_empty());
}

#[test]
fn a_call_the_agent_gave_up_on_is_dropped_by_expiry_too() {
    let mut f = Fixture::new();
    let (c, a) = job(Call::SetEco { on: true });
    f.process(policy(Mode::Control), vec![c]);
    drop(a);
    f.process(policy(Mode::Control), Vec::new());
    assert!(f.gate.prompts().is_empty(), "the dead prompt is removed");
}

#[test]
fn the_control_switch_turned_off_while_a_prompt_is_open_refuses_the_call() {
    let mut f = Fixture::new();
    let (c, a) = job(Call::SetEco { on: true });
    f.process(policy(Mode::Control), vec![c]);
    let id = f.only_prompt();
    let off = Policy {
        control: false,
        ..policy(Mode::Control)
    };
    f.resolve(off, id, Choice::Once);
    assert_eq!(f.answer(a).unwrap_err().code, ErrorCode::ControlDisabled);
    assert!(f.app.ran.is_empty());
}

#[test]
fn a_panic_in_a_confirmed_call_refuses_the_prompts_still_queued() {
    let mut f = Fixture::new();
    f.app.panic_on = Some("set_eco_mode");
    let (first, a) = job(Call::SetEco { on: true });
    let (second, b) = job(Call::Recording {
        camera: "c".into(),
        on: true,
    });
    f.process(policy(Mode::Control), vec![first, second]);
    assert_eq!(f.gate.prompts().len(), 2);
    let id = f.gate.prompts()[0].id;
    assert!(
        f.resolve(policy(Mode::Control), id, Choice::Once),
        "tripped"
    );
    assert!(f.gate.broken());
    assert_eq!(f.answer(a).unwrap_err().code, ErrorCode::Internal);
    assert_eq!(f.answer(b).unwrap_err().code, ErrorCode::Internal);
    assert!(f.gate.prompts().is_empty());
    let (late, c) = job(Call::AppStatus);
    f.process(policy(Mode::All), vec![late]);
    assert_eq!(f.answer(c).unwrap_err().code, ErrorCode::Internal);
}

#[test]
fn a_panicked_gate_refuses_before_creating_a_prompt() {
    let mut f = Fixture::new();
    f.app.panic_on = Some("app_status");
    let (bad, _a) = job(Call::AppStatus);
    assert!(f.process(policy(Mode::Never), vec![bad]));
    let (next, n) = job(Call::SetEco { on: true });
    f.process(policy(Mode::All), vec![next]);
    assert_eq!(f.answer(n).unwrap_err().code, ErrorCode::Internal);
    assert!(f.gate.prompts().is_empty());
}

// ---- the queue on its own ----------------------------------------------------------------

fn admit(q: &mut PromptQueue, mode: Mode, job: Job, now: Instant) -> Option<Job> {
    match q.admit(mode, job, &|c| c.name().to_owned(), now) {
        Admission::Run(job) => Some(job),
        Admission::Queued => None,
    }
}

#[test]
fn a_read_grant_never_lets_control_calls_through() {
    let mut q = PromptQueue::default();
    let now = Instant::now();
    let (read, _a) = job(Call::AppStatus);
    assert!(admit(&mut q, Mode::All, read, now).is_none());
    let id = q.prompts()[0].id;
    assert!(q.answer(id, Choice::Session, now).is_some());
    let (again, _b) = job(Call::ListCameras);
    assert!(
        admit(&mut q, Mode::All, again, now).is_some(),
        "reads stay allowed"
    );
    let (control, _c) = job(Call::SetEco { on: true });
    assert!(
        admit(&mut q, Mode::All, control, now).is_none(),
        "control asks"
    );
}

#[test]
fn a_control_grant_covers_reads_in_all_mode() {
    let mut q = PromptQueue::default();
    let now = Instant::now();
    let (control, _a) = job(Call::SetEco { on: true });
    assert!(admit(&mut q, Mode::All, control, now).is_none());
    let id = q.prompts()[0].id;
    assert!(q.answer(id, Choice::Session, now).is_some());
    let (read, _b) = job(Call::AppStatus);
    assert!(admit(&mut q, Mode::All, read, now).is_some());
}

#[test]
fn a_grant_covers_one_connection_until_it_closes() {
    let mut q = PromptQueue::default();
    let now = Instant::now();
    let (j, _a) = job_on(Call::SetEco { on: true }, 1, true);
    assert!(admit(&mut q, Mode::Control, j, now).is_none());
    let id = q.prompts()[0].id;
    assert!(q.answer(id, Choice::Session, now).is_some());
    let (same, _b) = job_on(Call::SetEco { on: false }, 1, true);
    assert!(admit(&mut q, Mode::Control, same, now).is_some());
    let (other, _c) = job_on(Call::SetEco { on: true }, 2, true);
    assert!(admit(&mut q, Mode::Control, other, now).is_none());
    q.close_session(1);
    let (again, _d) = job_on(Call::SetEco { on: true }, 1, true);
    assert!(admit(&mut q, Mode::Control, again, now).is_none());
    q.close_session(2);
    assert_eq!(
        q.prompts().len(),
        1,
        "closing a connection drops its prompts"
    );
}

#[test]
fn a_shared_connection_is_never_remembered() {
    let mut q = PromptQueue::default();
    let now = Instant::now();
    let (j, _a) = job_on(Call::SetEco { on: true }, 1, false);
    assert!(admit(&mut q, Mode::Control, j, now).is_none());
    assert!(!q.prompts()[0].can_remember);
    let id = q.prompts()[0].id;
    assert!(
        q.answer(id, Choice::Session, now).is_some(),
        "this call still runs"
    );
    let (next, _b) = job_on(Call::SetEco { on: false }, 1, false);
    assert!(
        admit(&mut q, Mode::Control, next, now).is_none(),
        "but the next one asks"
    );
}

#[test]
fn a_changed_rule_or_token_forgets_every_grant() {
    let mut f = Fixture::new();
    let (j, _a) = job(Call::SetEco { on: true });
    f.process(policy(Mode::Control), vec![j]);
    let id = f.only_prompt();
    f.resolve(policy(Mode::Control), id, Choice::Session);
    let (covered, _b) = job(Call::SetEco { on: false });
    f.process(policy(Mode::Control), vec![covered]);
    assert!(f.gate.prompts().is_empty(), "covered by the grant");

    // Mode change.
    f.gate.observe(policy(Mode::All));
    let (asked, _c) = job(Call::SetEco { on: true });
    f.process(policy(Mode::All), vec![asked]);
    assert_eq!(f.gate.prompts().len(), 1, "a new mode asks again");

    // Switch toggled off and on, and a replaced token.
    let id = f.only_prompt();
    f.resolve(policy(Mode::All), id, Choice::Session);
    let off = Policy {
        control: false,
        ..policy(Mode::All)
    };
    f.gate.observe(off);
    f.gate.observe(policy(Mode::All));
    let (again, _d) = job(Call::SetEco { on: true });
    f.process(policy(Mode::All), vec![again]);
    assert_eq!(f.gate.prompts().len(), 1, "toggling a switch asks again");
    let id = f.only_prompt();
    f.resolve(policy(Mode::All), id, Choice::Session);
    f.gate.reset_sessions();
    let (token, _e) = job(Call::SetEco { on: true });
    f.process(policy(Mode::All), vec![token]);
    assert_eq!(f.gate.prompts().len(), 1, "a new token asks again");
}

#[test]
fn prompts_keep_their_arrival_order() {
    let mut q = PromptQueue::default();
    let now = Instant::now();
    let (a, _ra) = job(Call::SetEco { on: true });
    let (b, _rb) = job(Call::SetEco { on: false });
    assert!(admit(&mut q, Mode::Control, a, now).is_none());
    assert!(admit(&mut q, Mode::Control, b, now).is_none());
    let ids: Vec<u64> = q.prompts().iter().map(|p| p.id).collect();
    assert!(ids[0] < ids[1]);
    assert!(q.answer(ids[0], Choice::Once, now).is_some());
    assert_eq!(q.drain().len(), 1);
}

#[test]
fn a_prompt_for_a_call_the_agent_gave_up_on_is_dropped_and_never_run() {
    let mut q = PromptQueue::default();
    let now = Instant::now();
    let (j, answer) = job(Call::SetEco { on: true });
    assert!(admit(&mut q, Mode::Control, j, now).is_none());
    let id = q.prompts()[0].id;
    drop(answer);
    assert!(
        q.answer(id, Choice::Once, now).is_none(),
        "a stale job must not run"
    );
}

#[test]
fn the_failure_for_a_timeout_is_the_timeout_code() {
    let failure = Failure::new(ErrorCode::Timeout, "x");
    assert_eq!(failure.code, ErrorCode::Timeout);
}
