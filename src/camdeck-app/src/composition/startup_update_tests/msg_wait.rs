//! Waiting for the messages of background work. One effect may start several jobs, so their
//! messages arrive in any order: the ones a wait passes over stay parked for later waits.

use std::time::Duration;

use camdeck_core::test_support::poll_until;

use super::{Fixture, Msg};

const TIMEOUT: Duration = Duration::from_secs(10);
/// How long a message that must not come gets to show up.
const SETTLE: Duration = Duration::from_millis(300);
const STEP: Duration = Duration::from_millis(5);

/// Waits for the next message, whatever it is. Only for work that sends one message at a time.
pub(super) fn next_msg(f: &Fixture) -> Msg {
    wait_for_msg(f, "any message", |_| true)
}

/// Waits for the first message that is `wanted` and parks the others.
pub(super) fn wait_for_msg(f: &Fixture, description: &str, wanted: impl Fn(&Msg) -> bool) -> Msg {
    wait_within(f, TIMEOUT, description, wanted)
}

/// Fails when an `unwanted` message is parked or arrives while background work settles.
pub(super) fn assert_no_msg(f: &Fixture, description: &str, unwanted: impl Fn(&Msg) -> bool) {
    let found = poll_until(SETTLE, STEP, || {
        park_new(f);
        f.pending.borrow().iter().any(&unwanted)
    });
    assert!(
        !found,
        "unexpected {description}; parked messages: {:?}",
        f.pending.borrow()
    );
}

fn wait_within(
    f: &Fixture,
    timeout: Duration,
    description: &str,
    wanted: impl Fn(&Msg) -> bool,
) -> Msg {
    let mut msg = None;
    poll_until(timeout, STEP, || {
        park_new(f);
        let mut parked = f.pending.borrow_mut();
        msg = parked
            .iter()
            .position(&wanted)
            .and_then(|index| parked.remove(index));
        msg.is_some()
    });
    msg.unwrap_or_else(|| {
        panic!(
            "timed out after {timeout:?}: {description}; parked messages: {:?}",
            f.pending.borrow()
        )
    })
}

fn park_new(f: &Fixture) {
    f.pending.borrow_mut().extend(f.rt.drain_msgs());
}

#[test]
fn a_wait_parks_the_messages_it_passes_over() {
    let f = super::fixture();
    f.rt.notifier().send(Msg::SyncSoon);
    f.rt.notifier().send(Msg::RunOnStartupIs(true));
    let wanted = |m: &Msg| matches!(m, Msg::RunOnStartupIs(true));
    wait_for_msg(&f, "RunOnStartupIs", wanted);
    assert!(matches!(next_msg(&f), Msg::SyncSoon));
}

#[test]
#[should_panic(expected = "a restore; parked messages: [SyncSoon]")]
fn a_wait_that_times_out_prints_the_parked_messages() {
    let f = super::fixture();
    f.rt.notifier().send(Msg::SyncSoon);
    wait_within(&f, Duration::from_millis(20), "a restore", |m| {
        matches!(m, Msg::SyncRestored { .. })
    });
}

#[test]
#[should_panic(expected = "unexpected restore; parked messages: [SyncSoon]")]
fn assert_no_msg_fails_when_the_unwanted_message_is_parked() {
    let f = super::fixture();
    f.rt.notifier().send(Msg::SyncSoon);
    assert_no_msg(&f, "restore", |m| matches!(m, Msg::SyncSoon));
}
