//! The settings screen's tooltip: one box under the screen's root, above the
//! panel, saying what the row under the pointer, or the row the keys selected,
//! does.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{PointerAction, PointerInput};
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

use super::conditions::RowConditions;
use super::hover::WidgetHover;
use super::screen::{
    Screen, ScreenStyle, ScreenTexts, ShowReduceMotion, Target, settings_menu, text_font,
};
use super::{Binding, Bindings, GameRows, GameTabs, ReduceMotion, Settings, menu_keys};
use crate::dwell::Dwell;
use crate::help::{HelpBook, MissingHelp, Offered, RowHelp, RowId};
use crate::menu::{DisplayChoices, Menu, Tab};
use crate::placement::{Area, beside_row, place};

const FADE: Duration = Duration::from_millis(120);

/// What the Settings screen's tooltips say, added by [`super::SettingsPlugin`].
/// Describe rows in a startup system. A row without a description shows none.
#[derive(Resource, Default)]
pub struct RowHelps(HelpBook);

impl RowHelps {
    /// Describes one row.
    ///
    /// # Errors
    /// Refuses a blank text, a second description of a row, a choice given
    /// twice, choices for a row that has none (volumes, keys, the
    /// resolution), a mode or switch value that does not exist, and
    /// `RowId::Volume("master")`.
    ///
    /// An unknown row key or choice may only be known once every row is
    /// registered: [`Self::problems`] tells those, and the screen warns of
    /// each once when it opens.
    pub fn describe(&mut self, row: RowId, help: RowHelp) -> Result<(), String> {
        self.0.add(row, help)
    }

    /// One line for each description of a row or choice the screen does not
    /// offer. `A` is the plugin's action type.
    ///
    /// # Panics
    /// If the world has no `SettingsPlugin<A>`.
    pub fn problems<A: Copy + Eq + Send + Sync + 'static>(world: &World) -> Vec<String> {
        world
            .resource::<Self>()
            .0
            .problems(&offered_rows::<A>(world))
    }

    pub(super) fn problems_of<A: Copy + Eq>(&self, menu: &Menu<A, Binding>) -> Vec<String> {
        if self.0.is_empty() {
            return Vec::new();
        }
        self.0.problems(&menu.offered())
    }
}

/// Every setting the screen would offer on any tab that has no description,
/// and the undescribed choices of the Preset, Mode and game rows. It needs no
/// window: call it after the startup systems that register and describe rows.
///
/// Tabs a game fills itself ([`GameTabs`]) have no rows here: what they hold
/// is not listed.
///
/// # Panics
/// If the world has no `SettingsPlugin<A>`.
pub fn rows_without_help<A: Copy + Eq + Send + Sync + 'static>(world: &World) -> Vec<MissingHelp> {
    world
        .resource::<RowHelps>()
        .0
        .missing(&offered_rows::<A>(world))
}

pub(super) fn offered_rows<A: Copy + Eq + Send + Sync + 'static>(world: &World) -> Vec<Offered> {
    let reduce_motion_row = world.get_resource::<ShowReduceMotion>();
    settings_menu(
        world.resource::<Settings>(),
        world.resource::<Bindings<A>>(),
        (
            world.resource::<GameRows>(),
            world.resource::<RowConditions>(),
        ),
        world.resource::<GameTabs>().0.len(),
        reduce_motion_row.is_some_and(|row| row.0),
        DisplayChoices::default(),
        &ScreenTexts::default(),
    )
    .offered()
}

/// The part of a row that shows its value: the box never covers it.
#[derive(Component)]
pub(super) struct ValueSide;

#[derive(Component)]
pub(super) struct TooltipBox;

#[derive(Component)]
pub(super) struct TooltipLine;

/// Which input was used last: it decides which row speaks. Opening the screen
/// counts as the keys, so the selected row speaks until the pointer moves.
#[derive(Clone, Copy, Default)]
enum Source {
    Pointer,
    #[default]
    Keys,
}

/// The open screen's tooltip.
#[derive(Default)]
pub(super) struct Tooltip {
    /// False on the screen's first frame, whose input opened it.
    listening: bool,
    source: Source,
    /// Whether the last frame ended with a key awaited.
    capturing: bool,
    /// In the window's logical pixels.
    pointer: Vec2,
    scrolled: f32,
    dwell: Dwell<(Tab, usize)>,
    shown: Option<ShownBox>,
}

impl Tooltip {
    fn hear_pointer(&mut self, input: &PointerInput) {
        let used = match input.action {
            PointerAction::Move { delta } => delta != Vec2::ZERO,
            PointerAction::Press(_) | PointerAction::Scroll { .. } => true,
            PointerAction::Release(_) | PointerAction::Cancel => false,
        };
        if used {
            self.source = Source::Pointer;
            self.pointer = input.location.position;
        }
    }

    /// A list on the move starts the delay again.
    fn note_scroll(&mut self, scrolled: f32) {
        if self.scrolled != scrolled {
            self.scrolled = scrolled;
            self.dwell.restart();
        }
    }

    fn hide(&mut self, commands: &mut Commands) {
        if let Some(shown) = self.shown.take() {
            commands.entity(shown.frame).try_despawn();
        }
    }
}

/// The spawned box.
struct ShownBox {
    frame: Entity,
    about: Entity,
    choice: Entity,
    /// `None` until a layout has given it a size and it has been placed.
    visible_for: Option<Duration>,
}

/// What a row says now.
struct Words {
    about: String,
    choice: Option<String>,
}

impl Words {
    fn of<A: Copy + Eq>(menu: &Menu<A, Binding>, helps: &HelpBook, row: usize) -> Option<Self> {
        let help = helps.get(&menu.row_id(row)?)?;
        let choice = menu.shown_choice_at(row).and_then(|(value, label)| {
            let text = help.about_choice(&value)?;
            Some(format!("{label}: {text}"))
        });
        Some(Self {
            about: help.about.clone(),
            choice,
        })
    }
}

/// The row that has something to say now.
struct Speaking {
    key: (Tab, usize),
    words: Words,
    row: Area,
    value: Area,
}

/// Where the screen's rows are, and which one the pointer is over.
#[derive(SystemParam)]
pub(super) struct Rows<'w, 's> {
    map: Res<'w, HoverMap>,
    widgets: WidgetHover<'w, 's>,
    targets: Query<'w, 's, (Entity, &'static Target)>,
    nodes: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform)>,
    ui_scale: Res<'w, UiScale>,
    children: Query<'w, 's, &'static Children>,
    value_sides: Query<'w, 's, (), With<ValueSide>>,
    scrolls: Query<'w, 's, &'static ScrollPosition>,
}

impl Rows<'_, '_> {
    /// The row under a pointer; its arrows and Reset are part of it.
    fn pointed(&self) -> Option<usize> {
        let mut hits = self.map.values().flat_map(|hits| hits.keys().copied());
        let (widget, _) = hits.find_map(|hit| self.widgets.at(hit))?;
        let (_, target) = self.targets.get(widget).ok()?;
        target.row()
    }

    /// Where a node is, once it has been laid out.
    fn area(&self, entity: Entity) -> Option<Area> {
        let (node, transform) = self.nodes.get(entity).ok()?;
        let size = node.size() * node.inverse_scale_factor;
        let middle = transform.translation * node.inverse_scale_factor;
        (size != Vec2::ZERO).then(|| Area {
            left: middle.x - size.x / 2.0,
            top: middle.y - size.y / 2.0,
            right: middle.x + size.x / 2.0,
            bottom: middle.y + size.y / 2.0,
        })
    }

    fn row(&self, index: usize) -> Option<(Entity, Area)> {
        let mut targets = self.targets.iter();
        let (entity, _) = targets.find(|(_, target)| **target == Target::Row(index))?;
        Some((entity, self.area(entity)?))
    }

    /// The row from where its value's side begins.
    fn value_side(&self, row: Entity, area: Area) -> Area {
        let mut parts = self.children.iter_descendants(row);
        let value = parts.find(|&part| self.value_sides.contains(part));
        value
            .and_then(|value| self.area(value))
            .map_or(area, |value| Area {
                left: value.left,
                ..area
            })
    }

    fn is_in_view(&self, viewport: Option<(Tab, Entity)>, row: Area) -> bool {
        viewport.is_none_or(|(_, viewport)| {
            self.area(viewport)
                .is_some_and(|view| view.contains_middle_of(row))
        })
    }

    fn scrolled(&self, viewport: Option<(Tab, Entity)>) -> f32 {
        let scroll = viewport.and_then(|(_, viewport)| self.scrolls.get(viewport).ok());
        scroll.map_or(0.0, |scroll| scroll.y)
    }

    /// `UiScale` scales the nodes but not the window's positions.
    fn in_ui_pixels(&self, window_position: Vec2) -> Vec2 {
        window_position / self.ui_scale.0
    }
}

type FrameParts = (
    &'static mut Node,
    &'static mut BackgroundColor,
    &'static mut BorderColor,
    &'static mut Visibility,
    &'static ComputedNode,
);

type LineParts = (
    &'static mut Node,
    &'static mut Text,
    &'static mut TextFont,
    &'static mut TextColor,
);

/// The box and its two lines.
#[derive(SystemParam)]
pub(super) struct Boxes<'w, 's> {
    frames: Query<'w, 's, FrameParts, (With<TooltipBox>, Without<TooltipLine>)>,
    lines: Query<'w, 's, LineParts, (With<TooltipLine>, Without<TooltipBox>)>,
}

/// Where the box belongs this frame.
struct Spot {
    anchor: (f32, f32),
    keep_clear: Area,
    window: (f32, f32),
}

/// How solid the box and its words are.
struct Paint<'a> {
    style: &'a ScreenStyle,
    alpha: f32,
}

impl Paint<'_> {
    fn faded(&self, color: Color) -> Color {
        color.with_alpha(color.alpha() * self.alpha)
    }

    fn background(&self) -> BackgroundColor {
        let color = self.style.tooltip_background.unwrap_or(self.style.panel);
        BackgroundColor(self.faded(color))
    }

    fn border(&self) -> BorderColor {
        let color = self.style.tooltip_border.unwrap_or(self.style.panel_border);
        BorderColor::all(self.faded(color))
    }

    fn text(&self) -> TextColor {
        let color = self.style.tooltip_text.unwrap_or(self.style.text);
        TextColor(self.faded(color))
    }

    fn font(&self) -> TextFont {
        let size = self.style.tooltip_font_size.unwrap_or(self.style.font_size);
        text_font(self.style, None).with_font_size(size)
    }
}

/// The box before it has a place.
fn frame_node(style: &ScreenStyle) -> Node {
    let size = style.tooltip_font_size.unwrap_or(style.font_size);
    Node {
        position_type: PositionType::Absolute,
        left: px(0),
        top: px(0),
        // Fixed, so that where the box stands never changes how its words wrap.
        width: px(style.tooltip_width),
        max_width: percent(100),
        flex_direction: FlexDirection::Column,
        row_gap: px(size / 4.0),
        padding: UiRect::all(px(size / 2.0)),
        border: UiRect::all(px(style.panel_border_width)),
        border_radius: style.raised.radius.map_or_else(default, BorderRadius::all),
        ..default()
    }
}

fn line_node(words: Option<&str>) -> Node {
    Node {
        display: if words.is_some() {
            Display::Flex
        } else {
            Display::None
        },
        ..default()
    }
}

fn spawn_box(
    commands: &mut Commands,
    root: Entity,
    style: &ScreenStyle,
    words: &Words,
) -> ShownBox {
    // Unseen until it is placed.
    let paint = Paint { style, alpha: 0.0 };
    let frame = commands
        .spawn((
            TooltipBox,
            frame_node(style),
            paint.background(),
            paint.border(),
            Visibility::Hidden,
            Pickable::IGNORE,
            ChildOf(root),
        ))
        .id();
    let mut line = |words: Option<&str>| {
        commands
            .spawn((
                TooltipLine,
                line_node(words),
                Text::new(words.unwrap_or_default()),
                paint.font(),
                paint.text(),
                Pickable::IGNORE,
                ChildOf(frame),
            ))
            .id()
    };
    ShownBox {
        frame,
        about: line(Some(&words.about)),
        choice: line(words.choice.as_deref()),
        visible_for: None,
    }
}

/// The box's node at its spot, or `None` while it has no size to place.
fn placed(style: &ScreenStyle, computed: &ComputedNode, spot: &Spot) -> Option<Node> {
    let size = computed.size() * computed.inverse_scale_factor;
    if size == Vec2::ZERO {
        return None;
    }
    let (x, y) = place(spot.anchor, size.into(), spot.keep_clear, spot.window);
    let mut node = frame_node(style);
    node.left = px(x);
    // A box above the value is held by its foot, so new words grow it upward.
    if y + size.y <= spot.keep_clear.top {
        node.top = Val::Auto;
        node.bottom = px(spot.window.1 - y - size.y);
    } else {
        node.top = px(y);
    }
    Some(node)
}

/// How far a box `visible_for` this long has faded in over `fade`.
fn faded_in(visible_for: Option<Duration>, fade: Duration) -> f32 {
    if fade.is_zero() {
        return 1.0;
    }
    let since = visible_for.unwrap_or_default();
    (since.as_secs_f32() / fade.as_secs_f32()).min(1.0)
}

impl Boxes<'_, '_> {
    /// Moves the box to its spot and shows it; `step` is the frame's time.
    fn show_at(&mut self, shown: &mut ShownBox, style: &ScreenStyle, spot: &Spot, step: Duration) {
        let Ok((mut node, _, _, mut visibility, computed)) = self.frames.get_mut(shown.frame)
        else {
            return;
        };
        let Some(wanted) = placed(style, computed, spot) else {
            return;
        };
        node.set_if_neq(wanted);
        visibility.set_if_neq(Visibility::Inherited);
        shown.visible_for = Some(shown.visible_for.map_or(Duration::ZERO, |it| it + step));
    }

    fn paint(&mut self, shown: &ShownBox, words: &Words, paint: &Paint) {
        if let Ok((_, mut background, mut border, ..)) = self.frames.get_mut(shown.frame) {
            background.set_if_neq(paint.background());
            border.set_if_neq(paint.border());
        }
        let lines = [
            (shown.about, Some(words.about.as_str())),
            (shown.choice, words.choice.as_deref()),
        ];
        for (entity, words) in lines {
            let Ok((mut node, mut text, mut font, mut color)) = self.lines.get_mut(entity) else {
                continue;
            };
            node.set_if_neq(line_node(words));
            text.set_if_neq(Text::new(words.unwrap_or_default()));
            font.set_if_neq(paint.font());
            color.set_if_neq(paint.text());
        }
    }
}

/// The row that speaks: none while a key is awaited, under another layer, for
/// a row without a description, or for the keys' row scrolled out of sight.
fn speaking<A: Copy + Eq + Send + Sync + 'static>(
    screen: &Screen<A>,
    rows: &Rows,
    helps: &RowHelps,
) -> Option<Speaking> {
    if screen.capture.is_some() || !screen.has_keys {
        return None;
    }
    let source = screen.tooltip.source;
    let index = match source {
        Source::Pointer => rows.pointed()?,
        Source::Keys => screen.menu.selected(),
    };
    let words = Words::of(&screen.menu, &helps.0, index)?;
    let (entity, row) = rows.row(index)?;
    // Picking leaves out what the list clips; only the keys' row can be unseen.
    if matches!(source, Source::Keys) && !rows.is_in_view(screen.viewport, row) {
        return None;
    }
    Some(Speaking {
        key: (screen.menu.tab(), index),
        words,
        row,
        value: rows.value_side(entity, row),
    })
}

/// Whether there is anything for [`hear_input`] and [`show_box`] to do.
pub(super) fn any_row_described(helps: Res<RowHelps>) -> bool {
    !helps.0.is_empty()
}

/// Notes which input was used last. The input of the screen's first frame
/// opened it, and the keys of a frame that began with a key awaited were the
/// capture's.
pub(super) fn hear_input<A: Copy + Eq + Send + Sync + 'static>(
    screen: Option<ResMut<Screen<A>>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut pointer: MessageReader<PointerInput>,
) {
    let Some(mut screen) = screen else {
        pointer.clear();
        return;
    };
    let screen = &mut *screen;
    let began_in_capture =
        std::mem::replace(&mut screen.tooltip.capturing, screen.capture.is_some());
    if !std::mem::replace(&mut screen.tooltip.listening, true) {
        pointer.clear();
        return;
    }
    for input in pointer.read() {
        screen.tooltip.hear_pointer(input);
    }
    if screen.has_keys && !began_in_capture && !menu_keys(&keys).is_empty() {
        screen.tooltip.source = Source::Keys;
    }
}

/// Shows, updates or removes the box of the row that speaks. It runs before the
/// screen redraws, while the rows picking saw still stand.
pub(super) fn show_box<A: Copy + Eq + Send + Sync + 'static>(
    screen: Option<ResMut<Screen<A>>>,
    (helps, style, reduce_motion, time): (
        Res<RowHelps>,
        Res<ScreenStyle>,
        Res<ReduceMotion>,
        Res<Time<Real>>,
    ),
    rows: Rows,
    mut boxes: Boxes,
    mut commands: Commands,
) {
    let Some(mut screen) = screen else {
        return;
    };
    let screen = &mut *screen;
    screen.tooltip.note_scroll(rows.scrolled(screen.viewport));
    let speaking = speaking(screen, &rows, &helps);
    let key = speaking.as_ref().map(|speaking| speaking.key);
    let due = screen
        .tooltip
        .dwell
        .rest(key, time.delta(), style.tooltip_delay);
    let Some(speaking) = speaking.filter(|_| due) else {
        screen.tooltip.hide(&mut commands);
        return;
    };
    let Some(shown) = &mut screen.tooltip.shown else {
        let spawned = spawn_box(&mut commands, screen.root, &style, &speaking.words);
        screen.tooltip.shown = Some(spawned);
        return;
    };
    let Some(window) = rows.area(screen.root) else {
        return;
    };
    let spot = Spot {
        anchor: match screen.tooltip.source {
            Source::Keys => beside_row(speaking.row),
            Source::Pointer => rows.in_ui_pixels(screen.tooltip.pointer).into(),
        },
        keep_clear: speaking.value,
        window: (window.right, window.bottom),
    };
    boxes.show_at(shown, &style, &spot, time.delta());
    let fade = if reduce_motion.on() {
        Duration::ZERO
    } else {
        FADE
    };
    let paint = Paint {
        style: &style,
        alpha: faded_in(shown.visible_for, fade),
    };
    boxes.paint(shown, &speaking.words, &paint);
}
