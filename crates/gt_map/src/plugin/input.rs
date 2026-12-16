//! The pointer over the maps: who owns it, the minimap's clicks and drags, and
//! the full map's wheel, pan and clicks. [`MapHit`] says how the map under the
//! mouse is found.

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::full::{FullMapOpen, map_closed};
use super::layers::Panel;
use super::{FullMapView, MapConfig, MapHit};
use crate::area::MapArea;
use crate::pointer::{Gesture, Hold, MapPanel, owner};
use crate::view::MapView;

/// A click or drag on a map. What it means is the game's.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct MapClicked {
    /// The world point, as (x, z).
    pub at: Vec2,
    /// The mouse button.
    pub button: MouseButton,
    /// The map it was on.
    pub panel: MapPanel,
    /// Whether this follows a press on the minimap that is still held.
    pub drag: bool,
}

/// Who owns the pointer this frame.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct MapPointer {
    /// The map under the pointer, or holding a press that began on it; `None`
    /// leaves the pointer to the game.
    pub panel: Option<MapPanel>,
    /// The world point (x, z) under the pointer while it is over that map.
    pub at: Option<Vec2>,
}

/// Runs while no full map is open and the pointer is not a map's.
pub fn pointer_off_map() -> impl SystemCondition<()> {
    map_closed().and_then(|pointer: Res<MapPointer>| pointer.panel.is_none())
}

/// The panels under the mouse.
#[derive(SystemParam)]
pub(super) struct UnderMouse<'w, 's> {
    config: Res<'w, MapConfig>,
    hover: Res<'w, HoverMap>,
    panels: Query<'w, 's, (Entity, &'static Panel, &'static ChildOf)>,
    holders: Query<
        'w,
        's,
        (
            &'static RelativeCursorPosition,
            &'static InheritedVisibility,
        ),
    >,
}

impl UnderMouse<'_, '_> {
    /// Where the mouse is on a view's panel, as a frame share. The full map's is
    /// asked for only while it is open.
    fn frame(&self, view: MapPanel) -> Option<[f32; 2]> {
        let mut panels = self.panels.iter().filter(|(_, panel, _)| panel.0 == view);
        panels.find_map(|(entity, _, holder)| {
            // From the middle, -0.5 to 0.5 across.
            let from_middle = match self.config.0.hit {
                MapHit::Picking => self.picked(entity),
                MapHit::Bounds => self.within(view, holder.parent()),
            };
            let share = from_middle? + 0.5;
            share.is_finite().then(|| share.to_array())
        })
    }

    /// Where picking finds the mouse on a panel.
    fn picked(&self, panel: Entity) -> Option<Vec2> {
        let hit = self.hover.get(&PointerId::Mouse)?.get(&panel)?;
        Some(hit.position?.truncate())
    }

    /// Where the mouse is in the rectangle of the node that holds a panel. Bevy
    /// leaves a hidden node's value as it was, so a minimap's counts only while
    /// it is shown.
    fn within(&self, view: MapPanel, holder: Entity) -> Option<Vec2> {
        let (cursor, visibility) = self.holders.get(holder).ok()?;
        let shown = view == MapPanel::Full || visibility.get();
        cursor.normalized.filter(|_| shown && cursor.cursor_over)
    }
}

fn world_at(area: &MapArea, view: MapView, frame: [f32; 2]) -> Vec2 {
    Vec2::from_array(area.to_world(view.to_map(frame)))
}

/// Choose one new gesture deterministically, preferring the left button.
fn new_button(buttons: &ButtonInput<MouseButton>) -> Option<MouseButton> {
    buttons
        .get_just_pressed()
        .copied()
        .min_by_key(|button| match button {
            MouseButton::Left => (0, 0),
            MouseButton::Right => (1, 0),
            MouseButton::Middle => (2, 0),
            MouseButton::Back => (3, 0),
            MouseButton::Forward => (4, 0),
            MouseButton::Other(number) => (5, *number),
        })
}

/// A button held last update ended its press while map input was skipped.
/// The map relies on release edges from `ButtonInput`, so games must clear or
/// reset mouse buttons only after `MapSystems::Input`.
fn missed_release(buttons: &ButtonInput<MouseButton>, button: MouseButton) -> bool {
    !buttons.just_released(button) && (!buttons.pressed(button) || buttons.just_pressed(button))
}

/// The wheel zooms the full map, a drag with its pan button pans it, and a
/// press released without a drag is a click.
pub(super) fn drive_full_map(
    mut followed: Local<Option<(MouseButton, Gesture)>>,
    open: Option<Res<FullMapOpen>>,
    under: UnderMouse,
    buttons: Res<ButtonInput<MouseButton>>,
    (scroll, pixels_per_line): (Res<AccumulatedMouseScroll>, Res<MouseScrollPixelsPerLine>),
    mut view: ResMut<FullMapView>,
    (config, mut clicks): (Res<MapConfig>, MessageWriter<MapClicked>),
) {
    if open.is_none() {
        *followed = None;
        return;
    }
    let at = under.frame(MapPanel::Full);
    let lines = scroll.to_lines(&pixels_per_line).delta.y;
    if let Some(at) = at
        && lines != 0.0
    {
        let zoomed = view.0.zoomed(lines, at, config.0.zoom_max);
        view.set_if_neq(FullMapView(zoomed));
    }
    if let Some((button, _)) = *followed
        && missed_release(&buttons, button)
    {
        *followed = None;
    }
    if followed.is_none()
        && let Some(at) = at
        && let Some(button) = new_button(&buttons)
    {
        let world = world_at(&config.0.area, view.0, at).to_array();
        *followed = Some((button, Gesture::press(at, world)));
    }
    let Some((button, mut gesture)) = followed.take() else {
        return;
    };
    if at.is_none() {
        gesture.leave_panel();
    }
    if let Some(delta) = at.and_then(|at| gesture.moved(at))
        && config.0.full.drag_pan == Some(button)
    {
        let panned = view.0.panned(delta);
        view.set_if_neq(FullMapView(panned));
    }
    if buttons.pressed(button) {
        *followed = Some((button, gesture));
    } else if buttons.just_released(button)
        && at.is_some()
        && let Some(press) = gesture.release()
    {
        clicks.write(MapClicked {
            at: Vec2::from_array(press),
            button,
            panel: MapPanel::Full,
            drag: false,
        });
    }
}

/// Fills [`MapPointer`]. The open full map is the only one that counts.
pub(super) fn track_pointer(
    mut hold: Local<Hold>,
    open: Option<Res<FullMapOpen>>,
    under: UnderMouse,
    buttons: Res<ButtonInput<MouseButton>>,
    full_view: Res<FullMapView>,
    config: Res<MapConfig>,
    mut pointer: ResMut<MapPointer>,
) {
    let (shown, view) = match open {
        Some(_) => (MapPanel::Full, full_view.0),
        None => (MapPanel::Minimap, MapView::default()),
    };
    let at = under.frame(shown);
    let pressed = buttons.get_pressed().next().is_some();
    let just_pressed = buttons.get_just_pressed().next().is_some();
    // The owner remembers no button, so any release may belong to it.
    if buttons.get_just_released().next().is_none()
        && buttons
            .get_pressed()
            .all(|&button| buttons.just_pressed(button))
    {
        *hold = Hold::Free;
    }
    let (next, panel) = owner(*hold, at.map(|_| shown), pressed, just_pressed);
    *hold = next;
    let at = at.filter(|_| panel == Some(shown));
    let at = at.map(|at| world_at(&config.0.area, view, at));
    pointer.set_if_neq(MapPointer { panel, at });
}

/// The minimap answers on the press, and again as the held pointer moves.
pub(super) fn click_minimap(
    // The active button on the minimap, and the point sent last.
    mut dragging: Local<Option<(MouseButton, Vec2)>>,
    open: Option<Res<FullMapOpen>>,
    pointer: Res<MapPointer>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut clicks: MessageWriter<MapClicked>,
) {
    if open.is_some() {
        *dragging = None;
        return;
    }
    // With the full map closed, a point means the minimap has the pointer.
    let mut send = |at, button, drag| {
        clicks.write(MapClicked {
            at,
            button,
            panel: MapPanel::Minimap,
            drag,
        });
    };
    if let Some((button, _)) = *dragging
        && missed_release(&buttons, button)
    {
        *dragging = None;
    }
    if dragging.is_none()
        && let Some(at) = pointer.at
        && let Some(button) = new_button(&buttons)
    {
        send(at, button, false);
        *dragging = Some((button, at));
    }
    let Some((button, sent)) = *dragging else {
        return;
    };
    if !buttons.pressed(button) {
        *dragging = None;
    } else if let Some(at) = pointer.at
        && at != sent
    {
        send(at, button, true);
        *dragging = Some((button, at));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::entity::EntityHashMap;
    use bevy::picking::backend::HitData;
    use bevy::picking::hover::HoverMap;
    use bevy::picking::pointer::PointerId;
    use bevy::time::TimeUpdateStrategy;

    use super::super::full::{CloseFullMap, FullMapOpen, OpenFullMap};
    use super::super::layers::{Panel, Sheet};
    use super::super::{FullMap, FullMapFrame, KeySlide, MapPlugin, MapSystems, Minimap, headless};
    use super::*;
    use crate::area::MapArea;

    /// A 4096 m map with a minimap, one update in.
    fn app() -> App {
        app_with(MapPlugin::new(MapArea::centred(4096.0)))
    }

    fn app_with(plugin: MapPlugin) -> App {
        let mut app = headless(plugin);
        app.world_mut().spawn((Minimap, Node::default()));
        app.update();
        app
    }

    fn open(app: &mut App) {
        app.world_mut().write_message(OpenFullMap);
        app.update();
    }

    fn panel(app: &mut App, view: MapPanel) -> Entity {
        let mut panels = app.world_mut().query::<(Entity, &Panel)>();
        let mut found = panels.iter(app.world()).filter(|(_, p)| p.0 == view);
        found.next().unwrap().0
    }

    /// What picking would report with the mouse over `entity` at the frame
    /// share `at`.
    fn hover(app: &mut App, entity: Entity, at: [f32; 2]) {
        let position = (Vec2::from_array(at) - 0.5).extend(0.0);
        let hit = HitData::new(Entity::PLACEHOLDER, 0.0, Some(position), None);
        let hits = EntityHashMap::from_iter([(entity, hit)]);
        let mut map = app.world_mut().resource_mut::<HoverMap>();
        map.insert(PointerId::Mouse, hits);
    }

    /// Moves the mouse over a view's panel, or off it.
    fn point(app: &mut App, view: MapPanel, at: Option<[f32; 2]>) {
        app.world_mut().resource_mut::<HoverMap>().clear();
        if let Some(at) = at {
            let entity = panel(app, view);
            hover(app, entity, at);
        }
    }

    fn buttons(app: &mut App) -> Mut<'_, ButtonInput<MouseButton>> {
        app.world_mut().resource_mut()
    }

    /// One frame, then what `InputPlugin` would clear before the next.
    fn frame(app: &mut App) {
        app.update();
        buttons(app).clear();
    }

    fn press(app: &mut App, button: MouseButton) {
        buttons(app).press(button);
        frame(app);
    }

    fn release(app: &mut App, button: MouseButton) {
        buttons(app).release(button);
        frame(app);
    }

    fn click_in_one_frame(app: &mut App, button: MouseButton) {
        buttons(app).press(button);
        release(app, button);
    }

    fn scroll(app: &mut App, lines: f32) {
        app.world_mut()
            .resource_mut::<AccumulatedMouseScroll>()
            .delta
            .y = lines;
        app.update();
        app.world_mut()
            .resource_mut::<AccumulatedMouseScroll>()
            .delta
            .y = 0.0;
    }

    fn clicks(app: &mut App) -> Vec<MapClicked> {
        let mut messages = app.world_mut().resource_mut::<Messages<MapClicked>>();
        messages.drain().collect()
    }

    fn pointer(app: &App) -> MapPointer {
        *app.world().resource::<MapPointer>()
    }

    fn at(app: &App) -> Vec2 {
        pointer(app).at.unwrap()
    }

    /// The full sheet's left, top and width, in percent of its panel.
    fn sheet(app: &mut App) -> [f32; 3] {
        let mut sheets = app.world_mut().query_filtered::<&Node, With<Sheet>>();
        let node = sheets.single(app.world()).unwrap();
        [node.left, node.top, node.width].map(|value| match value {
            Val::Percent(percent) => percent,
            // `Val` holds every zero equal, so `set_if_neq` may keep this one.
            zero if zero == Val::ZERO => 0.0,
            other => panic!("not a percentage: {other:?}"),
        })
    }

    fn assert_sheet(app: &mut App, expected: [f32; 3]) {
        let got = sheet(app);
        let close = got.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(close, "the sheet is at {got:?}, not {expected:?}");
    }

    fn click(x: f32, z: f32, button: MouseButton, panel: MapPanel) -> MapClicked {
        MapClicked {
            at: Vec2::new(x, z),
            button,
            panel,
            drag: false,
        }
    }

    #[derive(Resource, Default)]
    struct GameRuns(usize);

    fn count(mut runs: ResMut<GameRuns>) {
        runs.0 += 1;
    }

    /// A system of the game's, held by `pointer_off_map`.
    fn add_game_input(app: &mut App) {
        app.init_resource::<GameRuns>()
            .add_systems(Update, count.run_if(pointer_off_map()));
    }

    /// Whether the game's input ran in one more frame.
    fn game_runs(app: &mut App) -> bool {
        let before = app.world().resource::<GameRuns>().0;
        frame(app);
        app.world().resource::<GameRuns>().0 > before
    }

    #[test]
    fn a_press_on_the_minimap_sends_the_world_point() {
        use MouseButton::{Left, Right};
        let mut app = app();
        for (share, button, [x, z]) in [
            ([0.5, 0.5], Left, [0.0, 0.0]),
            ([0.0, 0.0], Left, [-2048.0, -2048.0]),
            ([0.75, 0.25], Right, [1024.0, -1024.0]),
        ] {
            point(&mut app, MapPanel::Minimap, Some(share));
            press(&mut app, button);
            assert_eq!(clicks(&mut app), [click(x, z, button, MapPanel::Minimap)]);
            release(&mut app, button);
            assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());
        }
    }

    #[test]
    fn holding_and_moving_on_the_minimap_sends_drags() {
        let mut app = app();
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Left);
        assert_eq!(clicks(&mut app).len(), 1);
        frame(&mut app);
        assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());

        point(&mut app, MapPanel::Minimap, Some([0.6, 0.5]));
        frame(&mut app);
        let sent = clicks(&mut app);
        assert_eq!(sent.len(), 1);
        assert!(sent[0].drag);
        assert!(sent[0].at.abs_diff_eq(Vec2::new(409.6, 0.0), 1e-2));

        point(&mut app, MapPanel::Minimap, None);
        frame(&mut app);
        assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());
        assert_eq!(pointer(&app).panel, Some(MapPanel::Minimap));
        assert_eq!(pointer(&app).at, None);

        // The release's frame is still the map's.
        release(&mut app, MouseButton::Left);
        frame(&mut app);
        assert_eq!(pointer(&app).panel, None);
        assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());
    }

    #[test]
    fn a_click_within_one_frame() {
        let mut app = app();
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        click_in_one_frame(&mut app, MouseButton::Left);
        let on_minimap = click(0.0, 0.0, MouseButton::Left, MapPanel::Minimap);
        assert_eq!(clicks(&mut app), [on_minimap]);

        open(&mut app);
        point(&mut app, MapPanel::Full, Some([0.5, 0.5]));
        click_in_one_frame(&mut app, MouseButton::Left);
        let on_full = click(0.0, 0.0, MouseButton::Left, MapPanel::Full);
        assert_eq!(clicks(&mut app), [on_full]);
    }

    #[test]
    fn the_pointer_over_the_minimap_holds_the_game() {
        let mut app = app();
        add_game_input(&mut app);
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        assert!(!game_runs(&mut app));
        point(&mut app, MapPanel::Minimap, None);
        assert!(game_runs(&mut app));
    }

    /// Picking leaves a hidden node, or one covered by another, out of the
    /// hover map.
    #[test]
    fn a_hidden_minimap_never_holds_the_pointer() {
        let mut app = app();
        add_game_input(&mut app);
        let other = app.world_mut().spawn(Node::default()).id();
        hover(&mut app, other, [0.5, 0.5]);
        assert!(game_runs(&mut app));
        assert_eq!(pointer(&app), MapPointer::default());
        press(&mut app, MouseButton::Left);
        assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());
    }

    #[test]
    fn a_press_that_began_off_the_map_stays_the_games() {
        let mut app = app();
        add_game_input(&mut app);
        press(&mut app, MouseButton::Left);
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        assert!(game_runs(&mut app));
        assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());
        release(&mut app, MouseButton::Left);
        assert!(!game_runs(&mut app));
    }

    #[test]
    fn a_new_press_does_not_take_the_release_frame_from_the_pointer_owner() {
        let centre = Some([0.5, 0.5]);
        for (start, end, owner) in [
            (None, centre, None),
            (centre, None, Some(MapPanel::Minimap)),
        ] {
            let mut app = app();
            point(&mut app, MapPanel::Minimap, start);
            press(&mut app, MouseButton::Left);
            point(&mut app, MapPanel::Minimap, end);
            frame(&mut app);
            assert_eq!(pointer(&app).panel, owner);

            buttons(&mut app).release(MouseButton::Left);
            buttons(&mut app).press(MouseButton::Right);
            frame(&mut app);
            assert_eq!(pointer(&app).panel, owner);
        }
    }

    #[test]
    fn a_minimap_drag_ends_when_the_full_map_opens() {
        let mut app = app();
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Left);
        open(&mut app);
        frame(&mut app);
        app.world_mut().write_message(CloseFullMap);
        frame(&mut app);
        clicks(&mut app);
        point(&mut app, MapPanel::Minimap, Some([0.6, 0.5]));
        frame(&mut app);
        assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());
    }

    #[test]
    fn the_wheel_zooms_the_full_map_around_the_pointer() {
        let mut app = app();
        open(&mut app);
        point(&mut app, MapPanel::Full, Some([0.25, 0.25]));
        app.update();
        let under = Vec2::new(-1024.0, -1024.0);
        assert_eq!(at(&app), under);

        scroll(&mut app, 1.0);
        assert!((sheet(&mut app)[2] - 130.0).abs() < 1e-3);
        assert!(at(&app).abs_diff_eq(under, 1e-1));
        scroll(&mut app, 50.0);
        assert!((sheet(&mut app)[2] - 400.0).abs() < 1e-3);
        scroll(&mut app, -50.0);
        assert_sheet(&mut app, [0.0, 0.0, 100.0]);
    }

    #[test]
    fn a_left_drag_pans_and_a_short_press_clicks() {
        let mut app = app();
        open(&mut app);
        app.world_mut().resource_mut::<FullMapView>().0 = MapView {
            zoom: 2.0,
            centre: [0.5, 0.5],
            ..MapView::default()
        };
        app.update();
        assert_sheet(&mut app, [-50.0, -50.0, 200.0]);

        point(&mut app, MapPanel::Full, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Left);
        point(&mut app, MapPanel::Full, Some([0.502, 0.5]));
        frame(&mut app);
        assert_sheet(&mut app, [-50.0, -50.0, 200.0]);
        point(&mut app, MapPanel::Full, Some([0.6, 0.5]));
        frame(&mut app);
        assert_sheet(&mut app, [-40.0, -50.0, 200.0]);
        release(&mut app, MouseButton::Left);
        assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());

        point(&mut app, MapPanel::Full, Some([0.3, 0.3]));
        press(&mut app, MouseButton::Right);
        assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());
        release(&mut app, MouseButton::Right);
        let sent = clicks(&mut app);
        assert_eq!(sent.len(), 1);
        assert_eq!(
            (sent[0].button, sent[0].panel, sent[0].drag),
            (MouseButton::Right, MapPanel::Full, false)
        );
        // Frame 0.3 of a view at zoom 2 centred on (0.45, 0.5).
        assert!(sent[0].at.abs_diff_eq(Vec2::new(-614.4, -409.6), 1e-2));
        assert_sheet(&mut app, [-40.0, -50.0, 200.0]);
    }

    /// The full map open at zoom 2, with `button` as its pan button.
    fn zoomed_with_pan(button: Option<MouseButton>) -> App {
        let mut app = app_with(MapPlugin {
            full: FullMap {
                drag_pan: button,
                ..FullMap::default()
            },
            ..MapPlugin::new(MapArea::centred(4096.0))
        });
        open(&mut app);
        app.world_mut().resource_mut::<FullMapView>().0.zoom = 2.0;
        app.update();
        assert_sheet(&mut app, [-50.0, -50.0, 200.0]);
        app
    }

    /// A drag across the full map with `button`, from its middle.
    fn drag(app: &mut App, button: MouseButton) {
        point(app, MapPanel::Full, Some([0.5, 0.5]));
        press(app, button);
        point(app, MapPanel::Full, Some([0.6, 0.5]));
        frame(app);
        release(app, button);
    }

    #[test]
    fn without_drag_pan_a_left_drag_leaves_the_view() {
        let mut app = zoomed_with_pan(None);
        drag(&mut app, MouseButton::Left);
        assert_sheet(&mut app, [-50.0, -50.0, 200.0]);
        assert!(clicks(&mut app).is_empty(), "a drag is still no click");
        click_in_one_frame(&mut app, MouseButton::Right);
        assert_eq!(clicks(&mut app).len(), 1);
    }

    #[test]
    fn another_drag_pan_button_pans() {
        let mut app = zoomed_with_pan(Some(MouseButton::Right));
        drag(&mut app, MouseButton::Left);
        assert_sheet(&mut app, [-50.0, -50.0, 200.0]);
        drag(&mut app, MouseButton::Right);
        assert_sheet(&mut app, [-40.0, -50.0, 200.0]);
    }

    #[test]
    fn holding_the_slide_set_holds_only_the_keys() {
        let mut app = app_with(MapPlugin {
            full: FullMap {
                slide: Some(KeySlide::arrows()),
                ..FullMap::default()
            },
            ..MapPlugin::new(MapArea::centred(4096.0))
        });
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )))
        .configure_sets(PostUpdate, MapSystems::Slide.run_if(|| false));
        open(&mut app);
        app.world_mut().resource_mut::<FullMapView>().0.zoom = 2.0;
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::ArrowRight);
        app.update();
        app.update();
        assert_sheet(&mut app, [-50.0, -50.0, 200.0]);
        point(&mut app, MapPanel::Full, Some([0.5, 0.5]));
        scroll(&mut app, 1.0);
        assert!((sheet(&mut app)[2] - 260.0).abs() < 1e-3);
    }

    #[test]
    fn a_full_map_click_reports_the_world_point_at_press() {
        let mut app = app();
        open(&mut app);
        app.world_mut().resource_mut::<FullMapView>().0 = MapView {
            zoom: 2.0,
            centre: [0.5, 0.5],
            ..MapView::default()
        };
        point(&mut app, MapPanel::Full, Some([0.25, 0.5]));
        press(&mut app, MouseButton::Right);
        let original = at(&app);
        // Zooming out hits the map edge, so the point under the mouse moves.
        scroll(&mut app, -50.0);
        assert_ne!(at(&app), original);
        release(&mut app, MouseButton::Right);
        assert_eq!(
            clicks(&mut app),
            [MapClicked {
                at: original,
                button: MouseButton::Right,
                panel: MapPanel::Full,
                drag: false,
            }]
        );
    }

    #[test]
    fn a_press_that_leaves_the_full_map_never_clicks() {
        let mut app = app();
        open(&mut app);
        point(&mut app, MapPanel::Full, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Left);
        point(&mut app, MapPanel::Full, None);
        frame(&mut app);
        point(&mut app, MapPanel::Full, Some([0.5, 0.5]));
        frame(&mut app);
        release(&mut app, MouseButton::Left);
        assert!(clicks(&mut app).is_empty());
    }

    #[test]
    fn another_button_cannot_interrupt_a_full_map_pan() {
        let mut app = app();
        open(&mut app);
        app.world_mut().resource_mut::<FullMapView>().0 = MapView {
            zoom: 2.0,
            centre: [0.5, 0.5],
            ..MapView::default()
        };
        point(&mut app, MapPanel::Full, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Left);
        point(&mut app, MapPanel::Full, Some([0.6, 0.5]));
        frame(&mut app);
        assert_sheet(&mut app, [-40.0, -50.0, 200.0]);
        press(&mut app, MouseButton::Right);
        point(&mut app, MapPanel::Full, Some([0.7, 0.5]));
        frame(&mut app);
        assert_sheet(&mut app, [-30.0, -50.0, 200.0]);
        release(&mut app, MouseButton::Left);
        release(&mut app, MouseButton::Right);
        assert!(clicks(&mut app).is_empty());
    }

    #[test]
    fn releasing_and_pressing_again_in_one_frame_continues_a_full_map_pan() {
        let mut app = zoomed_with_pan(Some(MouseButton::Left));
        point(&mut app, MapPanel::Full, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Left);
        point(&mut app, MapPanel::Full, Some([0.6, 0.5]));
        frame(&mut app);
        assert_sheet(&mut app, [-40.0, -50.0, 200.0]);

        point(&mut app, MapPanel::Full, Some([0.7, 0.5]));
        buttons(&mut app).release(MouseButton::Left);
        buttons(&mut app).press(MouseButton::Left);
        frame(&mut app);
        assert_sheet(&mut app, [-30.0, -50.0, 200.0]);
        release(&mut app, MouseButton::Left);
        assert!(clicks(&mut app).is_empty());
    }

    #[test]
    fn a_right_press_in_the_release_frame_of_a_minimap_drag_is_ignored() {
        let mut app = app();
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Left);
        clicks(&mut app);
        point(&mut app, MapPanel::Minimap, Some([0.75, 0.5]));
        frame(&mut app);
        assert!(clicks(&mut app)[0].drag);

        buttons(&mut app).press(MouseButton::Right);
        buttons(&mut app).release(MouseButton::Left);
        frame(&mut app);
        assert!(clicks(&mut app).is_empty());
    }

    #[test]
    fn another_button_cannot_interrupt_a_minimap_drag() {
        let mut app = app();
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Left);
        assert_eq!(
            clicks(&mut app),
            [click(0.0, 0.0, MouseButton::Left, MapPanel::Minimap)]
        );
        press(&mut app, MouseButton::Right);
        assert!(clicks(&mut app).is_empty());
        point(&mut app, MapPanel::Minimap, Some([0.75, 0.5]));
        frame(&mut app);
        assert_eq!(
            clicks(&mut app),
            [MapClicked {
                drag: true,
                ..click(1024.0, 0.0, MouseButton::Left, MapPanel::Minimap)
            }]
        );
        release(&mut app, MouseButton::Left);
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        frame(&mut app);
        release(&mut app, MouseButton::Right);
        assert!(clicks(&mut app).is_empty());
    }

    #[test]
    fn simultaneous_presses_choose_left_on_either_map() {
        let mut app = app();
        for panel in [MapPanel::Minimap, MapPanel::Full] {
            if panel == MapPanel::Full {
                open(&mut app);
            }
            point(&mut app, panel, Some([0.5, 0.5]));
            buttons(&mut app).press(MouseButton::Right);
            buttons(&mut app).press(MouseButton::Left);
            frame(&mut app);
            let mut sent = clicks(&mut app);
            release(&mut app, MouseButton::Left);
            sent.extend(clicks(&mut app));
            release(&mut app, MouseButton::Right);
            sent.extend(clicks(&mut app));
            assert_eq!(sent, [click(0.0, 0.0, MouseButton::Left, panel)]);
        }
    }

    #[test]
    fn a_release_off_the_full_map_is_no_click() {
        let mut app = app();
        open(&mut app);
        point(&mut app, MapPanel::Full, Some([0.999, 0.5]));
        press(&mut app, MouseButton::Left);
        point(&mut app, MapPanel::Full, None);
        release(&mut app, MouseButton::Left);
        assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());
    }

    #[test]
    fn the_wheel_off_the_frame_does_nothing() {
        let mut app = app();
        open(&mut app);
        point(&mut app, MapPanel::Full, None);
        scroll(&mut app, 3.0);
        assert_sheet(&mut app, [0.0, 0.0, 100.0]);
    }

    /// A 4096 m map that reads the pointer from its nodes' rectangles.
    fn bounds() -> App {
        app_with(MapPlugin {
            hit: MapHit::Bounds,
            ..MapPlugin::new(MapArea::centred(4096.0))
        })
    }

    fn node_with<C: Component>(app: &mut App) -> Entity {
        let mut nodes = app.world_mut().query_filtered::<Entity, With<C>>();
        nodes.single(app.world()).unwrap()
    }

    /// What Bevy's UI focus system would write on a node, with the mouse at the
    /// frame share `at` of it, or off it.
    fn cursor<C: Component>(app: &mut App, at: Option<[f32; 2]>) {
        let node = node_with::<C>(app);
        let mut cursor = app
            .world_mut()
            .get_mut::<RelativeCursorPosition>(node)
            .unwrap();
        *cursor = RelativeCursorPosition {
            cursor_over: at.is_some(),
            normalized: at.map(|at| Vec2::from_array(at) - 0.5),
        };
    }

    #[test]
    fn bounds_mode_reads_the_frames_rectangle() {
        let mut app = bounds();
        open(&mut app);
        cursor::<FullMapFrame>(&mut app, Some([0.25, 0.6]));
        app.update();
        assert_eq!(pointer(&app).panel, Some(MapPanel::Full));
        assert!(at(&app).abs_diff_eq(Vec2::new(-1024.0, 409.6), 1e-2));
    }

    #[test]
    fn in_bounds_mode_a_node_over_the_frame_does_not_take_the_pointer() {
        let mut app = bounds();
        open(&mut app);
        let other = app.world_mut().spawn(Node::default()).id();
        hover(&mut app, other, [0.5, 0.5]);
        cursor::<FullMapFrame>(&mut app, Some([0.5, 0.5]));
        app.update();
        assert_eq!(pointer(&app).panel, Some(MapPanel::Full));
    }

    #[test]
    fn bounds_mode_off_the_frame_is_off_the_map() {
        let mut app = bounds();
        open(&mut app);
        // Picking would find the panel: it does not count here.
        point(&mut app, MapPanel::Full, Some([0.5, 0.5]));
        cursor::<FullMapFrame>(&mut app, None);
        scroll(&mut app, 3.0);
        assert_eq!(pointer(&app), MapPointer::default());
        assert_sheet(&mut app, [0.0, 0.0, 100.0]);
    }

    #[test]
    fn bounds_mode_wheel_zooms_around_the_pointer() {
        let mut app = bounds();
        open(&mut app);
        cursor::<FullMapFrame>(&mut app, Some([0.25, 0.25]));
        app.update();
        let under = Vec2::new(-1024.0, -1024.0);
        assert_eq!(at(&app), under);
        scroll(&mut app, 1.0);
        assert!((sheet(&mut app)[2] - 130.0).abs() < 1e-3);
        assert!(at(&app).abs_diff_eq(under, 1e-1));
    }

    #[test]
    fn a_hidden_holder_never_holds_the_pointer_in_bounds_mode() {
        let mut app = bounds();
        let minimap = node_with::<Minimap>(&mut app);
        cursor::<Minimap>(&mut app, Some([0.5, 0.5]));
        // The closed full map's frame keeps what it last saw, too.
        cursor::<FullMapFrame>(&mut app, Some([0.5, 0.5]));
        let shown = |app: &mut App, visibility: InheritedVisibility| {
            app.world_mut().entity_mut(minimap).insert(visibility);
            app.update();
        };
        shown(&mut app, InheritedVisibility::HIDDEN);
        assert_eq!(pointer(&app), MapPointer::default());
        shown(&mut app, InheritedVisibility::VISIBLE);
        assert_eq!(pointer(&app).panel, Some(MapPanel::Minimap));
    }

    /// Skip one update of map input, as a game does under a menu.
    fn hold_input(app: &mut App) {
        #[derive(Resource)]
        struct MenuOpen;

        app.configure_sets(
            PreUpdate,
            MapSystems::Input.run_if(|menu: Option<Res<MenuOpen>>| menu.is_none()),
        );
        app.insert_resource(MenuOpen);
        frame(app);
        app.world_mut().remove_resource::<MenuOpen>();
    }

    fn minimap_drag() -> App {
        let mut app = app();
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Left);
        assert_eq!(clicks(&mut app).len(), 1);
        point(&mut app, MapPanel::Minimap, Some([0.75, 0.5]));
        app
    }

    #[test]
    fn a_right_click_follows_a_minimap_drag_released_while_input_was_held() {
        let mut app = minimap_drag();
        buttons(&mut app).release(MouseButton::Left);
        hold_input(&mut app);
        press(&mut app, MouseButton::Right);
        assert_eq!(
            clicks(&mut app),
            [click(1024.0, 0.0, MouseButton::Right, MapPanel::Minimap)]
        );
    }

    #[test]
    fn pressing_left_again_after_a_missed_release_starts_a_new_minimap_click() {
        let mut app = minimap_drag();
        buttons(&mut app).release(MouseButton::Left);
        hold_input(&mut app);
        press(&mut app, MouseButton::Left);
        assert_eq!(
            clicks(&mut app),
            [click(1024.0, 0.0, MouseButton::Left, MapPanel::Minimap)]
        );
    }

    #[test]
    fn a_minimap_drag_held_through_a_menu_keeps_its_button() {
        let mut app = minimap_drag();
        hold_input(&mut app);
        press(&mut app, MouseButton::Right);
        assert_eq!(
            clicks(&mut app),
            [MapClicked {
                drag: true,
                ..click(1024.0, 0.0, MouseButton::Left, MapPanel::Minimap)
            }]
        );
    }

    #[test]
    fn a_world_press_released_under_a_menu_leaves_the_minimap_free() {
        let mut app = app();
        press(&mut app, MouseButton::Left);
        buttons(&mut app).release(MouseButton::Left);
        hold_input(&mut app);
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Right);
        assert_eq!(pointer(&app).panel, Some(MapPanel::Minimap));
        assert_eq!(
            clicks(&mut app),
            [click(0.0, 0.0, MouseButton::Right, MapPanel::Minimap)]
        );
    }

    #[test]
    fn a_full_map_press_released_under_a_menu_leaves_the_next_click_free() {
        for button in [MouseButton::Right, MouseButton::Left] {
            let mut app = app();
            open(&mut app);
            point(&mut app, MapPanel::Full, Some([0.5, 0.5]));
            press(&mut app, MouseButton::Left);
            buttons(&mut app).release(MouseButton::Left);
            hold_input(&mut app);
            point(&mut app, MapPanel::Full, Some([0.75, 0.5]));
            press(&mut app, button);
            release(&mut app, button);
            assert_eq!(
                clicks(&mut app),
                [click(1024.0, 0.0, button, MapPanel::Full)]
            );
        }
    }

    #[test]
    fn held_input_sends_nothing() {
        let mut app = app();
        app.configure_sets(PreUpdate, MapSystems::Input.run_if(|| false));
        point(&mut app, MapPanel::Minimap, Some([0.5, 0.5]));
        press(&mut app, MouseButton::Left);
        assert_eq!(clicks(&mut app), Vec::<MapClicked>::new());
        assert_eq!(pointer(&app), MapPointer::default());
        open(&mut app);
        assert!(app.world().contains_resource::<FullMapOpen>());
    }
}
