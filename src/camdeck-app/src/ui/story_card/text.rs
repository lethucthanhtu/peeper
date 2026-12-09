//! The words of a story card and of the camera links, kept apart from drawing so they can be
//! tested as plain strings. Likelihood is always a word ("likely", "possible"), never a number.

use camdeck_sitemap::{Class, Likelihood, Node, Story, StoryState};

use crate::i18n::{self, Key};
use crate::story::site::{Hold, Learned, Link, Site};

/// What one story card says.
pub struct CardText {
    /// "Person left Gate".
    pub title: String,
    /// Where the story stands; empty for an ended story.
    pub state: String,
    /// The usual time has passed: the state line is drawn as a warning.
    pub overdue: bool,
    /// The most likely places, best first, each with its likelihood word.
    pub places: Vec<String>,
}

impl CardText {
    /// The whole card as one sentence list, for screen readers.
    pub fn a11y(&self) -> String {
        std::iter::once(&self.title)
            .chain(std::iter::once(&self.state).filter(|s| !s.is_empty()))
            .chain(&self.places)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(". ")
    }
}

/// The card text of `story` on `site`.
pub fn card(story: &Story, site: &Site) -> CardText {
    let from = site.name(&story.from);
    let toward = story.toward.as_ref().map(|k| site.name(k));
    let what = t(match story.class {
        Class::Person => Key::StoryPerson,
        Class::Vehicle => Key::StoryVehicle,
        Class::Animal => Key::StoryAnimal,
    });
    let title = fill(Key::StoryLeft, &[("what", what), ("camera", &from)]);
    let state = match (&story.state, &toward) {
        (StoryState::Learning { k, n }, _) => learning(*k, *n),
        (StoryState::Expected { window_s: (lo, hi) }, Some(cam)) => fill(
            Key::StoryExpectedAt,
            &[
                ("camera", cam),
                ("lo", &lo.to_string()),
                ("hi", &hi.to_string()),
            ],
        ),
        (StoryState::Expected { window_s: (lo, hi) }, None) => fill(
            Key::StoryExpected,
            &[("lo", &lo.to_string()), ("hi", &hi.to_string())],
        ),
        (StoryState::Overdue, Some(cam)) => fill(Key::StoryOverdueAt, &[("camera", cam)]),
        (StoryState::Overdue, None) => t(Key::StoryOverdue).to_owned(),
        (StoryState::Arrived, Some(cam)) => fill(Key::StoryArrivedAt, &[("camera", cam)]),
        (StoryState::Arrived, None) => t(Key::StoryArrived).to_owned(),
        (StoryState::Paused, _) => fill(
            match site.hold(&story.from) {
                Some(Hold::Slow) => Key::StorySlow,
                Some(Hold::Moved) | None => Key::StoryMoved,
            },
            &[("camera", &from)],
        ),
        (StoryState::Ended, _) => String::new(),
    };
    let places = story
        .top
        .iter()
        .filter_map(|(node, likelihood)| {
            let place = place(story, site, &from, toward.as_deref(), *node)?;
            Some(format!("{place} ({})", word(*likelihood)))
        })
        .collect();
    CardText {
        title,
        state,
        overdue: story.state == StoryState::Overdue,
        places,
    }
}

/// One line per camera link, then one per camera without any: the graph's content in words.
pub fn graph_lines(site: &Site) -> Vec<String> {
    let links = site.links.iter().map(|l| link(site, l));
    let lonely = site
        .cameras
        .iter()
        .filter(|c| !site.has_link(&c.key))
        .map(|c| format!("{}: {}", c.name, t(Key::StoryNotLinked)));
    links.chain(lonely).collect()
}

/// "Gate and Yard: linked".
pub fn link(site: &Site, link: &Link) -> String {
    let state = match link.learned {
        Learned::Linked => t(Key::StoryLinked).to_owned(),
        Learned::Learning { k, n } => learning(k, n),
    };
    fill(
        Key::StoryLinkA11y,
        &[
            ("a", &site.name(&link.a)),
            ("b", &site.name(&link.b)),
            ("state", &state),
        ],
    )
}

fn place(
    story: &Story,
    site: &Site,
    from: &str,
    toward: Option<&str>,
    node: Node,
) -> Option<String> {
    Some(match node {
        Node::Zone(z) => fill(
            Key::StoryAtCamera,
            &[("camera", &site.name(site.zones.get(&z)?))],
        ),
        Node::BlindSpot(_) => match (&story.toward, toward) {
            (Some(key), Some(name)) if !site.linked(&story.from, key) => {
                fill(Key::StoryBetween, &[("a", from), ("b", name)])
            }
            _ => t(Key::StoryBlindSpot).to_owned(),
        },
        Node::LeftSite => t(Key::StoryLeftSite).to_owned(),
        Node::Indoors => t(Key::StoryIndoors).to_owned(),
        Node::StandingStill => t(Key::StoryStill).to_owned(),
    })
}

fn learning(k: u32, n: u32) -> String {
    fill(
        Key::StoryLearning,
        &[("k", &k.to_string()), ("n", &n.to_string())],
    )
}

fn word(likelihood: Likelihood) -> &'static str {
    match likelihood {
        Likelihood::Likely => t(Key::StoryLikely),
        Likelihood::Possible => t(Key::StoryPossible),
    }
}

fn t(key: Key) -> &'static str {
    i18n::t(key)
}

/// The sentence of `key` with each `{name}` replaced by its value from `vars`, in one pass.
///
/// Values are copied as they are and never scanned again, so a camera called "Gate {b}" prints
/// as typed. A `{...}` that is not in `vars` stays as it is.
pub(super) fn fill(key: Key, vars: &[(&str, &str)]) -> String {
    fill_str(t(key), vars)
}

pub(super) fn fill_str(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((head, after)) = rest.split_once('{') {
        out.push_str(head);
        let known = after.split_once('}').and_then(|(name, tail)| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v, tail))
        });
        match known {
            Some((value, tail)) => {
                out.push_str(value);
                rest = tail;
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}
