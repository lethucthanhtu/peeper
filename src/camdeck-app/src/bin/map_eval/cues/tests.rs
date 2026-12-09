use super::*;

fn h(from: usize, to: usize) -> Handoff {
    Handoff {
        from,
        to,
        seconds: 2.0,
    }
}

#[test]
fn only_hand_offs_between_the_true_tracks_count() {
    let truth = [h(0, 1), h(2, 3)];
    assert_eq!(true_count(&[h(0, 1), h(0, 3), h(2, 3)], &truth), 2);
    assert_eq!(true_count(&[], &truth), 0);
}
