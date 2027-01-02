//! A tooltip for any UI node of the game: [`Tooltip`] says what the node does
//! and [`TooltipPlugin`] shows it, in the box the Settings screen's rows have.

use bevy::camera::Camera;
use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::system::SystemParam;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{
    PointerAction, PointerId, PointerInput, PointerLocation, PointerPressState,
};
use bevy::prelude::*;
use bevy::ui::{
    CalculatedClip, ComputedStackIndex, ComputedUiRenderTargetInfo, ComputedUiTargetCamera,
    UiGlobalTransform, UiSystems,
};
use bevy::window::CursorLeft;

use super::tip_box::{
    Boxes, Fade, ShownBox, Spot, TooltipBox, TooltipLine, Words, area_of, spawn_box,
};
use super::{Source, uses_pointer};
use crate::dwell::Dwell;
use crate::placement::{Area, beside_row};
use crate::plugin::screen::{ScreenStyle, SettingsScreen};
use crate::plugin::{ReduceMotion, menu_keys};

/// The `GlobalZIndex` of a node's box: over every layer of the stock crates
/// (the Settings screen is at 1000, dialogs at 950 by default) and over what a
/// game would give a layer of its own. A game that draws its cursor as a UI
/// node puts that above this.
pub const TOOLTIP_Z: i32 = 1_000_000;

/// What a UI node is and does. With [`TooltipPlugin`] added, a box says it once
/// the pointer has rested on the node, or the keys selected it (see
/// [`TooltipSelection`]), after [`ScreenStyle::tooltip_delay`].
///
/// A node without one has the box of the nearest node above it that has one.
/// A blank `about` shows no box, and so mutes what is above it. Change the text
/// at any time, for a rebound key or a value that moves: an open box follows in
/// the same frame when the change is made in `Update` or before.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Tooltip {
    /// What the node is and does.
    pub about: String,
    /// A second line: a key, a reason. Blank or `None` leaves it out.
    pub detail: Option<String>,
}

impl Tooltip {
    pub fn new(about: impl Into<String>) -> Self {
        Self {
            about: about.into(),
            detail: None,
        }
    }

    #[must_use]
    pub fn with_detail(self, detail: impl Into<String>) -> Self {
        Self {
            detail: Some(detail.into()),
            ..self
        }
    }

    /// Nothing for a blank text.
    fn words(&self) -> Option<Words> {
        let filled = |text: &str| (!text.trim().is_empty()).then(|| text.to_owned());
        Some(Words {
            about: filled(&self.about)?,
            detail: self.detail.as_deref().and_then(filled),
        })
    }
}

/// On a node whose children stand side by side, such as a row of buttons: the
/// box of a [`Tooltip`] on it or anywhere below it keeps clear of this whole
/// node, not only of the node it speaks for, so that it covers no neighbour. Of
/// several above one another the nearest counts. A [`Dialog`](crate::Dialog) has
/// it on the buttons below its rows, such as the answers, and on rows that lie
/// side by side.
///
/// For rows that leave room for a box below or above them and hold their buttons
/// whole: around a taller one the box runs out of the window, and a button that
/// sticks out of its row can be covered.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TooltipKeepsClear;

/// Switches the boxes of every [`Tooltip`] on and off; on by default. The
/// Settings screen's own boxes ignore it, so that a player can still read what
/// the switch does. The game stores the choice and writes it here.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooltipsEnabled(pub bool);

impl Default for TooltipsEnabled {
    fn default() -> Self {
        Self(true)
    }
}

/// The node the keys selected, or `None`: the game writes it, as the template
/// knows no game's focus. Its box, or that of the nearest node above it with a
/// [`Tooltip`], stands beside it until the pointer is used. The keys take over
/// again when another node is selected, or one of [`menu_keys`](crate::menu_keys)
/// is pressed while one is selected; writing the same node again does nothing,
/// nor does a node that a click or a hover selects.
///
/// The box does not know what covers a selected node: write `None` while a
/// dialog, a menu or a cutscene stands over it.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TooltipSelection(pub Option<Entity>);

/// Shows a box for every UI node with a [`Tooltip`]. The game adds it; the
/// Settings screen's own boxes do not need it, and while that screen is open
/// this shows none. It needs Bevy's UI, picking and input, as `DefaultPlugins`
/// gives them.
///
/// The look and the delay are [`ScreenStyle`]'s `tooltip_*`. A box is drawn by
/// the camera that draws its node, inside that camera's viewport.
///
/// ```no_run
/// use bevy::prelude::*;
/// use gt_settings::{Tooltip, TooltipPlugin};
///
/// fn spawn_save_button(mut commands: Commands) {
///     let tooltip = Tooltip::new("Saves the game.").with_detail("Key: F5");
///     let button = Node {
///         width: px(40),
///         height: px(40),
///         ..default()
///     };
///     commands.spawn((button, tooltip));
/// }
///
/// fn build(app: &mut App) {
///     app.add_plugins(TooltipPlugin)
///         .add_systems(Startup, spawn_save_button);
/// }
/// ```
pub struct TooltipPlugin;

impl Plugin for TooltipPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TooltipsEnabled>()
            .init_resource::<TooltipSelection>()
            .init_resource::<NodeTooltips>()
            // `SettingsPlugin` brings these two too, with the game's look and
            // the player's choice.
            .init_resource::<ScreenStyle>()
            .init_resource::<ReduceMotion>()
            // Also picking's and `UiPlugin`'s to add.
            .init_resource::<HoverMap>()
            .init_resource::<UiScale>()
            .add_message::<PointerInput>()
            .add_message::<CursorLeft>()
            .add_observer(drop_box_of_gone_node)
            // Before the layout, so that new words are drawn in their frame,
            // and before visibility, so that the box is seen in it. Each UI
            // set is named: Bevy chains them weakly, so being before the
            // first does not put a system before the rest.
            .add_systems(
                PostUpdate,
                (note_input, show_node_box)
                    .chain()
                    .before(UiSystems::Prepare)
                    .before(UiSystems::Propagate)
                    .before(UiSystems::Content)
                    .before(UiSystems::Layout)
                    .before(VisibilitySystems::VisibilityPropagate),
            );
    }
}

/// The one box for the game's nodes, and what led to it.
#[derive(Resource, Default)]
struct NodeTooltips {
    source: Source,
    /// The pointer used last.
    pointer: PointerId,
    /// Picking keeps a mouse that left the window over the node it left by.
    mouse_is_outside: bool,
    /// The selection as last seen.
    selected: Option<Entity>,
    dwell: Dwell<Entity>,
    shown: Option<NodeBox>,
}

/// The spawned box, the node it speaks for and the camera that draws both.
struct NodeBox {
    owner: Entity,
    camera: Entity,
    parts: ShownBox,
}

impl NodeBox {
    fn spawn(commands: &mut Commands, style: &ScreenStyle, speaker: &Speaker) -> Self {
        // A root of its own: nothing clips it and no layer covers it.
        let home = (GlobalZIndex(TOOLTIP_Z), UiTargetCamera(speaker.camera));
        Self {
            owner: speaker.owner,
            camera: speaker.camera,
            parts: spawn_box(commands, style, &speaker.words, home),
        }
    }
}

impl NodeTooltips {
    fn owner(&self) -> Option<Entity> {
        self.shown.as_ref().map(|shown| shown.owner)
    }

    fn hide(&mut self, commands: &mut Commands) {
        if let Some(shown) = self.shown.take() {
            shown.parts.despawn(commands);
        }
    }

    /// The keys' node, while they were used last and one is selected.
    fn keyed(&self) -> Option<Entity> {
        self.selected
            .filter(|_| matches!(self.source, Source::Keys))
    }

    /// The node that has something to say now, by the input used last.
    fn speaker(&self, nodes: &Nodes, pointers: &Pointers) -> Option<Speaker> {
        let owner = match self.keyed() {
            // Picking leaves out what a list clips; only the keys' node can be
            // out of sight.
            Some(node) => nodes
                .owner_of(node)
                .filter(|&owner| nodes.is_in_view(owner)),
            None if self.mouse_is_outside && self.pointer.is_mouse() => None,
            None => nodes.pointed(&pointers.hovered, self.pointer),
        };
        nodes.speaker(owner?)
    }

    /// What the box stands by: the keys' node, else the pointer.
    fn anchor(&self, speaker: &Speaker, pointers: &Pointers) -> Option<(f32, f32)> {
        match self.keyed() {
            Some(_) => Some(beside_row(speaker.area)),
            None => pointers
                .position(self.pointer, speaker.camera)
                .map(Into::into),
        }
    }
}

/// A node with something to say, and where it stands.
struct Speaker {
    owner: Entity,
    words: Words,
    area: Area,
    /// What its box may not cover: `area`, or the whole row it stands in.
    keep_clear: Area,
    camera: Entity,
    /// The size of the camera's viewport.
    window: (f32, f32),
}

/// Not the box itself, whose parts are written while these are read.
type NotTheBox = (Without<TooltipBox>, Without<TooltipLine>);

type Placed = (
    &'static ComputedNode,
    &'static UiGlobalTransform,
    &'static ComputedUiTargetCamera,
    &'static ComputedUiRenderTargetInfo,
    &'static ComputedStackIndex,
    Option<&'static CalculatedClip>,
);

/// The game's UI nodes, as far as a tooltip needs them. Places are those of the
/// last layout; what hides a node is read as it is now.
#[derive(SystemParam)]
struct Nodes<'w, 's> {
    tooltips: Query<'w, 's, &'static Tooltip>,
    kept_clear: Query<'w, 's, (), With<TooltipKeepsClear>>,
    parents: Query<'w, 's, &'static ChildOf>,
    layouts: Query<'w, 's, &'static Node, NotTheBox>,
    visibilities: Query<'w, 's, &'static Visibility, NotTheBox>,
    placed: Query<'w, 's, Placed>,
}

impl Nodes<'_, '_> {
    /// `node` and all above it, nearest first.
    fn upward(&self, node: Entity) -> impl Iterator<Item = Entity> + '_ {
        std::iter::once(node).chain(self.parents.iter_ancestors(node))
    }

    /// Whose tooltip `node` has: its own, or the nearest one above it.
    fn owner_of(&self, node: Entity) -> Option<Entity> {
        self.upward(node).find(|&node| self.tooltips.contains(node))
    }

    /// The owner for the topmost node under the pointer that has one.
    fn pointed(&self, hovered: &HoverMap, pointer: PointerId) -> Option<Entity> {
        hovered
            .get(&pointer)?
            .keys()
            .filter_map(|&hit| self.owner_of(hit))
            .max_by_key(|&owner| self.stack_index(owner))
    }

    fn stack_index(&self, node: Entity) -> Option<u32> {
        self.placed.get(node).ok().map(|(.., index, _)| index.0)
    }

    fn is_hidden(&self, node: Entity) -> bool {
        let undisplayed = self.upward(node).any(|node| {
            self.layouts
                .get(node)
                .is_ok_and(|layout| layout.display == Display::None)
        });
        // The nearest word on it wins: `Visible` shows under a hidden parent.
        let said = self
            .upward(node)
            .filter_map(|node| self.visibilities.get(node).ok())
            .find(|&&visibility| visibility != Visibility::Inherited);
        undisplayed || said == Some(&Visibility::Hidden)
    }

    /// Whether some of the node is in the window and its middle is not scrolled
    /// or cut away.
    fn is_in_view(&self, node: Entity) -> bool {
        let Ok((computed, transform, _, target, _, clip)) = self.placed.get(node) else {
            return false;
        };
        area_of(computed, transform)
            .is_some_and(|area| area.overlaps((0.0, 0.0), target.logical_size().into()))
            && clip.is_none_or(|clip| clip.contains_point(transform.translation))
    }

    /// The nearest node, from `owner` upward, that boxes keep clear of.
    fn area_kept_clear(&self, owner: Entity) -> Option<Area> {
        let row = self
            .upward(owner)
            .find(|&node| self.kept_clear.contains(node))?;
        let (node, transform, ..) = self.placed.get(row).ok()?;
        area_of(node, transform)
    }

    /// What `owner` says and where it stands: nothing while its text is blank,
    /// it is hidden or it has no size.
    fn speaker(&self, owner: Entity) -> Option<Speaker> {
        let words = self.tooltips.get(owner).ok()?.words()?;
        let (node, transform, camera, target, ..) = self.placed.get(owner).ok()?;
        if self.is_hidden(owner) {
            return None;
        }
        let area = area_of(node, transform)?;
        Some(Speaker {
            owner,
            words,
            area,
            keep_clear: self.area_kept_clear(owner).unwrap_or(area),
            camera: camera.get()?,
            window: target.logical_size().into(),
        })
    }
}

#[derive(SystemParam)]
struct Pointers<'w, 's> {
    hovered: Res<'w, HoverMap>,
    locations: Query<'w, 's, (&'static PointerId, &'static PointerLocation)>,
    presses: Query<'w, 's, &'static PointerPressState>,
    cameras: Query<'w, 's, &'static Camera>,
    ui_scale: Res<'w, UiScale>,
}

impl Pointers<'_, '_> {
    fn any_held(&self) -> bool {
        self.presses.iter().any(PointerPressState::is_any_pressed)
    }

    /// The pointer's place in the UI pixels of `camera`'s viewport.
    fn position(&self, pointer: PointerId, camera: Entity) -> Option<Vec2> {
        let (_, location) = self.locations.iter().find(|&(&id, _)| id == pointer)?;
        let corner = self.cameras.get(camera).ok()?.logical_viewport_rect()?.min;
        // `UiScale` scales the nodes but not the window's positions.
        Some((location.location()?.position - corner) / self.ui_scale.0)
    }
}

/// Notes which input was used last, as the Settings screen does: the pointer,
/// or the keys, which select another node or press a menu key on one. A node
/// selected in a frame of the pointer's was selected by it.
fn note_input(
    mut state: ResMut<NodeTooltips>,
    selection: Res<TooltipSelection>,
    keys: Res<ButtonInput<KeyCode>>,
    mut inputs: MessageReader<PointerInput>,
    mut departures: MessageReader<CursorLeft>,
) {
    let mut may_select = false;
    for input in inputs.read() {
        // A click selects when its button is let go.
        may_select |= matches!(input.action, PointerAction::Release(_));
        if !uses_pointer(&input.action) {
            continue;
        }
        may_select = true;
        state.source = Source::Pointer;
        state.pointer = input.pointer_id;
        state.mouse_is_outside &= !input.pointer_id.is_mouse();
    }
    // After the inputs: a mouse often moves in the frame it leaves in.
    if departures.read().count() > 0 {
        state.mouse_is_outside = true;
    }
    let another = std::mem::replace(&mut state.selected, selection.0) != selection.0;
    let selected_by_keys = (another && !may_select) || !menu_keys(&keys).is_empty();
    if selection.0.is_some() && selected_by_keys {
        state.source = Source::Keys;
    }
}

/// Shows, updates or removes the box of the node that speaks.
fn show_node_box(
    mut state: ResMut<NodeTooltips>,
    (enabled, style, reduce_motion, time): (
        Res<TooltipsEnabled>,
        Res<ScreenStyle>,
        Res<ReduceMotion>,
        Res<Time<Real>>,
    ),
    settings_screens: Query<(), With<SettingsScreen>>,
    nodes: Nodes,
    pointers: Pointers,
    mut boxes: Boxes,
    mut commands: Commands,
) {
    let state = &mut *state;
    // The Settings screen has a box of its own, never a second one beside it.
    let heard = enabled.0 && settings_screens.is_empty();
    let speaker = heard
        .then(|| state.speaker(&nodes, &pointers))
        .flatten()
        // A held button keeps the box that is open and opens no other.
        .filter(|speaker| state.owner() == Some(speaker.owner) || !pointers.any_held());
    let resting_on = speaker.as_ref().map(|speaker| speaker.owner);
    let due = state
        .dwell
        .rest(resting_on, time.delta(), style.tooltip_delay);
    let Some(speaker) = speaker.filter(|_| due) else {
        state.hide(&mut commands);
        return;
    };
    // A box on another camera, or one the game despawned, is made anew.
    let outdated = state
        .shown
        .as_ref()
        .is_some_and(|shown| shown.camera != speaker.camera || !boxes.stands(&shown.parts));
    if outdated {
        state.hide(&mut commands);
    }
    let anchor = state.anchor(&speaker, &pointers);
    let Some(shown) = &mut state.shown else {
        state.shown = Some(NodeBox::spawn(&mut commands, &style, &speaker));
        return;
    };
    // Without a delay the box passes from node to node.
    shown.owner = speaker.owner;
    let Some(anchor) = anchor else {
        return;
    };
    let spot = Spot {
        anchor,
        keep_clear: speaker.keep_clear,
        window: speaker.window,
    };
    let fade = Fade::new(time.delta(), &reduce_motion);
    boxes.present(&mut shown.parts, &speaker.words, &spot, &style, fade);
}

/// A node despawned, or without its tooltip, takes its box at once, whenever in
/// the frame that happens.
fn drop_box_of_gone_node(
    gone: On<Remove<Tooltip>>,
    mut state: ResMut<NodeTooltips>,
    mut commands: Commands,
) {
    if state.owner() == Some(gone.entity) {
        state.hide(&mut commands);
        state.dwell.restart();
    }
}

#[cfg(test)]
mod tests;
