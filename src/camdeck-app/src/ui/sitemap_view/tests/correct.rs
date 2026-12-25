//! The correction popover: the words in both languages, the radio group a screen reader hears,
//! the guess pill, Change in the camera card, Esc and Skip. Synthetic fixture only.

use std::cell::RefCell;
use std::rc::Rc;

use eframe::egui::{self, Key, accesskit::Role, accesskit::Toggled};
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_sitemap::model::Mount;

use super::iso::{YARD_AT, mount, spatial_map, yard};
use super::place::scanning::STARTS;
use super::{Rig, camera_name, empty_site, live, show};
use crate::i18n::{self, Lang, map::map2d_edit as say};
use crate::sitemap::update;
use crate::state::{AppState, Msg};
use crate::ui::sitemap_view::ViewState;
use crate::ui::theme;

/// The fixture with Yard sure it is outdoors: an Auto guess, no owner's word yet.
pub(super) fn yard_outdoor() -> AppState {
    let mut state = spatial_map();
    if let Some(spatial) = state.sitemap.site.as_mut().and_then(|s| s.spatial.as_mut()) {
        spatial
            .mounts
            .insert(yard(), mount(YARD_AT, 3.0, Mount::Outdoor, 0.9));
    }
    state
}

/// A rig that applies what the view sends, as the app does, over a view in `mem`.
pub(super) fn rig_with(state: AppState, mem: ViewState) -> Rig {
    rig_on(&Rc::new(RefCell::new(state)), mem)
}

/// Like [`rig_with`], over a state the test can change between two frames.
pub(super) fn rig_on(state: &Rc<RefCell<AppState>>, mut mem: ViewState) -> Rig {
    let msgs = Rc::new(RefCell::new(Vec::new()));
    let (app, out) = (Rc::clone(state), Rc::clone(&msgs));
    let site = empty_site();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(900.0, 640.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| {
            let mut state = app.borrow_mut();
            let sent: Vec<Msg> = show(ui, &state, &mut mem, &site);
            for m in &sent {
                if let Msg::Sitemap(m) = m {
                    update(&mut state, m.clone());
                }
            }
            out.borrow_mut().extend(sent);
        });
    harness.run();
    Rig { harness, msgs }
}

/// The map with the popover open on Yard, Indoors picked.
const CHANGE: &str = "Change Yard to inside";

/// Opens the question about Yard from its card.
fn ask(rig: &mut Rig) {
    rig.harness
        .get_by_role_and_label(Role::Button, CHANGE)
        .scroll_to_me();
    rig.harness
        .get_by_role_and_label(Role::Button, CHANGE)
        .focus();
    rig.harness.run();
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
}

fn correcting(state: AppState) -> Rig {
    let mut mem = ViewState::default();
    mem.correct.open(yard(), Mount::Indoor, None);
    let mut rig = rig_with(state, mem);
    rig.harness.run();
    rig
}

#[test]
fn an_open_correction_and_its_undo_are_inert_while_read_only() {
    let mut state = yard_outdoor();
    state.sitemap.read_only = true;
    let mut mem = ViewState::default();
    mem.correct.open(yard(), Mount::Indoor, None);
    mem.correct.arm(yard(), Mount::Indoor, Mount::Outdoor);
    let rig = rig_with(state, mem);

    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, say::confirm())
            .is_none()
    );
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, say::undo())
            .is_none()
    );
    assert!(facts(&rig).is_empty());
}

/// The view alone: the whole Map screen also drops an open correction when a scan starts.
#[test]
fn a_scan_takes_away_an_open_correction_and_its_undo() {
    i18n::set_lang(i18n::Lang::En);
    for (what, start) in STARTS {
        for (answered, label) in [(false, say::confirm()), (true, say::undo())] {
            let mut state = yard_outdoor();
            live(&mut state, 0);
            let state = Rc::new(RefCell::new(state));
            let mut mem = ViewState::default();
            mem.correct.open(yard(), Mount::Indoor, None);
            let mut rig = rig_on(&state, mem);
            rig.harness.run();
            if answered {
                rig.harness
                    .get_by_role_and_label(Role::Button, say::confirm())
                    .click();
                rig.harness.run();
            }
            let up = |rig: &Rig| {
                let button = rig.harness.query_by_role_and_label(Role::Button, label);
                button.is_some()
            };
            assert!(up(&rig), "{what}: {label}");
            let before = facts(&rig);
            start(&mut state.borrow_mut());
            rig.harness.run();
            assert!(!up(&rig), "{what}: {label}");
            rig.harness.key_press(Key::Enter);
            rig.harness
                .key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
            rig.harness.run();
            assert_eq!(facts(&rig), before, "{what}: {label}");
        }
    }
}

/// The map just after the owner set Yard indoors, with its Undo toast up.
pub(super) fn corrected() -> Rig {
    let mut rig = correcting(yard_outdoor());
    rig.harness
        .get_by_role_and_label(Role::Button, say::confirm())
        .click();
    rig.harness.run();
    rig
}

/// The `SetMountFact` messages sent so far, in order.
pub(super) fn facts(rig: &Rig) -> Vec<String> {
    super::sent(rig)
        .into_iter()
        .filter(|m| m.contains("SetMountFact"))
        .collect()
}

pub(super) fn toast_up(rig: &Rig) -> bool {
    rig.harness
        .query_by_role_and_label(Role::Button, say::undo())
        .is_some()
}

#[test]
fn the_popover_asks_in_both_languages() {
    assert_eq!(
        say::question_in(Lang::En, "Kitchen cam"),
        "Is the Kitchen cam indoors or outdoors?"
    );
    assert_eq!(
        say::question_in(Lang::Vi, "Cam Bếp"),
        "Cam Bếp ở trong nhà hay ngoài trời?"
    );
    for lang in [Lang::En, Lang::Vi] {
        let state = yard_outdoor();
        i18n::set_lang(lang);
        let rig = correcting(state);
        let h = &rig.harness;
        let question = say::question_in(lang, "Yard");
        assert!(
            h.query_all_by_label(&question).next().is_some(),
            "{question}"
        );
        h.get_by_role_and_label(Role::RadioButton, say::indoors_in(lang));
        h.get_by_role_and_label(Role::RadioButton, say::outdoors_in(lang));
        h.get_by_role_and_label(Role::Button, say::skip_in(lang));
        h.get_by_role_and_label(Role::Button, say::confirm_in(lang));
    }
    assert_eq!(say::skip_in(Lang::Vi), "Bỏ qua, giữ như cũ");
}

#[test]
fn the_answers_are_a_radio_group_that_says_which_is_checked() {
    let rig = correcting(yard_outdoor());
    let group = rig.harness.get_by_role(Role::RadioGroup);
    assert_eq!(
        group.accesskit_node().label().as_deref(),
        Some("Is the Yard indoors or outdoors?")
    );
    let checked = |words: &str| {
        rig.harness
            .get_by_role_and_label(Role::RadioButton, words)
            .accesskit_node()
            .toggled()
    };
    assert_eq!(checked(say::indoors()), Some(Toggled::True));
    assert_eq!(checked(say::outdoors()), Some(Toggled::False));
}

#[test]
fn an_arrow_key_picks_the_other_answer() {
    let mut rig = correcting(yard_outdoor());
    rig.harness.key_press(Key::ArrowRight);
    rig.harness.run();
    let outdoors = rig
        .harness
        .get_by_role_and_label(Role::RadioButton, say::outdoors());
    assert_eq!(outdoors.accesskit_node().toggled(), Some(Toggled::True));
    assert!(outdoors.accesskit_node().is_focused());
}

#[test]
fn the_guess_pill_stands_on_the_map_only_while_its_question_is_open() {
    let state = yard_outdoor();
    let name = camera_name(&state, 1);
    let mut rig = rig_with(state, ViewState::default());
    rig.harness
        .get_by_role_and_label(Role::Button, &name)
        .click();
    rig.harness.run();
    let pill = say::guess_a11y("Yard", true);
    assert_eq!(pill, "Correct the guess for Yard: auto-detected outdoor");
    let is_up = |rig: &Rig| {
        let pill = rig.harness.query_by_role_and_label(Role::Button, &pill);
        pill.is_some()
    };
    assert!(!is_up(&rig));
    ask(&mut rig);
    assert!(is_up(&rig));
    // The guess was outdoors, so the popover offers the other side.
    let indoors = rig
        .harness
        .get_by_role_and_label(Role::RadioButton, say::indoors());
    assert_eq!(indoors.accesskit_node().toggled(), Some(Toggled::True));

    rig.harness.key_press(Key::Escape);
    rig.harness.run();
    assert!(rig.harness.query_by_role(Role::RadioGroup).is_none());
    assert!(!is_up(&rig));
    let back = rig.harness.get_by_role_and_label(Role::Button, CHANGE);
    assert!(back.accesskit_node().is_focused(), "the focus goes back");
    // Esc closed the popover only: the map is still on Yard.
    assert!(facts(&rig).is_empty());
}

#[test]
fn change_in_the_camera_card_opens_the_popover_and_sends_nothing() {
    let state = yard_outdoor();
    let name = camera_name(&state, 1);
    let mut rig = rig_with(state, ViewState::default());
    rig.harness
        .get_by_role_and_label(Role::Button, &name)
        .click();
    rig.harness.run();
    ask(&mut rig);
    let group = rig.harness.get_by_role(Role::RadioGroup);
    assert_eq!(
        group.accesskit_node().label().as_deref(),
        Some("Is the Yard indoors or outdoors?")
    );
    assert!(facts(&rig).is_empty(), "nothing is saved before Confirm");
}

#[test]
fn skip_sends_nothing() {
    let mut rig = correcting(yard_outdoor());
    rig.harness
        .get_by_role_and_label(Role::Button, say::skip())
        .click();
    rig.harness.run();
    assert!(rig.harness.query_by_role(Role::RadioGroup).is_none());
    assert!(facts(&rig).is_empty());
    assert!(!toast_up(&rig));
}

#[test]
fn confirm_gives_the_focus_to_the_camera_chip() {
    let state = yard_outdoor();
    let name = camera_name(&state, 1);
    let mut rig = rig_with(state, ViewState::default());
    rig.harness
        .get_by_role_and_label(Role::Button, &name)
        .click();
    rig.harness.run();
    let pill = say::guess_a11y("Yard", true);
    ask(&mut rig);
    rig.harness
        .get_by_role_and_label(Role::Button, say::confirm())
        .click();
    rig.harness.run();
    // The pill is gone once the owner said it, so the chip takes the focus.
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, &pill)
            .is_none()
    );
    let focused = rig
        .harness
        .query_all_by_role(Role::Button)
        .find(|b| b.accesskit_node().is_focused())
        .and_then(|b| b.accesskit_node().label());
    assert_eq!(focused, Some(name));
}
