//! The Settings screen's tooltips: the box stands under the screen's root,
//! above the panel, and says what the row under the pointer, or the row the
//! keys selected, does.

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerInput;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

use super::tip_box::{Boxes, Fade, ShownBox, Spot, Words, area_of, spawn_box};
use super::{Source, uses_pointer};
use crate::dwell::Dwell;
use crate::help::{HelpBook, MissingHelp, Offered, RowHelp, RowId};
use crate::menu::{DisplayChoices, Menu, Tab};
use crate::placement::{Area, beside_row};
use crate::plugin::conditions::RowConditions;
use crate::plugin::hover::WidgetHover;
use crate::plugin::screen::{
    Screen, ScreenStyle, ScreenTexts, ShowReduceMotion, Target, settings_menu,
};
use crate::plugin::{Binding, Bindings, GameRows, GameTabs, ReduceMotion, Settings, menu_keys};

/// What the Settings screen's tooltips say, added by [`crate::SettingsPlugin`].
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

    pub(in crate::plugin) fn problems_of<A: Copy + Eq>(
        &self,
        menu: &Menu<A, Binding>,
    ) -> Vec<String> {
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

pub(in crate::plugin) fn offered_rows<A: Copy + Eq + Send + Sync + 'static>(
    world: &World,
) -> Vec<Offered> {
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
pub(in crate::plugin) struct ValueSide;

/// The open screen's tooltip.
#[derive(Default)]
pub(in crate::plugin) struct ScreenTooltip {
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

impl ScreenTooltip {
    fn hear_pointer(&mut self, input: &PointerInput) {
        if uses_pointer(&input.action) {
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
            shown.despawn(commands);
        }
    }
}

/// What a row says now.
fn row_words<A: Copy + Eq>(menu: &Menu<A, Binding>, helps: &HelpBook, row: usize) -> Option<Words> {
    let help = helps.get(&menu.row_id(row)?)?;
    let detail = menu.shown_choice_at(row).and_then(|(value, label)| {
        let text = help.about_choice(&value)?;
        Some(format!("{label}: {text}"))
    });
    Some(Words {
        about: help.about.clone(),
        detail,
    })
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
pub(in crate::plugin) struct Rows<'w, 's> {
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
        area_of(node, transform)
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
    let words = row_words(&screen.menu, &helps.0, index)?;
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
pub(in crate::plugin) fn any_row_described(helps: Res<RowHelps>) -> bool {
    !helps.0.is_empty()
}

/// Notes which input was used last. The input of the screen's first frame
/// opened it, and the keys of a frame that began with a key awaited were the
/// capture's.
pub(in crate::plugin) fn hear_input<A: Copy + Eq + Send + Sync + 'static>(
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
pub(in crate::plugin) fn show_box<A: Copy + Eq + Send + Sync + 'static>(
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
        let home = ChildOf(screen.root);
        let spawned = spawn_box(&mut commands, &style, &speaking.words, home);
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
    let fade = Fade::new(time.delta(), &reduce_motion);
    boxes.present(shown, &speaking.words, &spot, &style, fade);
}
