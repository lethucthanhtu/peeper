//! The live grid: tiles, pages, fullscreen and stream quality.

use camdeck_config::model::Grid;
use camdeck_core::caps::LiveQuality;
use camdeck_core::ids::DeviceId;
use camdeck_media::session::StateKind;

use super::effect::Effect;
use super::msg::Msg;
use super::{AppState, quick_effects, unrouted};

impl AppState {
    /// The live quality chosen for `id`.
    pub fn live_quality(&self, id: &DeviceId) -> LiveQuality {
        self.settings
            .live_quality
            .get(id.as_str())
            .copied()
            .unwrap_or_default()
    }

    /// Devices on the current page, by slot.
    pub fn page_slots(&self) -> &[Option<DeviceId>] {
        self.layout.pages.get(self.page).map_or(&[], Vec::as_slice)
    }

    /// Every page has exactly `grid.tiles()` slots and there is at least one page.
    /// Unknown devices are dropped from the layout.
    pub(super) fn normalize_layout(&mut self) {
        let n = self.layout.grid.tiles();
        let known: Vec<DeviceId> = self.cameras.iter().map(|c| c.id.clone()).collect();
        for page in &mut self.layout.pages {
            page.resize(n, None);
            for slot in page.iter_mut() {
                if slot.as_ref().is_some_and(|d| !known.contains(d)) {
                    *slot = None;
                }
            }
        }
        if self.layout.pages.is_empty() {
            self.layout.pages.push(vec![None; n]);
        }
        self.page = self.page.min(self.layout.pages.len() - 1);
    }

    /// Puts `id` into the first empty slot, adding a page when all are full.
    pub(super) fn place(&mut self, id: DeviceId) {
        if self
            .layout
            .pages
            .iter()
            .flatten()
            .flatten()
            .any(|d| d == &id)
        {
            return;
        }
        let n = self.layout.grid.tiles();
        for page in &mut self.layout.pages {
            if let Some(slot) = page.iter_mut().find(|s| s.is_none()) {
                *slot = Some(id);
                return;
            }
        }
        let mut page = vec![None; n];
        page[0] = Some(id);
        self.layout.pages.push(page);
    }

    pub(super) fn set_fullscreen(&mut self, slot: Option<usize>) {
        self.fullscreen = slot;
        self.layout.fullscreen = slot.map(|s| (self.page, s));
    }

    /// Leaves fullscreen when the slot it shows has just been emptied.
    pub(super) fn leave_fullscreen_if_empty(&mut self) {
        if self
            .fullscreen
            .is_some_and(|s| self.page_slots().get(s).is_some_and(Option::is_none))
        {
            self.set_fullscreen(None);
        }
    }

    fn reflow(&mut self, grid: Grid) {
        let n = grid.tiles();
        let devices: Vec<DeviceId> = self
            .layout
            .pages
            .iter()
            .flatten()
            .flatten()
            .cloned()
            .collect();
        let mut pages: Vec<Vec<Option<DeviceId>>> = devices
            .chunks(n)
            .map(|c| {
                let mut p: Vec<Option<DeviceId>> = c.iter().cloned().map(Some).collect();
                p.resize(n, None);
                p
            })
            .collect();
        if pages.is_empty() {
            pages.push(vec![None; n]);
        }
        self.layout.grid = grid;
        self.layout.pages = pages;
        self.page = self.page.min(self.layout.pages.len() - 1);
        self.set_fullscreen(None);
    }
}

/// Changes the grid, tiles, pages and stream choices.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::SetGrid(grid) => {
            if grid == state.layout.grid {
                return Vec::new();
            }
            state.reflow(grid);
            vec![Effect::SaveLayout]
        }
        Msg::AssignTile { page, slot, device } => {
            let n = state.layout.grid.tiles();
            if slot >= n || page > state.layout.pages.len() {
                return Vec::new();
            }
            if device.as_ref().is_some_and(|d| state.camera(d).is_none()) {
                return Vec::new();
            }
            if page == state.layout.pages.len() {
                state.layout.pages.push(vec![None; n]);
            }
            if let Some(d) = &device {
                for s in state.layout.pages.iter_mut().flatten() {
                    if s.as_ref() == Some(d) {
                        *s = None;
                    }
                }
            }
            state.layout.pages[page][slot] = device;
            state.leave_fullscreen_if_empty();
            vec![Effect::SaveLayout]
        }
        Msg::ToggleFullscreen(slot) => {
            if slot >= state.layout.grid.tiles() {
                return Vec::new();
            }
            let next = (state.fullscreen != Some(slot)).then_some(slot);
            state.set_fullscreen(next);
            vec![Effect::SaveLayout]
        }
        Msg::NextPage => {
            if state.page + 1 < state.layout.pages.len() {
                state.page += 1;
                state.set_fullscreen(None);
            }
            Vec::new()
        }
        Msg::PrevPage => {
            if state.page > 0 {
                state.page -= 1;
                state.set_fullscreen(None);
            }
            Vec::new()
        }
        Msg::TileUpdate(id, view) => {
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            let was_live = state
                .tiles
                .get(&id)
                .is_some_and(|v| v.state == StateKind::Live);
            let live = view.state == StateKind::Live;
            let failed = matches!(
                view.state,
                StateKind::Reconnecting | StateKind::DeviceLost | StateKind::ProviderUnavailable
            );
            super::speech::stream_changed(state, &id, &view);
            state.tiles.insert(id.clone(), view);
            state.maint.stream_changed(&id, live);
            let out = state.quick.stream_changed(&id, live, failed);
            let mut fx = quick_effects(state, out);
            fx.extend(super::scan::on_stream(state, &id, live, failed));
            if live && !was_live {
                fx.push(Effect::FetchPresets(id));
            }
            fx
        }
        Msg::StreamChosen(id, stream) => {
            if state.chosen.get(&id) == Some(&stream) {
                return Vec::new();
            }
            tracing::info!(
                stream = ?stream,
                quality = ?state.live_quality(&id),
                eco = state.settings.eco,
                "live stream chosen"
            );
            state.chosen.insert(id.clone(), stream.clone());
            if super::scan::hold_stream(state, &id) {
                return Vec::new();
            }
            vec![Effect::SwitchStream(id, stream)]
        }
        Msg::SetLiveQuality(id, quality) => {
            if state.camera(&id).is_none() || state.live_quality(&id) == quality {
                return Vec::new();
            }
            if quality == LiveQuality::Auto {
                state.settings.live_quality.remove(id.as_str());
            } else {
                state
                    .settings
                    .live_quality
                    .insert(id.as_str().to_owned(), quality);
            }
            vec![Effect::SaveConfig]
        }
        Msg::Retry(id) => vec![Effect::RetryTile(id)],
        Msg::EphemeralSecret(id, secret) => vec![Effect::SetEphemeral(id, secret)],
        other => unrouted(other),
    }
}
