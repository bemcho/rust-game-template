use std::time::Duration;

use bevy::camera::Viewport;
use bevy::camera::{ComputedCameraValues, RenderTargetInfo};
use bevy::input::ButtonState;
use bevy::input::touch::{TouchInput, TouchPhase};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::time::TimeUpdateStrategy;
use bevy::ui::{CalculatedClip, ComputedStackIndex, ComputedUiTargetCamera};
use bevy::window::WindowEvent;

use super::*;
use crate::plugin::screen::tests::{
    bounds, mouse, move_to, pointer_app_with, press_and_release, primary_window, tap,
};
use crate::plugin::tests::{Scratch, plugin_for_test, send};
use crate::{
    Dialog, DialogAnswer, DialogDirection, DialogPlugin, DialogRow, DialogRowNode, OpenSettings,
    Question, RowHelp, RowHelps, RowId, SettingsPlugin,
};

const STEP: Duration = Duration::from_millis(100);
/// Frames after the pointer or the keys came to a node with the box not yet due.
const BEFORE_DUE: usize = 3;
/// Frames enough for the box to be due, placed and faded in.
const SETTLE: usize = 10;
const WINDOW: UVec2 = UVec2::new(1280, 720);
/// Where no node of these tests stands.
const NOWHERE: Vec2 = Vec2::new(1000.0, 500.0);

fn node_app() -> App {
    node_app_sized(WINDOW)
}

fn node_app_sized(size: UVec2) -> App {
    let mut app = pointer_app_with(TooltipPlugin, size);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    app
}

fn at(left: f32, top: f32, width: f32, height: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(left),
        top: px(top),
        width: px(width),
        height: px(height),
        ..default()
    }
}

/// A node with a tooltip saying `about`, laid out.
fn tipped(app: &mut App, node: Node, about: &str) -> Entity {
    let entity = app.world_mut().spawn((node, Tooltip::new(about))).id();
    app.update();
    entity
}

/// A node inside `parent`, laid out.
fn child_of(app: &mut App, parent: Entity, node: Node) -> Entity {
    let entity = app.world_mut().spawn((node, ChildOf(parent))).id();
    app.update();
    entity
}

fn wait(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

fn middle(app: &App, node: Entity) -> Vec2 {
    bounds(app, node).center()
}

/// The pointer on `node`, long enough for a box.
fn rest_on(app: &mut App, node: Entity) {
    let position = middle(app, node);
    move_to(app, position);
    wait(app, SETTLE);
}

fn boxes(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    let mut boxes = world.query_filtered::<Entity, With<TooltipBox>>();
    boxes.iter(world).collect()
}

fn the_box(app: &mut App) -> Option<Entity> {
    let found = boxes(app);
    assert!(found.len() <= 1, "more than one box: {found:?}");
    found.first().copied()
}

fn shown_box(app: &mut App) -> Option<Entity> {
    let frame = the_box(app)?;
    let visibility = app.world().get::<Visibility>(frame);
    (visibility != Some(&Visibility::Hidden)).then_some(frame)
}

/// The box, which has to be on screen.
fn visible_box(app: &mut App) -> Entity {
    shown_box(app).expect("a box")
}

fn lines(app: &App, frame: Entity) -> Vec<Entity> {
    app.world().get::<Children>(frame).expect("lines").to_vec()
}

/// What the visible box says; nothing without one.
fn says(app: &mut App) -> Vec<String> {
    let Some(frame) = shown_box(app) else {
        return Vec::new();
    };
    let world = app.world();
    lines(app, frame)
        .into_iter()
        .filter(|&line| world.get::<Node>(line).unwrap().display != Display::None)
        .map(|line| world.get::<Text>(line).unwrap().0.clone())
        .collect()
}

fn alpha(app: &mut App) -> f32 {
    let frame = visible_box(app);
    let about = lines(app, frame)[0];
    app.world().get::<TextColor>(about).unwrap().0.alpha()
}

fn select(app: &mut App, node: Option<Entity>) {
    app.world_mut().resource_mut::<TooltipSelection>().0 = node;
}

fn enable(app: &mut App, on: bool) {
    app.world_mut().resource_mut::<TooltipsEnabled>().0 = on;
}

/// The box stands right of the node, their tops level.
fn assert_box_beside(app: &mut App, node: Entity) {
    let frame = visible_box(app);
    let (node, area) = (bounds(app, node), bounds(app, frame));
    assert!(
        (area.min.x - (node.max.x + 12.0)).abs() < 1.5,
        "{area:?} {node:?}"
    );
    assert!((area.min.y - node.min.y).abs() < 1.5, "{area:?} {node:?}");
}

/// The box starts the gap right of the pointer and, as the pointer is on its
/// node, the gap below that node.
fn assert_box_by_pointer(app: &mut App, node: Entity, pointer: Vec2) {
    let frame = visible_box(app);
    let wanted = vec2(pointer.x + 12.0, bounds(app, node).max.y + 12.0);
    let corner = bounds(app, frame).min;
    assert!(corner.abs_diff_eq(wanted, 1.5), "{corner}, not {wanted}");
}

// Rule 1: the box shows after the delay on the node under the pointer or on the
// nearest ancestor that has a tooltip.

#[test]
fn the_box_comes_after_the_delay_on_the_node_under_the_pointer() {
    let mut app = node_app();
    let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "Saves the game.");
    let pointer = middle(&app, node);
    move_to(&mut app, pointer);
    wait(&mut app, BEFORE_DUE);
    assert_eq!(the_box(&mut app), None, "after 300 ms");
    wait(&mut app, 3);
    assert_eq!(says(&mut app), ["Saves the game."]);
}

#[test]
fn the_box_shows_the_second_line_of_a_tooltip() {
    let mut app = node_app();
    let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "Saves the game.");
    app.world_mut()
        .entity_mut(node)
        .insert(Tooltip::new("Saves the game.").with_detail("Key: F5"));
    rest_on(&mut app, node);
    assert_eq!(says(&mut app), ["Saves the game.", "Key: F5"]);
}

#[test]
fn the_nearest_ancestor_with_a_tooltip_speaks_for_a_node_without_one() {
    let mut app = node_app();
    let outer = tipped(&mut app, at(100.0, 100.0, 300.0, 200.0), "Outer.");
    let inner = child_of(&mut app, outer, at(20.0, 20.0, 200.0, 100.0));
    app.world_mut()
        .entity_mut(inner)
        .insert(Tooltip::new("Inner."));
    let leaf = child_of(&mut app, inner, at(10.0, 10.0, 50.0, 30.0));
    rest_on(&mut app, leaf);
    assert_eq!(says(&mut app), ["Inner."]);
}

#[test]
fn a_child_with_its_own_tooltip_wins_over_its_parent() {
    let mut app = node_app();
    let parent = tipped(&mut app, at(100.0, 100.0, 300.0, 200.0), "Parent.");
    let child = child_of(&mut app, parent, at(10.0, 10.0, 80.0, 40.0));
    app.world_mut()
        .entity_mut(child)
        .insert(Tooltip::new("Child."));
    rest_on(&mut app, child);
    assert_eq!(says(&mut app), ["Child."]);
}

#[test]
fn a_blank_tooltip_makes_no_box_and_mutes_its_ancestors() {
    let mut app = node_app();
    let parent = tipped(&mut app, at(100.0, 100.0, 300.0, 200.0), "Parent.");
    let child = child_of(&mut app, parent, at(10.0, 10.0, 80.0, 40.0));
    app.world_mut()
        .entity_mut(child)
        .insert(Tooltip::new("  ").with_detail("unseen"));
    rest_on(&mut app, child);
    assert_eq!(the_box(&mut app), None);
}

#[test]
fn a_changed_text_is_in_the_box_in_the_same_frame() {
    let mut app = node_app();
    let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "One line.");
    rest_on(&mut app, node);
    let frame = visible_box(&mut app);
    let short = bounds(&app, frame).height();
    let mut tooltip = app.world_mut().get_mut::<Tooltip>(node).unwrap();
    tooltip.detail = Some("Key: F9".into());
    app.update();
    assert_eq!(says(&mut app), ["One line.", "Key: F9"]);
    assert_eq!(shown_box(&mut app), Some(frame), "the same box");
    assert!(bounds(&app, frame).height() > short, "laid out this frame");
}

// Rule 2: it never takes the pointer and never covers its own node, inside the
// window.

#[test]
fn the_box_takes_no_pointer_from_what_is_under_it() {
    let mut app = node_app();
    let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "Top.");
    let under = app.world_mut().spawn(at(230.0, 100.0, 420.0, 200.0)).id();
    app.update();
    select(&mut app, Some(node));
    wait(&mut app, SETTLE);
    let frame = visible_box(&mut app);
    let over = bounds(&app, frame).intersect(bounds(&app, under));
    assert!(!over.is_empty(), "the box has to lie over the other node");
    let text = lines(&app, frame)[0];
    let on_the_words = bounds(&app, text).center();
    move_to(&mut app, on_the_words);
    let map = app.world().resource::<HoverMap>();
    let hovered = map.get(&PointerId::Mouse).expect("the mouse");
    assert!(hovered.contains_key(&under), "{hovered:?}");
    assert!(!hovered.contains_key(&frame), "{hovered:?}");
    assert!(!hovered.contains_key(&text), "{hovered:?}");
}

/// Nodes at the corners, the edges and the middle of the window, by percent.
fn spread_nodes(app: &mut App) -> Vec<Entity> {
    let mut nodes = Vec::new();
    for x in [0.0_f32, 50.0, 100.0] {
        for y in [0.0_f32, 50.0, 100.0] {
            let node = Node {
                position_type: PositionType::Absolute,
                left: percent(x),
                top: percent(y),
                width: px(60),
                height: px(30),
                // Keeps the node's own far edge inside the window.
                margin: UiRect {
                    left: px(-0.6 * x),
                    top: px(-0.3 * y),
                    ..default()
                },
                ..default()
            };
            let about = "A button at the edge of the window, with a long enough text.";
            nodes.push(tipped(app, node, about));
        }
    }
    nodes
}

fn assert_in_window_and_off_the_node(app: &mut App, node: Entity, window: Vec2, case: &str) {
    let frame = shown_box(app).unwrap_or_else(|| panic!("{case}: no box"));
    let (area, node) = (bounds(app, frame), bounds(app, node));
    assert!(
        area.min.cmpge(Vec2::splat(-0.5)).all() && area.max.cmple(window + 0.5).all(),
        "{case}: {area:?} leaves {window}"
    );
    let covered = area.intersect(node);
    assert!(covered.is_empty(), "{case}: {area:?} covers {node:?}");
}

#[test]
fn the_box_stays_in_the_window_and_off_its_node_at_every_size_and_scale() {
    for size in [WINDOW, UVec2::new(1920, 1080), UVec2::new(720, 400)] {
        for scale in [1.0, 1.5] {
            let mut app = node_app_sized(size);
            app.insert_resource(UiScale(scale));
            for (index, node) in spread_nodes(&mut app).into_iter().enumerate() {
                let case = format!("{size} x{scale}, node {index}");
                select(&mut app, Some(node));
                wait(&mut app, SETTLE);
                assert_in_window_and_off_the_node(&mut app, node, size.as_vec2(), &case);
                select(&mut app, None);
                rest_on(&mut app, node);
                assert_in_window_and_off_the_node(&mut app, node, size.as_vec2(), &case);
                move_to(&mut app, Vec2::splat(-10.0));
            }
        }
    }
}

// A row of buttons: the box of one of them covers none of the others.

/// A dialog, laid out in a window of `size` at `scale`.
fn dialog_app(size: UVec2, scale: f32, dialog: Dialog) -> App {
    let mut app = pointer_app_with((DialogPlugin, TooltipPlugin), size);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(STEP))
        .insert_resource(UiScale(scale));
    app.world_mut().spawn(dialog);
    wait(&mut app, 2);
    app
}

fn nodes_with<Marker: Component>(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    let mut nodes = world.query_filtered::<Entity, With<Marker>>();
    nodes.iter(world).collect()
}

/// Gives each of `buttons` a tooltip and asks for it by the keys and by the
/// pointer.
fn assert_no_box_covers_a_neighbour(app: &mut App, buttons: &[Entity], size: UVec2) {
    assert_eq!(buttons.len(), 2, "two buttons side by side");
    for &button in buttons {
        let tooltip = Tooltip::new("Stays in the game.");
        app.world_mut().entity_mut(button).insert(tooltip);
    }
    for &button in buttons {
        select(app, Some(button));
        wait(app, SETTLE);
        for &other in buttons {
            assert_in_window_and_off_the_node(app, other, size.as_vec2(), &format!("keys, {size}"));
        }
        select(app, None);
        rest_on(app, button);
        for &other in buttons {
            let case = format!("pointer, {size}");
            assert_in_window_and_off_the_node(app, other, size.as_vec2(), &case);
        }
    }
}

/// A usual window, the smallest one, and that one with its words enlarged.
const ROW_VIEWS: [(UVec2, f32); 3] = [
    (WINDOW, 1.0),
    (UVec2::new(720, 400), 1.0),
    (UVec2::new(720, 400), 1.5),
];

#[test]
fn the_box_of_an_answer_covers_neither_answer() {
    for (size, scale) in ROW_VIEWS {
        let mut row = DialogRow::new("Quit");
        row.delete = Some(Question {
            text: "Quit to the desktop?".into(),
            hint: "The game is saved.".into(),
            yes: "Quit".into(),
            no: "Cancel".into(),
        });
        let dialog = Dialog {
            rows: vec![row],
            ..default()
        };
        let mut app = dialog_app(size, scale, dialog);
        tap(&mut app, KeyCode::Delete);
        app.update();
        let answers = nodes_with::<DialogAnswer>(&mut app);
        assert_no_box_covers_a_neighbour(&mut app, &answers, size);
    }
}

#[test]
fn the_box_of_a_row_covers_no_row_beside_it() {
    for (size, scale) in ROW_VIEWS {
        let dialog = Dialog {
            direction: DialogDirection::Row,
            rows: vec![DialogRow::new("Try again"), DialogRow::new("Quit")],
            ..default()
        };
        let mut app = dialog_app(size, scale, dialog);
        let rows = nodes_with::<DialogRowNode>(&mut app);
        assert_no_box_covers_a_neighbour(&mut app, &rows, size);
    }
}

// Rule 3: it goes in the same frame as its owner or the switch.

/// A box for a node inside a parent: what then happens to either of them.
fn assert_box_goes(what: impl FnOnce(&mut App, Entity, Entity)) {
    let mut app = node_app();
    let parent = app.world_mut().spawn(at(50.0, 50.0, 400.0, 300.0)).id();
    app.update();
    let node = child_of(&mut app, parent, at(50.0, 50.0, 120.0, 40.0));
    app.world_mut()
        .entity_mut(node)
        .insert(Tooltip::new("Going."));
    rest_on(&mut app, node);
    assert!(shown_box(&mut app).is_some());
    what(&mut app, node, parent);
    app.update();
    assert_eq!(the_box(&mut app), None);
}

#[test]
fn the_box_goes_in_the_same_frame_as_its_despawned_node() {
    assert_box_goes(|app, node, _| {
        app.world_mut().despawn(node);
    });
}

#[test]
fn the_box_goes_at_once_when_its_node_is_despawned_after_the_boxes_are_shown() {
    fn despawn_late(mut commands: Commands, doomed: Query<Entity, With<Doomed>>) {
        for node in &doomed {
            commands.entity(node).despawn();
        }
    }
    #[derive(Component)]
    struct Doomed;

    assert_box_goes(|app, node, _| {
        app.add_systems(Last, despawn_late);
        app.world_mut().entity_mut(node).insert(Doomed);
    });
}

#[test]
fn the_box_goes_in_the_same_frame_as_its_hidden_node() {
    assert_box_goes(|app, node, _| {
        app.world_mut().entity_mut(node).insert(Visibility::Hidden);
    });
}

#[test]
fn the_box_goes_in_the_same_frame_as_a_hidden_ancestor() {
    assert_box_goes(|app, _, parent| {
        app.world_mut()
            .entity_mut(parent)
            .insert(Visibility::Hidden);
    });
}

#[test]
fn the_box_goes_in_the_same_frame_as_a_node_taken_out_of_the_layout() {
    assert_box_goes(|app, _, parent| {
        app.world_mut().get_mut::<Node>(parent).unwrap().display = Display::None;
    });
}

#[test]
fn the_box_goes_in_the_same_frame_as_the_tooltip_of_its_node() {
    assert_box_goes(|app, node, _| {
        app.world_mut().entity_mut(node).remove::<Tooltip>();
    });
}

#[test]
fn the_box_goes_in_the_same_frame_as_the_switch() {
    assert_box_goes(|app, _, _| enable(app, false));
}

#[test]
fn switched_on_again_the_box_comes_back_after_the_delay() {
    let mut app = node_app();
    let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "Back.");
    enable(&mut app, false);
    rest_on(&mut app, node);
    assert_eq!(the_box(&mut app), None);
    enable(&mut app, true);
    wait(&mut app, BEFORE_DUE);
    assert_eq!(the_box(&mut app), None, "before the delay");
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["Back."]);
}

#[test]
fn a_box_the_game_despawned_comes_again_and_never_stays_without_an_owner() {
    let mut app = node_app();
    let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "Again.");
    rest_on(&mut app, node);
    let frame = visible_box(&mut app);
    app.world_mut().despawn(frame);
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["Again."]);
    app.world_mut().despawn(node);
    app.update();
    assert_eq!(the_box(&mut app), None);
}

// Rule 4: another node starts the delay again; presses.

fn two_nodes(app: &mut App) -> (Entity, Entity) {
    let first = tipped(app, at(100.0, 100.0, 120.0, 40.0), "First.");
    let second = tipped(app, at(100.0, 400.0, 120.0, 40.0), "Second.");
    (first, second)
}

#[test]
fn moving_to_another_node_starts_the_delay_again() {
    let mut app = node_app();
    let (first, second) = two_nodes(&mut app);
    rest_on(&mut app, first);
    let pointer = middle(&app, second);
    move_to(&mut app, pointer);
    assert_eq!(the_box(&mut app), None, "out at once");
    wait(&mut app, BEFORE_DUE - 1);
    assert_eq!(the_box(&mut app), None, "after 300 ms");
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["Second."]);
}

#[test]
fn a_press_does_not_remove_the_box_of_a_node_that_stays() {
    let mut app = node_app();
    let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "Stays.");
    rest_on(&mut app, node);
    let frame = visible_box(&mut app);
    mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
    wait(&mut app, SETTLE);
    assert_eq!(shown_box(&mut app), Some(frame), "held");
    mouse(&mut app, MouseButton::Left, ButtonState::Released);
    assert_eq!(shown_box(&mut app), Some(frame), "released");
}

#[test]
fn no_new_box_opens_while_a_pointer_button_is_held() {
    let mut app = node_app();
    let (first, second) = two_nodes(&mut app);
    rest_on(&mut app, first);
    mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
    let pointer = middle(&app, second);
    move_to(&mut app, pointer);
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None, "held");
    mouse(&mut app, MouseButton::Right, ButtonState::Released);
    wait(&mut app, BEFORE_DUE - 1);
    assert_eq!(the_box(&mut app), None, "the delay starts at the release");
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["Second."]);
}

// Rule 5: the keys' node, and the pointer taking over.

#[test]
fn the_selected_nodes_box_stands_beside_it_after_the_delay() {
    let mut app = node_app();
    let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "Chosen.");
    select(&mut app, Some(node));
    wait(&mut app, BEFORE_DUE);
    assert_eq!(the_box(&mut app), None, "after 300 ms");
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["Chosen."]);
    assert_box_beside(&mut app, node);
}

#[test]
fn a_moved_pointer_takes_over_and_a_resting_one_never_takes_back() {
    let mut app = node_app();
    let (first, second) = two_nodes(&mut app);
    rest_on(&mut app, first);
    select(&mut app, Some(second));
    wait(&mut app, SETTLE);
    for _ in 0..SETTLE {
        app.update();
        assert_eq!(says(&mut app), ["Second."], "the pointer rests on First");
    }
    let pointer = middle(&app, first) + Vec2::X;
    move_to(&mut app, pointer);
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["First."]);
    assert_box_by_pointer(&mut app, first, pointer);
}

#[test]
fn a_menu_key_hands_the_box_back_to_the_selected_node() {
    let mut app = node_app();
    let (first, second) = two_nodes(&mut app);
    select(&mut app, Some(second));
    app.update();
    rest_on(&mut app, first);
    assert_eq!(says(&mut app), ["First."]);
    tap(&mut app, KeyCode::ArrowDown);
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["Second."]);
}

#[test]
fn a_selection_written_again_each_frame_does_not_take_over_from_the_pointer() {
    fn mirror_focus(mut selection: ResMut<TooltipSelection>) {
        selection.set_changed();
    }

    let mut app = node_app();
    let (first, second) = two_nodes(&mut app);
    select(&mut app, Some(second));
    app.add_systems(Update, mirror_focus);
    app.update();
    rest_on(&mut app, first);
    assert_eq!(says(&mut app), ["First."]);
}

#[test]
fn a_click_that_selects_its_node_leaves_the_box_with_the_pointer() {
    for selects_on in [ButtonState::Pressed, ButtonState::Released] {
        let mut app = node_app();
        let (first, second) = two_nodes(&mut app);
        select(&mut app, Some(second));
        rest_on(&mut app, first);
        let pointer = middle(&app, first);
        for state in [ButtonState::Pressed, ButtonState::Released] {
            if state == selects_on {
                select(&mut app, Some(first));
            }
            mouse(&mut app, MouseButton::Left, state);
        }
        wait(&mut app, SETTLE);
        assert_eq!(says(&mut app), ["First."], "{selects_on:?}");
        assert_box_by_pointer(&mut app, first, pointer);
    }
}

fn leave_window(app: &mut App) {
    let window = primary_window(app);
    app.world_mut().write_message(CursorLeft { window });
    app.update();
}

#[test]
fn a_mouse_that_leaves_the_window_takes_its_box_along_until_it_is_back() {
    let mut app = node_app();
    let (first, second) = two_nodes(&mut app);
    rest_on(&mut app, first);
    leave_window(&mut app);
    assert_eq!(the_box(&mut app), None, "out at once");

    let pointer = middle(&app, second);
    move_to(&mut app, pointer);
    leave_window(&mut app);
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None, "none comes late");

    rest_on(&mut app, first);
    assert_eq!(says(&mut app), ["First."]);
}

#[test]
fn a_selected_node_wholly_outside_the_window_has_no_box() {
    let mut app = node_app();
    let node = tipped(&mut app, at(-200.0, 100.0, 120.0, 40.0), "Slid away.");
    select(&mut app, Some(node));
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None);
}

#[test]
fn with_nothing_selected_the_node_under_the_pointer_speaks() {
    let mut app = node_app();
    let (first, second) = two_nodes(&mut app);
    rest_on(&mut app, first);
    select(&mut app, Some(second));
    wait(&mut app, SETTLE);
    select(&mut app, None);
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["First."]);
}

#[test]
fn a_selected_node_scrolled_out_of_sight_has_no_box() {
    let mut app = node_app();
    let list = app
        .world_mut()
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..at(100.0, 100.0, 200.0, 60.0)
            },
            ScrollPosition::default(),
        ))
        .id();
    let row = Node {
        height: px(40),
        flex_shrink: 0.0,
        ..default()
    };
    child_of(&mut app, list, row.clone());
    child_of(&mut app, list, row.clone());
    let last = child_of(&mut app, list, row);
    app.world_mut()
        .entity_mut(last)
        .insert(Tooltip::new("Unseen."));
    select(&mut app, Some(last));
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None);
}

// Rule 6: an open Settings screen.

fn settings_app(scratch: &Scratch) -> App {
    let plugin: SettingsPlugin<_> = plugin_for_test(scratch).screen(ScreenStyle::default());
    let mut app = pointer_app_with((plugin, TooltipPlugin), WINDOW);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    let help = RowHelp {
        about: "The row.".into(),
        choices: Vec::new(),
    };
    app.world_mut()
        .resource_mut::<RowHelps>()
        .describe(RowId::Mode, help)
        .expect("a good description");
    app
}

#[test]
fn an_open_settings_screen_shows_its_rows_box_and_no_other() {
    let scratch = Scratch::new("tooltip_node_under_settings");
    let mut app = settings_app(&scratch);
    let node = tipped(&mut app, at(5.0, 5.0, 60.0, 30.0), "The node.");
    select(&mut app, Some(node));
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["The node."]);

    send(&mut app, OpenSettings);
    assert_eq!(the_box(&mut app), None, "gone as the screen opens");
    for _ in 0..SETTLE {
        app.update();
        the_box(&mut app);
    }
    assert_eq!(says(&mut app), ["The row."]);

    tap(&mut app, KeyCode::Escape);
    assert_eq!(
        the_box(&mut app),
        None,
        "the row's box goes with the screen"
    );
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["The node."]);
}

#[test]
fn the_settings_screens_boxes_ignore_the_switch() {
    let scratch = Scratch::new("tooltip_switch_and_settings");
    let mut app = settings_app(&scratch);
    enable(&mut app, false);
    send(&mut app, OpenSettings);
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["The row."]);
}

// Rule 7: above every game layer, clipped by no parent.

#[test]
fn the_box_stands_above_every_game_layer_and_no_parent_clips_it() {
    let mut app = node_app();
    let list = app
        .world_mut()
        .spawn(Node {
            overflow: Overflow::scroll_y(),
            ..at(100.0, 100.0, 200.0, 60.0)
        })
        .id();
    app.update();
    let row = child_of(&mut app, list, at(0.0, 0.0, 100.0, 30.0));
    app.world_mut()
        .entity_mut(row)
        .insert(Tooltip::new("Above all."));
    let layer = app
        .world_mut()
        .spawn((at(0.0, 0.0, 1280.0, 720.0), GlobalZIndex(TOOLTIP_Z - 1)))
        .id();
    select(&mut app, Some(row));
    wait(&mut app, SETTLE);
    let frame = visible_box(&mut app);
    let world = app.world();
    assert_eq!(
        world.get::<GlobalZIndex>(frame).map(|z| z.0),
        Some(TOOLTIP_Z)
    );
    assert!(world.get::<ChildOf>(frame).is_none(), "a root of its own");
    assert!(world.get::<CalculatedClip>(frame).is_none(), "not clipped");
    let height = |node| world.get::<ComputedStackIndex>(node).unwrap().0;
    assert!(height(frame) > height(layer));
}

// Rule 8: reduced motion and paused time.

#[test]
fn the_box_fades_in_and_reduce_motion_takes_the_fade_away() {
    for reduce in [false, true] {
        let mut app = node_app();
        app.world_mut().resource_mut::<ReduceMotion>().forced = reduce;
        let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "Fade.");
        select(&mut app, Some(node));
        let mut frames = 0;
        while shown_box(&mut app).is_none() {
            app.update();
            frames += 1;
            assert!(frames < SETTLE, "no box");
        }
        assert_eq!(alpha(&mut app) >= 1.0, reduce, "reduce motion {reduce}");
    }
}

#[test]
fn the_box_comes_and_fades_while_virtual_time_is_paused() {
    let mut app = node_app();
    let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "Paused.");
    app.world_mut().resource_mut::<Time<Virtual>>().pause();
    rest_on(&mut app, node);
    assert_eq!(says(&mut app), ["Paused."]);
    assert_eq!(alpha(&mut app), 1.0);
}

// Rule 9: a node drawn by another camera.

/// A camera drawing into the right half of the window, below the default one.
fn right_half_camera(app: &mut App) -> Entity {
    let target_info = Some(RenderTargetInfo {
        physical_size: WINDOW,
        scale_factor: 1.0,
    });
    let camera = app
        .world_mut()
        .spawn(Camera {
            order: -1,
            viewport: Some(Viewport {
                physical_position: UVec2::new(WINDOW.x / 2, 0),
                physical_size: UVec2::new(WINDOW.x / 2, WINDOW.y),
                ..default()
            }),
            computed: ComputedCameraValues {
                target_info,
                ..default()
            },
            ..default()
        })
        .id();
    app.update();
    camera
}

#[test]
fn a_node_of_another_camera_gets_its_box_on_that_camera_and_in_its_viewport() {
    let mut app = node_app();
    let camera = right_half_camera(&mut app);
    let node = app
        .world_mut()
        .spawn((
            at(100.0, 100.0, 120.0, 40.0),
            UiTargetCamera(camera),
            Tooltip::new("Over there."),
        ))
        .id();
    app.update();
    // In the window, though the node's place is measured from the viewport's
    // corner.
    let pointer = vec2(770.0, 120.0);
    move_to(&mut app, pointer);
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["Over there."]);
    let frame = visible_box(&mut app);
    let drawn_by = app.world().get::<ComputedUiTargetCamera>(frame);
    assert_eq!(drawn_by.and_then(|camera| camera.get()), Some(camera));
    assert_box_by_pointer(&mut app, node, pointer - vec2(640.0, 0.0));
    let area = bounds(&app, frame);
    assert!(area.max.x <= 640.5, "in the viewport: {area:?}");
}

// Odd inputs.

#[test]
fn a_node_without_size_or_partly_outside_the_window_does_not_panic() {
    let mut app = node_app();
    let empty = tipped(&mut app, at(100.0, 100.0, 0.0, 0.0), "Nothing.");
    select(&mut app, Some(empty));
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None, "no size, no box");
    let outside = tipped(&mut app, at(-80.0, -20.0, 120.0, 40.0), "Half out.");
    select(&mut app, Some(outside));
    wait(&mut app, SETTLE);
    assert_in_window_and_off_the_node(&mut app, outside, WINDOW.as_vec2(), "half out");
}

#[test]
fn a_selected_node_that_does_not_exist_has_no_box() {
    let mut app = node_app();
    let gone = app.world_mut().spawn_empty().id();
    app.world_mut().despawn(gone);
    select(&mut app, Some(gone));
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None);
}

fn touch(app: &mut App, phase: TouchPhase, position: Vec2) {
    let input = TouchInput {
        phase,
        position,
        window: primary_window(app),
        force: None,
        id: 7,
    };
    // Picking moves the finger by the one and lifts it by the other.
    app.world_mut()
        .write_message(WindowEvent::TouchInput(input));
    app.world_mut().write_message(input);
    app.update();
}

#[test]
fn several_pointers_leave_one_box_and_the_one_used_last_speaks() {
    let mut app = node_app();
    let (first, second) = two_nodes(&mut app);
    rest_on(&mut app, first);
    let finger = middle(&app, second);
    touch(&mut app, TouchPhase::Started, finger);
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None, "a finger held down opens none");
    assert_eq!(
        app.world().resource::<NodeTooltips>().pointer,
        PointerId::Touch(7)
    );
    touch(&mut app, TouchPhase::Ended, finger);
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None, "a lifted finger points at nothing");
    press_and_release(&mut app, NOWHERE);
    rest_on(&mut app, first);
    assert_eq!(says(&mut app), ["First."]);
}

#[test]
fn a_game_without_the_plugin_gets_no_box_for_its_tooltips() {
    let scratch = Scratch::new("tooltip_without_node_plugin");
    let plugin = plugin_for_test(&scratch).screen(ScreenStyle::default());
    let mut app = pointer_app_with(plugin, WINDOW);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    let node = tipped(&mut app, at(100.0, 100.0, 120.0, 40.0), "Silent.");
    rest_on(&mut app, node);
    let world = app.world_mut();
    let mut any = world.query_filtered::<(), Or<(With<TooltipBox>, With<TooltipLine>)>>();
    assert_eq!(any.iter(world).count(), 0);
}
