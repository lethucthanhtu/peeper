use super::*;

const Z1: ZoneId = ZoneId(1);
const Z2: ZoneId = ZoneId(2);

#[test]
fn near_a_frame_edge_is_left_site_whatever_the_rest() {
    for at in [[0.02, 0.5], [0.97, 0.5], [0.5, 0.01], [0.5, 0.96]] {
        assert_eq!(Sink::classify(at, 0.0, true), Sink::LeftSite, "{at:?}");
    }
}

#[test]
fn blind_spots_beat_speed_in_mid_frame() {
    assert_eq!(Sink::classify([0.5, 0.5], 0.0, true), Sink::Blind);
    assert_eq!(Sink::classify([0.5, 0.5], 0.4, true), Sink::Blind);
}

#[test]
fn mid_frame_splits_on_speed() {
    assert_eq!(Sink::classify([0.5, 0.5], 0.0, false), Sink::Still);
    assert_eq!(
        Sink::classify([0.5, 0.5], STILL_SPEED, false),
        Sink::Indoors
    );
    assert_eq!(Sink::classify([0.5, 0.5], 0.4, false), Sink::Indoors);
}

#[test]
fn a_point_that_is_not_a_number_is_not_left_site() {
    assert_eq!(Sink::classify([f32::NAN, 0.5], 0.4, false), Sink::Indoors);
    assert_eq!(Sink::classify([0.5, 0.5], f32::NAN, false), Sink::Indoors);
}

#[test]
fn add_counts_per_zone_and_sink() {
    let mut m = SinkModel::new();
    assert!(m.is_empty());
    m.add(Z1, Sink::LeftSite);
    m.add(Z1, Sink::LeftSite);
    m.add(Z1, Sink::Still);
    m.add(Z2, Sink::Blind);
    m.add(Z2, Sink::Indoors);
    let c = m.get(Z1);
    assert_eq!(
        (c.left_site, c.indoors, c.still, c.blind, c.exits),
        (2, 0, 1, 0, 0)
    );
    assert_eq!(m.get(Z2).blind, 1);
    assert_eq!(m.get(Z2).indoors, 1);
    assert_eq!(m.get(ZoneId(9)), SinkCounts::default());
}

#[test]
fn forget_and_clear_drop_counts() {
    let mut m = SinkModel::new();
    m.add(Z1, Sink::Still);
    m.add(Z2, Sink::Still);
    m.forget(&[Z1]);
    assert_eq!(m.get(Z1), SinkCounts::default());
    assert_eq!(m.get(Z2).still, 1);
    m.clear();
    assert!(m.is_empty());
}

#[test]
fn the_number_of_zones_is_bounded() {
    let mut m = SinkModel::new();
    for i in 0..(MAX_EXITS as u32 + 10) {
        m.add(ZoneId(i), Sink::Indoors);
    }
    assert_eq!(m.counts().len(), MAX_EXITS);
    m.add(ZoneId(0), Sink::Indoors);
    assert_eq!(m.get(ZoneId(0)).indoors, 2, "a known zone still counts");
}

#[test]
fn restore_replaces_zeroes_the_exit_share_and_is_bounded() {
    let mut m = SinkModel::new();
    m.add(Z2, Sink::Blind);
    let c = SinkCounts {
        exits: 30,
        left_site: 1,
        indoors: 2,
        still: 3,
        blind: 4,
    };
    m.restore([(Z1, c), (Z2, SinkCounts::default())]);
    assert_eq!(m.get(Z2), SinkCounts::default(), "replaced");
    assert_eq!(m.get(Z1), SinkCounts { exits: 0, ..c });
    let many = (0..MAX_EXITS as u32 + 5).map(|i| (ZoneId(i), c));
    m.restore(many);
    assert_eq!(m.counts().len(), MAX_EXITS);
}
