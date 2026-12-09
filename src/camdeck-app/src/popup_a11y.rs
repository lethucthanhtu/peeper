//! Screen-reader support for popup windows (UX-01, ADR-0065).
//!
//! eframe runs an AccessKit adapter for the main window only. A popup opened as an OS window has
//! its own `egui::ViewportId`, and egui builds an accessibility tree for it on every pass, but the
//! backend drops that tree: Narrator sees an empty window. This module gives each popup window its
//! own accessibility layer through one code path:
//!
//! - [`PopupA11y`] is an egui [`Plugin`]. Its output hook takes the popup's tree update out of the
//!   frame output and hands it to an [`A11yPlatform`]; its input hook feeds action requests from
//!   the screen reader (click, focus, ...) back into the popup's next frame and turns the tree
//!   generation on when the screen reader asks for it.
//! - [`A11yPlatform`] is the OS side, one layer per window handle. The real one ([`win`], Windows
//!   only) answers `WM_GETOBJECT` for the popup window; tests use a fake. Off Windows nothing
//!   attaches.
//! - [`A11yLink`] is the thread-safe mailbox between the two: the OS side posts activation and
//!   action requests there and wakes the popup's frame.
//!
//! The popup manager calls [`sync`] for every adopted popup window each frame and [`detach`] when
//! the popup closes. Nothing else needs to know about accessibility.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use eframe::egui::accesskit::{ActionRequest, TreeUpdate};
use eframe::egui::mutex::Mutex;
use eframe::egui::{Context, Event, FullOutput, Plugin, RawInput, ViewportId};

#[cfg(windows)]
pub(crate) mod win;

/// The mailbox between a popup's OS accessibility layer and its egui frames.
///
/// The OS side may call these methods from any thread; the frames read them in the plugin's
/// input hook.
pub struct A11yLink {
    /// A screen reader asked for the tree and has not been served yet.
    activation: AtomicBool,
    actions: Mutex<Vec<ActionRequest>>,
    /// Requests a repaint of the popup's viewport.
    wake: Box<dyn Fn() + Send + Sync>,
}

impl A11yLink {
    /// A link that calls `wake` whenever the OS side posts something that needs a new frame.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            activation: AtomicBool::new(false),
            actions: Mutex::new(Vec::new()),
            wake: Box::new(wake),
        }
    }

    /// A screen reader asked for the accessibility tree: the next frame must produce one.
    pub fn request_activation(&self) {
        self.activation.store(true, Ordering::SeqCst);
        (self.wake)();
    }

    /// A screen reader asked the popup to do something (click a button, move the focus, ...).
    pub fn push_action(&self, request: ActionRequest) {
        self.actions.lock().push(request);
        (self.wake)();
    }

    fn take_activation(&self) -> bool {
        self.activation.swap(false, Ordering::SeqCst)
    }

    fn drain_actions(&self) -> Vec<ActionRequest> {
        std::mem::take(&mut *self.actions.lock())
    }
}

/// The OS accessibility layer of popup windows, keyed by raw window handle.
pub trait A11yPlatform: Send + Sync + 'static {
    /// Starts serving the accessibility tree of the window `hwnd`; screen-reader requests go to
    /// `link`. Returns whether a layer exists for the window afterwards.
    fn attach(&self, hwnd: isize, link: Arc<A11yLink>) -> bool;
    /// Delivers a new tree update for the window `hwnd`.
    fn update(&self, hwnd: isize, tree: TreeUpdate);
    /// Stops serving the window `hwnd` (a no-op when none is attached).
    fn detach(&self, hwnd: isize);
}

/// The platform without an accessibility layer; used where there is no OS support.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoA11y;

impl A11yPlatform for NoA11y {
    fn attach(&self, _hwnd: isize, _link: Arc<A11yLink>) -> bool {
        false
    }
    fn update(&self, _hwnd: isize, _tree: TreeUpdate) {}
    fn detach(&self, _hwnd: isize) {}
}

/// One attached popup window.
struct Layer {
    hwnd: isize,
    /// Names the window's root node when egui gives it no name.
    title: String,
    /// The OS side owns the link; it is gone once the window is destroyed.
    link: Weak<A11yLink>,
}

/// The egui plugin that connects popup viewports to an [`A11yPlatform`].
pub struct PopupA11y {
    platform: Box<dyn A11yPlatform>,
    layers: HashMap<ViewportId, Layer>,
    /// The viewports whose pass is running, innermost last. The output hook has no viewport id,
    /// and an immediate viewport runs its pass inside its parent's.
    running: Vec<ViewportId>,
}

impl PopupA11y {
    /// A plugin that serves popup windows through `platform`.
    pub fn new(platform: impl A11yPlatform) -> Self {
        Self {
            platform: Box::new(platform),
            layers: HashMap::new(),
            running: Vec::new(),
        }
    }

    /// Makes sure the popup `viewport`, shown in the window `hwnd`, has a layer and that the
    /// layer's window name is `title`. Safe to call every frame. Returns whether a layer exists.
    fn sync(&mut self, ctx: &Context, viewport: ViewportId, hwnd: isize, title: &str) -> bool {
        if let Some(layer) = self.layers.get_mut(&viewport) {
            // A dead link means the OS side dropped the window's layer (the window was destroyed).
            if layer.hwnd == hwnd && layer.link.strong_count() > 0 {
                if layer.title != title {
                    layer.title = title.to_owned();
                }
                return true;
            }
            // The OS window was replaced or destroyed: the old layer is of no use any more.
            self.detach(viewport);
        }
        let wake_ctx = ctx.clone();
        let link = Arc::new(A11yLink::new(move || wake_ctx.request_repaint_of(viewport)));
        if !self.platform.attach(hwnd, Arc::clone(&link)) {
            return false;
        }
        self.layers.insert(
            viewport,
            Layer {
                hwnd,
                title: title.to_owned(),
                link: Arc::downgrade(&link),
            },
        );
        true
    }

    fn detach(&mut self, viewport: ViewportId) {
        if let Some(layer) = self.layers.remove(&viewport) {
            self.platform.detach(layer.hwnd);
        }
    }
}

impl Plugin for PopupA11y {
    fn debug_name(&self) -> &'static str {
        "PopupA11y"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        self.running.push(input.viewport_id);
        let Some(link) = self
            .layers
            .get(&input.viewport_id)
            .and_then(|layer| layer.link.upgrade())
        else {
            return;
        };
        if link.take_activation() {
            // egui builds the tree for every viewport once it is on, so this also serves the
            // popup in this very pass.
            ctx.enable_accesskit();
        }
        input.events.extend(
            link.drain_actions()
                .into_iter()
                .map(Event::AccessKitActionRequest),
        );
    }

    fn output_hook(&mut self, _ctx: &Context, output: &mut FullOutput) {
        let Some(layer) = self
            .running
            .pop()
            .and_then(|viewport| self.layers.get(&viewport))
        else {
            return;
        };
        if let Some(mut update) = output.platform_output.accesskit_update.take() {
            name_root(&mut update, &layer.title);
            self.platform.update(layer.hwnd, update);
        }
    }
}

/// Gives the root (window) node of `update` the name `title` unless it already has one.
fn name_root(update: &mut TreeUpdate, title: &str) {
    let Some(root) = update.tree.as_ref().map(|tree| tree.root) else {
        return;
    };
    if title.is_empty() {
        return;
    }
    if let Some((_, node)) = update.nodes.iter_mut().find(|(id, _)| *id == root)
        && node.label().is_none()
    {
        node.set_label(title);
    }
}

/// The platform for this build: the Windows UI Automation layer, or none.
fn system_platform() -> Box<dyn A11yPlatform> {
    #[cfg(windows)]
    {
        Box::new(win::WinPlatform)
    }
    #[cfg(not(windows))]
    {
        Box::new(NoA11y)
    }
}

/// Registers the plugin on `ctx` with the system platform. Does nothing when a plugin is already
/// registered (also one with a fake platform from a test).
pub fn install(ctx: &Context) {
    if ctx.plugin_opt::<PopupA11y>().is_none() {
        ctx.add_plugin(PopupA11y {
            platform: system_platform(),
            layers: HashMap::new(),
            running: Vec::new(),
        });
    }
}

/// Makes sure the popup `viewport`, shown in the OS window `hwnd`, has an accessibility layer
/// whose window is named `title`. Registers the plugin on first use. Call it every frame for
/// every adopted popup window. Returns whether the window has a layer.
pub fn sync(ctx: &Context, viewport: ViewportId, hwnd: isize, title: &str) -> bool {
    install(ctx);
    ctx.with_plugin(|plugin: &mut PopupA11y| plugin.sync(ctx, viewport, hwnd, title))
        .unwrap_or(false)
}

/// Removes the accessibility layer of the popup `viewport`, if any. Call it when the popup closes.
pub fn detach(ctx: &Context, viewport: ViewportId) {
    ctx.with_plugin(|plugin: &mut PopupA11y| plugin.detach(viewport));
}

#[cfg(test)]
pub(crate) mod test_support;

#[cfg(test)]
mod tests {
    use super::test_support::{Call, Fake};
    use super::*;
    use eframe::egui::ViewportInfo;
    use eframe::egui::accesskit::{Action, Node, NodeId, Role, TreeId, TreeInfo};

    fn popup() -> ViewportId {
        ViewportId::from_hash_of("test.popup")
    }

    fn context(fake: &Fake) -> Context {
        let ctx = Context::default();
        ctx.add_plugin(PopupA11y::new(fake.clone()));
        ctx
    }

    /// The input of a pass of `viewport`, which egui requires to know the viewport.
    fn input_for(viewport: ViewportId) -> RawInput {
        RawInput {
            viewport_id: viewport,
            viewports: std::iter::once((viewport, ViewportInfo::default())).collect(),
            ..RawInput::default()
        }
    }

    /// One pass of `viewport`; returns the output and the events its input held.
    fn pass(ctx: &Context, viewport: ViewportId) -> (FullOutput, Vec<Event>) {
        let mut seen = Vec::new();
        let mut output = ctx.run_ui(input_for(viewport), |ui| {
            seen = ui.input(|i| i.events.clone());
            let _ = ui.button("Save");
        });
        output.textures_delta.clear();
        (output, seen)
    }

    #[test]
    fn a_popup_viewport_update_goes_to_its_window_and_not_to_the_backend() {
        let fake = Fake::default();
        let ctx = context(&fake);
        ctx.enable_accesskit();
        assert!(sync(&ctx, popup(), 7, "Settings"));
        let _ = fake.calls();

        let (output, _) = pass(&ctx, popup());

        assert!(
            output.platform_output.accesskit_update.is_none(),
            "taken out of the frame output"
        );
        let calls = fake.calls();
        assert!(
            matches!(calls.as_slice(), [Call::Update(7, labels)] if !labels.is_empty()),
            "{calls:?}"
        );
    }

    #[test]
    fn the_root_viewport_update_is_left_alone() {
        let fake = Fake::default();
        let ctx = context(&fake);
        ctx.enable_accesskit();
        assert!(sync(&ctx, popup(), 7, "Settings"));
        let _ = fake.calls();

        let (output, _) = pass(&ctx, ViewportId::ROOT);

        assert!(output.platform_output.accesskit_update.is_some());
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn a_popup_window_is_named_by_its_title() {
        let fake = Fake::default();
        let ctx = context(&fake);
        ctx.enable_accesskit();
        assert!(sync(&ctx, popup(), 7, "Settings"));
        let _ = fake.calls();

        let _ = pass(&ctx, popup());

        let calls = fake.calls();
        let [Call::Update(_, labels)] = calls.as_slice() else {
            panic!("{calls:?}");
        };
        assert!(
            labels.contains(&Some("Settings".to_owned())),
            "the root window node carries the title: {labels:?}"
        );
    }

    #[test]
    fn a_new_title_renames_the_window_without_a_second_layer() {
        let fake = Fake::default();
        let ctx = context(&fake);
        ctx.enable_accesskit();
        assert!(sync(&ctx, popup(), 7, "Settings"));
        assert!(sync(&ctx, popup(), 7, "Cai dat"));
        assert_eq!(fake.calls(), vec![Call::Attach(7)]);

        let _ = pass(&ctx, popup());

        let calls = fake.calls();
        let [Call::Update(_, labels)] = calls.as_slice() else {
            panic!("{calls:?}");
        };
        assert!(labels.contains(&Some("Cai dat".to_owned())), "{labels:?}");
    }

    #[test]
    fn a_replaced_window_gets_a_new_layer_and_the_old_one_is_dropped() {
        let fake = Fake::default();
        let ctx = context(&fake);
        assert!(sync(&ctx, popup(), 7, "Settings"));
        assert!(sync(&ctx, popup(), 8, "Settings"));
        assert_eq!(
            fake.calls(),
            vec![Call::Attach(7), Call::Detach(7), Call::Attach(8)]
        );
    }

    #[test]
    fn a_layer_the_os_side_dropped_is_attached_again() {
        let fake = Fake::default();
        let ctx = context(&fake);
        assert!(sync(&ctx, popup(), 7, "Settings"));
        fake.links.lock().clear(); // the window was destroyed and its layer dropped
        assert!(sync(&ctx, popup(), 7, "Settings"));
        assert_eq!(
            fake.calls(),
            vec![Call::Attach(7), Call::Detach(7), Call::Attach(7)]
        );
    }

    #[test]
    fn closing_the_popup_detaches_its_window_and_stops_updates() {
        let fake = Fake::default();
        let ctx = context(&fake);
        ctx.enable_accesskit();
        assert!(sync(&ctx, popup(), 7, "Settings"));
        detach(&ctx, popup());
        detach(&ctx, popup());
        assert_eq!(fake.calls(), vec![Call::Attach(7), Call::Detach(7)]);

        let _ = pass(&ctx, popup());
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn a_platform_without_a_layer_reports_it() {
        let fake = Fake {
            refuse: true,
            ..Fake::default()
        };
        let ctx = context(&fake);
        assert!(!sync(&ctx, popup(), 7, "Settings"));
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn sync_registers_the_plugin_when_it_is_missing() {
        let ctx = Context::default();
        assert!(ctx.plugin_opt::<PopupA11y>().is_none());
        let _ = sync(&ctx, popup(), 7, "Settings");
        assert!(ctx.plugin_opt::<PopupA11y>().is_some());
    }

    #[test]
    fn an_activation_request_turns_the_tree_on_in_the_next_frame_of_that_popup() {
        let fake = Fake::default();
        let ctx = context(&fake);
        assert!(sync(&ctx, popup(), 7, "Settings"));
        let _ = fake.calls();
        let (quiet, _) = pass(&ctx, popup());
        assert!(quiet.platform_output.accesskit_update.is_none());

        fake.link().request_activation();
        let _ = pass(&ctx, popup());

        let calls = fake.calls();
        assert!(
            matches!(calls.as_slice(), [Call::Update(7, _)]),
            "the tree is served in the same frame: {calls:?}"
        );
        // Served once: the flag is cleared.
        assert!(!fake.link().take_activation());
    }

    #[test]
    fn a_screen_reader_action_reaches_only_its_popup() {
        let fake = Fake::default();
        let ctx = context(&fake);
        assert!(sync(&ctx, popup(), 7, "Settings"));
        let request = ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: NodeId(42),
            data: None,
        };
        fake.link().push_action(request.clone());

        let (_, other) = pass(&ctx, ViewportId::ROOT);
        assert!(
            !other
                .iter()
                .any(|e| matches!(e, Event::AccessKitActionRequest(_))),
            "the main window does not get the popup's request"
        );

        let (_, own) = pass(&ctx, popup());
        assert!(
            own.iter()
                .any(|e| matches!(e, Event::AccessKitActionRequest(r) if *r == request)),
            "{own:?}"
        );
        let (_, again) = pass(&ctx, popup());
        assert!(
            !again
                .iter()
                .any(|e| matches!(e, Event::AccessKitActionRequest(_))),
            "delivered once"
        );
    }

    #[test]
    fn the_link_wakes_the_frame_for_activation_and_actions() {
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&woken);
        let link = A11yLink::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        link.request_activation();
        link.push_action(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: NodeId(1),
            data: None,
        });
        assert_eq!(woken.load(Ordering::SeqCst), 2);
        assert!(link.take_activation());
        assert_eq!(link.drain_actions().len(), 1);
    }

    #[test]
    fn a_pass_of_an_unknown_viewport_inside_the_root_pass_keeps_the_stack_straight() {
        // An immediate viewport runs inside its parent's pass: the outer output must still be
        // attributed to the outer viewport.
        let fake = Fake::default();
        let ctx = context(&fake);
        ctx.enable_accesskit();
        assert!(sync(&ctx, popup(), 7, "Settings"));
        let _ = fake.calls();

        let mut outer = ctx.run_pass(input_for(ViewportId::ROOT), |ctx| {
            let mut inner = ctx.run_pass(input_for(popup()), |_| {});
            inner.textures_delta.clear();
        });

        outer.textures_delta.clear();
        assert!(
            outer.platform_output.accesskit_update.is_some(),
            "the root update stays with the root"
        );
        assert!(
            matches!(fake.calls().as_slice(), [Call::Update(7, _)]),
            "only the popup's update was delivered"
        );
    }

    #[test]
    fn name_root_keeps_an_existing_name_and_skips_an_empty_title() {
        let root = NodeId(1);
        let make = |label: Option<&str>| {
            let mut node = Node::new(Role::Window);
            if let Some(label) = label {
                node.set_label(label);
            }
            TreeUpdate {
                nodes: vec![(root, node)],
                tree: Some(TreeInfo::new(root)),
                tree_id: TreeId::ROOT,
                focus: root,
            }
        };
        let label = |u: &TreeUpdate| u.nodes[0].1.label().map(str::to_owned);

        let mut named = make(Some("Own"));
        name_root(&mut named, "Title");
        assert_eq!(label(&named).as_deref(), Some("Own"));

        let mut empty = make(None);
        name_root(&mut empty, "");
        assert_eq!(label(&empty), None);

        let mut plain = make(None);
        name_root(&mut plain, "Title");
        assert_eq!(label(&plain).as_deref(), Some("Title"));
    }
}
