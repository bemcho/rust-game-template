//! Hovering over the clickable nodes that have no cursor of their own: the
//! settings screen's tabs and arrows, a dialog's delete button, a game's own
//! buttons. A node that wears [`Hoverable`] is lit by the game's painter while
//! the pointer is over it ([`HoverItem`]), and says [`MenuMove::Hover`] once
//! when the pointer *moves* onto it.
//!
//! Rows and answers that a cursor lights use the same entry tracking for
//! `WidgetMoved`. Their cursor still determines the lit item and legacy tick.

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

use super::dialog::{Dialog, DialogCursor, DialogDelete, DialogStyle, top_dialog};
use super::{MenuMoved, SettingsOpen, WidgetMoved};
use crate::dialog::MenuMove;

/// A clickable node the pointer lights and ticks on. Its children may be what
/// the pointer is over (a label): the nearest ancestor with this counts.
///
/// The key says which item it is, and is the same whenever the item is drawn
/// again: a rebuilt menu under a resting pointer is the same item, not a new
/// one, and ticks nothing.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hoverable {
    /// The menu the item belongs to, so items of two menus never meet.
    pub owner: Entity,
    /// Which item of that menu.
    pub slot: u32,
    /// False: drawn as the others, but neither lit nor ticking, as while the
    /// settings screen waits for a key.
    pub live: bool,
}

impl Hoverable {
    /// A live item `slot` of `owner`.
    pub fn new(owner: Entity, slot: u32) -> Self {
        Self {
            owner,
            slot,
            live: true,
        }
    }
}

/// An item lit by the menu cursor. It shares hover entry tracking with
/// `Hoverable` while keeping the legacy hover observer and painter separate.
#[derive(Component)]
pub(super) struct CursorHover(pub Hoverable);

/// Which hoverable the pointer is over, and which one last ticked. A painter
/// compares a node's [`Hoverable`] with `under`.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct HoverItem {
    under: Option<Hoverable>,
    /// The item the pointer entered last, ticked or already there when it
    /// appeared. `None` while the pointer is over no hoverable.
    entered: Option<Hoverable>,
    widget_entered: Option<Hoverable>,
}

impl HoverItem {
    /// The hoverable under the pointer, if any.
    pub fn under(&self) -> Option<Hoverable> {
        self.under
    }

    /// Whether the pointer is over `item`.
    pub fn is_over(&self, item: Hoverable) -> bool {
        self.under == Some(item)
    }
}

/// The hover systems, in `Update`: a painter runs `.after(HoverSystems::Track)`.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HoverSystems {
    /// Reads what the pointer is over into [`HoverItem`].
    Track,
}

/// The hover tracking and its tick. The dialogs and the settings screen add it
/// themselves; a game that only has its own [`Hoverable`]s adds it too, once.
pub struct HoverPlugin;

impl Plugin for HoverPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<MenuMoved>()
            .add_message::<WidgetMoved>()
            .init_resource::<HoverMap>()
            .init_resource::<HoverItem>()
            .add_systems(Update, track_hover.in_set(HoverSystems::Track))
            .add_observer(tick_hover);
    }
}

/// Adds [`HoverPlugin`] unless it is in.
pub(super) fn ensure(app: &mut App) {
    if !app.is_plugin_added::<HoverPlugin>() {
        app.add_plugins(HoverPlugin);
    }
}

/// The hoverable at `entity` or the nearest ancestor that is one.
fn hoverable_at(
    entity: Entity,
    hoverables: &Query<&Hoverable>,
    parents: &Query<&ChildOf>,
) -> Option<Hoverable> {
    std::iter::once(entity)
        .chain(parents.iter_ancestors(entity))
        .find_map(|node| hoverables.get(node).ok().copied())
        .filter(|item| item.live)
}

#[derive(SystemParam)]
pub(super) struct WidgetHover<'w, 's> {
    buttons: Query<'w, 's, &'static Hoverable>,
    cursor_items: Query<'w, 's, &'static CursorHover>,
    parents: Query<'w, 's, &'static ChildOf>,
}

impl WidgetHover<'_, '_> {
    fn at(&self, entity: Entity) -> Option<(Entity, Hoverable)> {
        std::iter::once(entity)
            .chain(self.parents.iter_ancestors(entity))
            .find_map(|node| {
                let item = self
                    .buttons
                    .get(node)
                    .copied()
                    .or_else(|_| self.cursor_items.get(node).map(|item| item.0))
                    .ok()?;
                Some((node, item))
            })
            .filter(|(_, item)| item.live)
    }

    /// Only the nearest widget claims a move bubbling from its label. An
    /// arrow claims it before the surrounding cursor row can.
    pub(super) fn entered(&self, event: &On<PointerMove>, hover: &mut HoverItem) -> bool {
        self.at(event.original_event_target())
            .is_some_and(|(node, item)| {
                if node != event.entity || hover.widget_entered == Some(item) {
                    return false;
                }
                hover.widget_entered = Some(item);
                true
            })
    }
}

#[derive(SystemParam)]
struct DialogDeleteHover<'w, 's> {
    deletes: Query<'w, 's, &'static DialogDelete>,
    dialogs: Query<
        'w,
        's,
        (
            Entity,
            &'static Dialog,
            &'static DialogStyle,
            &'static DialogCursor,
        ),
    >,
    settings_open: Option<Res<'w, SettingsOpen>>,
}

impl DialogDeleteHover<'_, '_> {
    fn allows(&self, widget: Entity) -> bool {
        let Ok(delete) = self.deletes.get(widget) else {
            return true;
        };
        self.settings_open.is_none()
            && self
                .dialogs
                .get(delete.dialog)
                .is_ok_and(|(_, dialog, _, cursor)| {
                    cursor.asking().is_none()
                        && dialog
                            .rows
                            .get(cursor.lit())
                            .is_some_and(|row| row.delete.is_some())
                })
            && top_dialog(
                self.dialogs
                    .iter()
                    .map(|(root, _, style, _)| (root, style.z)),
            ) == Some(delete.dialog)
    }
}

/// Reads the hover map, which already says what the topmost pickable node is
/// (a layer over the item hides it). An item that appears under a resting
/// pointer is taken as entered without a tick: nothing ticks as a menu opens or
/// is drawn again.
fn track_hover(
    map: Res<HoverMap>,
    hoverables: Query<&Hoverable>,
    parents: Query<&ChildOf>,
    widgets: WidgetHover,
    mut item: ResMut<HoverItem>,
) {
    let hits = || map.values().flat_map(|hits| hits.keys().copied());
    let under = hits().find_map(|entity| hoverable_at(entity, &hoverables, &parents));
    let entered = under.and(item.entered.or(under));
    let widget_entered = hits().find_map(|entity| widgets.at(entity).map(|(_, item)| item));
    item.set_if_neq(HoverItem {
        under,
        entered,
        widget_entered,
    });
}

/// On moving, not on entering, as a dialog's rows do: a node drawn under a
/// resting pointer must not tick. Once per item: the pointer going on over the
/// same one says nothing.
fn tick_hover(
    event: On<PointerMove>,
    hoverables: Query<&Hoverable>,
    widgets: WidgetHover,
    mut item: ResMut<HoverItem>,
    mut moves: MessageWriter<MenuMoved>,
    mut widget_moves: MessageWriter<WidgetMoved>,
    dialog_delete: DialogDeleteHover,
) {
    let Ok(&hovered) = hoverables.get(event.entity) else {
        return;
    };
    if !hovered.live {
        return;
    }
    if item.entered != Some(hovered) {
        item.entered = Some(hovered);
        moves.write(MenuMoved {
            kind: MenuMove::Hover,
        });
    }
    if dialog_delete.allows(event.entity) && widgets.entered(&event, &mut item) {
        widget_moves.write(WidgetMoved {
            widget: event.entity,
            kind: MenuMove::Hover,
        });
    }
}

#[cfg(test)]
mod tests {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::Pointer;
    use bevy::picking::pointer::{Location, PointerId};

    use super::*;

    #[derive(Resource, Default)]
    struct Heard(Vec<MenuMove>);

    fn hear(mut heard: ResMut<Heard>, mut moves: MessageReader<MenuMoved>) {
        heard.0.extend(moves.read().map(|moved| moved.kind));
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<HoverMap>()
            .init_resource::<Heard>()
            .add_systems(Update, hear.after(HoverSystems::Track));
        app.add_plugins(HoverPlugin);
        app.update();
        app
    }

    fn item(app: &mut App, owner: Entity, slot: u32) -> Entity {
        app.world_mut().spawn(Hoverable::new(owner, slot)).id()
    }

    /// The hover map says the pointer is over `entity`.
    fn over(app: &mut App, entity: Option<Entity>) {
        let mut map = app.world_mut().resource_mut::<HoverMap>();
        map.clear();
        if let Some(entity) = entity {
            let hit = HitData::new(Entity::PLACEHOLDER, 0.0, None, None);
            map.entry(PointerId::Mouse).or_default().insert(entity, hit);
        }
    }

    /// The pointer moving over `entity`; no frame runs.
    fn moving(app: &mut App, entity: Entity) {
        let nowhere = NormalizedRenderTarget::None {
            width: 0,
            height: 0,
        };
        let location = Location {
            target: nowhere,
            position: Vec2::ZERO,
        };
        app.world_mut().trigger(PointerMove {
            entity,
            pointer: Pointer::new(PointerId::Mouse, location),
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            delta: Vec2::ONE,
        });
    }

    fn heard(app: &mut App) -> Vec<MenuMove> {
        std::mem::take(&mut app.world_mut().resource_mut::<Heard>().0)
    }

    #[test]
    fn moving_onto_an_item_ticks_once_and_going_on_over_it_says_nothing() {
        let mut app = app();
        let menu = app.world_mut().spawn_empty().id();
        let (one, two) = (item(&mut app, menu, 0), item(&mut app, menu, 1));
        over(&mut app, Some(one));
        moving(&mut app, one);
        moving(&mut app, one);
        app.update();
        assert_eq!(heard(&mut app), [MenuMove::Hover]);
        assert!(
            app.world()
                .resource::<HoverItem>()
                .is_over(Hoverable::new(menu, 0))
        );
        // The next item ticks again; back over the first one too.
        over(&mut app, Some(two));
        moving(&mut app, two);
        app.update();
        over(&mut app, Some(one));
        moving(&mut app, one);
        app.update();
        assert_eq!(heard(&mut app), [MenuMove::Hover, MenuMove::Hover]);
    }

    #[test]
    fn leaving_every_item_lets_the_next_entering_tick_again() {
        let mut app = app();
        let menu = app.world_mut().spawn_empty().id();
        let one = item(&mut app, menu, 0);
        over(&mut app, Some(one));
        moving(&mut app, one);
        app.update();
        heard(&mut app);
        over(&mut app, None);
        app.update();
        assert_eq!(app.world().resource::<HoverItem>().under(), None);
        over(&mut app, Some(one));
        moving(&mut app, one);
        app.update();
        assert_eq!(heard(&mut app), [MenuMove::Hover]);
    }

    #[test]
    fn an_item_drawn_under_a_resting_pointer_is_lit_and_ticks_nothing() {
        let mut app = app();
        let menu = app.world_mut().spawn_empty().id();
        let one = item(&mut app, menu, 0);
        over(&mut app, Some(one));
        app.update();
        assert!(heard(&mut app).is_empty());
        assert!(
            app.world()
                .resource::<HoverItem>()
                .is_over(Hoverable::new(menu, 0))
        );
        // The pointer then moving about on it is still the same item.
        moving(&mut app, one);
        app.update();
        assert!(heard(&mut app).is_empty());
    }

    #[test]
    fn a_menu_drawn_again_keeps_its_item_and_a_move_on_the_new_node_ticks_nothing() {
        let mut app = app();
        let menu = app.world_mut().spawn_empty().id();
        let old = item(&mut app, menu, 3);
        over(&mut app, Some(old));
        moving(&mut app, old);
        app.update();
        heard(&mut app);
        app.world_mut().despawn(old);
        let new = item(&mut app, menu, 3);
        over(&mut app, Some(new));
        app.update();
        moving(&mut app, new);
        app.update();
        assert!(heard(&mut app).is_empty(), "the same item, drawn again");
    }

    #[test]
    fn a_label_inside_an_item_counts_as_the_item() {
        let mut app = app();
        let menu = app.world_mut().spawn_empty().id();
        let button = item(&mut app, menu, 0);
        let label = app.world_mut().spawn(ChildOf(button)).id();
        over(&mut app, Some(label));
        app.update();
        assert!(
            app.world()
                .resource::<HoverItem>()
                .is_over(Hoverable::new(menu, 0))
        );
    }

    #[test]
    fn a_node_that_is_no_item_ticks_nothing_and_is_no_item() {
        let mut app = app();
        let plain = app.world_mut().spawn_empty().id();
        over(&mut app, Some(plain));
        moving(&mut app, plain);
        app.update();
        assert!(heard(&mut app).is_empty());
        assert_eq!(app.world().resource::<HoverItem>().under(), None);
    }
}
