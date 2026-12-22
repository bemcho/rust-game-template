use super::*;
use crate::plugin::tooltip::ValueSide;
use crate::values::Defaults;
use crate::{MissingHelp, RowCondition, RowConditions, RowId, rows_without_help};

const REASON: &str = "Only with Golden light off";

fn switch_row(key: &str, label: &str, choices: [(&str, &str); 2]) -> GameRow {
    GameRow {
        key: key.into(),
        label: label.into(),
        choices: choices
            .into_iter()
            .map(|(value, label)| GameChoice {
                value: value.into(),
                label: label.into(),
            })
            .collect(),
        default: choices[0].0.into(),
    }
}

fn light_row() -> GameRow {
    switch_row("light", "Golden light", [("on", "On"), ("off", "Off")])
}

fn shadows_row() -> GameRow {
    switch_row("shadows", "Sun shadows", [("low", "Low"), ("high", "High")])
}

/// Golden light (On by default), Sun shadows and Haze on the Game tab.
fn register_light_rows(app: &mut App) {
    let haze = switch_row("haze", "Haze", [("thin", "Thin"), ("thick", "Thick")]);
    let mut rows = app.world_mut().resource_mut::<GameRows>();
    for row in [light_row(), shadows_row(), haze] {
        rows.register_game_row(row).expect("a good row");
    }
}

fn only_when(app: &mut App, key: &str, row: RowId, value: &str, reason: &str) {
    let condition = RowCondition {
        row,
        values: vec![value.into()],
        reason: reason.into(),
    };
    let mut conditions = app.world_mut().resource_mut::<RowConditions>();
    conditions
        .enable_when(key, condition)
        .expect("a good condition");
}

fn only_with_light_off(app: &mut App, key: &str, reason: &str) {
    let light = RowId::GameRow("light".into());
    only_when(app, key, light, "off", reason);
}

/// The Game tab, where golden light is on unless the file says otherwise, so
/// that Sun shadows, the middle row, is grey.
fn grey_app_with(plugin: SettingsPlugin<TestAction>) -> App {
    let mut app = screen_app_with(plugin);
    register_light_rows(&mut app);
    only_with_light_off(&mut app, "shadows", REASON);
    open(&mut app);
    // Display, Audio, Graphics, Controls, Game. `keyboard_game_tab` reads the
    // tab labels, which a selection look draws one node deeper.
    taps(&mut app, &[KeyCode::Tab; 4]);
    assert_eq!(selected_tab(&app), Tab::Game);
    app
}

fn grey_app(scratch: &Scratch) -> App {
    grey_app_with(plugin_for_test(scratch).screen(ScreenStyle::default()))
}

pub(super) fn is_grey(app: &mut App, row: usize) -> bool {
    let entity = button(app, Target::Row(row));
    app.world().get::<GreyRow>(entity).is_some()
}

/// `entity` and every node under it, parents before children, in order.
fn tree(app: &App, entity: Entity) -> Vec<Entity> {
    let children = app.world().get::<Children>(entity);
    let under = children.into_iter().flatten();
    std::iter::once(entity)
        .chain(under.flat_map(|&child| tree(app, child)))
        .collect()
}

/// Every text of the row, left to right.
fn texts_of(app: &mut App, row: usize) -> Vec<String> {
    let entity = button(app, Target::Row(row));
    let nodes = tree(app, entity).into_iter();
    nodes
        .filter_map(|node| app.world().get::<Text>(node).map(|text| text.0.clone()))
        .collect()
}

fn text_colours(app: &mut App, row: usize) -> Vec<Color> {
    let entity = button(app, Target::Row(row));
    let nodes = tree(app, entity).into_iter();
    nodes
        .filter_map(|node| app.world().get::<TextColor>(node).map(|color| color.0))
        .collect()
}

fn arrows(app: &mut App, row: usize) -> [Entity; 2] {
    [false, true].map(|forward| button(app, Target::Step { row, forward }))
}

fn arrows_visibility(app: &mut App, row: usize) -> [Visibility; 2] {
    arrows(app, row).map(|arrow| *app.world().get::<Visibility>(arrow).expect("a node"))
}

fn cursor(app: &mut App, row: usize) -> Option<Outline> {
    let entity = button(app, Target::Row(row));
    app.world().get::<Outline>(entity).copied()
}

fn inset_cursor() -> Outline {
    Outline::new(px(1), px(-1), ScreenStyle::default().selected)
}

fn fill(app: &mut App, row: usize) -> Color {
    let entity = button(app, Target::Row(row));
    let background = app.world().get::<BackgroundColor>(entity);
    background.expect("a row has one").0
}

/// The value the menu model holds for the row, not the drawn text, which
/// `texts_of` reads.
fn value_shown(app: &mut App, row: usize) -> String {
    let rows = app.world().resource::<Screen<TestAction>>().menu.rows();
    rows[row].value.clone()
}

type Drawn = (
    Option<Node>,
    Option<String>,
    Option<TextColor>,
    Option<BackgroundColor>,
    Option<Visibility>,
    Option<Outline>,
);

/// What the screen is made of, node by node.
fn drawn(app: &mut App) -> Vec<Drawn> {
    let screen = root(app);
    let world = app.world();
    tree(app, screen)
        .into_iter()
        .map(|node| {
            (
                world.get::<Node>(node).cloned(),
                world.get::<Text>(node).map(|text| text.0.clone()),
                world.get::<TextColor>(node).copied(),
                world.get::<BackgroundColor>(node).copied(),
                world.get::<Visibility>(node).copied(),
                world.get::<Outline>(node).copied(),
            )
        })
        .collect()
}

#[test]
fn a_row_with_an_unmet_condition_is_grey_and_says_why() {
    let scratch = Scratch::new("grey_row_looks");
    let mut app = grey_app(&scratch);
    assert_eq!(
        [0, 1, 2].map(|row| is_grey(&mut app, row)),
        [false, true, false]
    );
    let said = ["Sun shadows", REASON, "<", "Low", ">"];
    assert_eq!(texts_of(&mut app, 1), said);
    assert_eq!(texts_of(&mut app, 0), ["Golden light", "<", "On", ">"]);
    let dim = ScreenStyle::default().dim;
    assert!(
        text_colours(&mut app, 1)
            .iter()
            .all(|&colour| colour == dim)
    );
    assert_eq!(arrows_visibility(&mut app, 1), [Visibility::Hidden; 2]);
    assert_eq!(arrows_visibility(&mut app, 0), [Visibility::Inherited; 2]);
}

#[test]
fn keys_rest_on_a_grey_row_without_a_fill_and_change_nothing() {
    let scratch = Scratch::new("grey_row_keys");
    let mut app = screen_app(&scratch);
    register_light_rows(&mut app);
    only_with_light_off(&mut app, "shadows", REASON);
    collect_game_values(&mut app);
    open(&mut app);
    keyboard_game_tab(&mut app);
    assert_eq!(cursor(&mut app, 1), None);
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(cursor(&mut app, 1), Some(inset_cursor()));
    assert!(banded(&mut app).is_empty());
    // One direction only: Left after Right would undo a change.
    use KeyCode::{ArrowRight, Delete, Enter};
    taps(&mut app, &[ArrowRight, Enter, Delete]);
    assert_eq!(value_shown(&mut app, 1), "Low");
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(cursor(&mut app, 1), None);
    assert_eq!(banded(&mut app), [2]);
    // Down to Apply: nothing was staged for the grey row.
    taps(&mut app, &[KeyCode::ArrowDown, Enter]);
    assert!(game_value_messages(&mut app).is_empty());
}

#[test]
fn the_first_and_the_last_row_can_be_grey_too() {
    let scratch = Scratch::new("grey_row_ends");
    let mut app = screen_app(&scratch);
    register_light_rows(&mut app);
    for key in ["light", "shadows", "haze"] {
        only_when(&mut app, key, RowId::VSync, "off", REASON);
    }
    open(&mut app);
    keyboard_game_tab(&mut app);
    // The tab opens on its first row, grey as it is.
    for row in 0..3 {
        assert!(is_grey(&mut app, row), "row {row}");
        assert_eq!(cursor(&mut app, row), Some(inset_cursor()), "row {row}");
        tap(&mut app, KeyCode::ArrowRight);
        tap(&mut app, KeyCode::ArrowDown);
    }
    let values = [0, 1, 2].map(|row| value_shown(&mut app, row));
    assert_eq!(values, ["On", "Low", "Thin"]);
}

#[test]
fn the_other_row_changed_by_key_makes_the_row_normal_at_once() {
    let scratch = Scratch::new("grey_row_by_key");
    scratch.put("game.shadows = high\n");
    let mut app = grey_app(&scratch);
    assert_eq!(value_shown(&mut app, 1), "High");
    key(&mut app, KeyCode::ArrowRight, ButtonState::Pressed);
    app.update();
    assert!(!is_grey(&mut app, 1), "in the frame of the key");
    assert_eq!(texts_of(&mut app, 1), ["Sun shadows", "<", "High", ">"]);
    assert_eq!(arrows_visibility(&mut app, 1), [Visibility::Inherited; 2]);
    key(&mut app, KeyCode::ArrowRight, ButtonState::Released);
    app.update();
    tap(&mut app, KeyCode::ArrowLeft);
    assert!(is_grey(&mut app, 1));
    assert_eq!(value_shown(&mut app, 1), "High");
}

#[test]
fn the_other_row_changed_by_pointer_makes_the_row_normal_at_once() {
    let scratch = Scratch::new("grey_row_by_pointer");
    let mut app = grey_app(&scratch);
    click(
        &mut app,
        Target::Step {
            row: 0,
            forward: true,
        },
    );
    assert!(!is_grey(&mut app, 1));
}

#[test]
fn a_click_on_a_grey_rows_arrow_changes_nothing() {
    let scratch = Scratch::new("grey_row_arrow_click");
    let mut app = grey_app(&scratch);
    // One arrow only: the other one would undo a change.
    let forward = Target::Step {
        row: 1,
        forward: true,
    };
    click(&mut app, forward);
    // The click reached the screen: it selected the row.
    assert_eq!(cursor(&mut app, 1), Some(inset_cursor()));
    assert_eq!(value_shown(&mut app, 1), "Low");
}

fn confirmed(app: &mut App) -> bool {
    let cues = widget_moves(app);
    cues.iter().any(|cue| cue.kind == MenuMove::Confirm)
}

#[test]
fn a_click_on_a_grey_row_confirms_nothing() {
    let scratch = Scratch::new("grey_row_click_cue");
    let mut app = grey_app(&scratch);
    watch_widgets(&mut app);
    // From the first row, so that the click moves the selection, which is what
    // makes a click on a row count as accepted.
    click(&mut app, Target::Row(1));
    assert_eq!(cursor(&mut app, 1), Some(inset_cursor()));
    assert!(!confirmed(&mut app));
    // A click that lights a normal row does confirm, as ever.
    click(&mut app, Target::Row(2));
    assert!(confirmed(&mut app));
}

#[test]
fn the_stored_value_outlasts_apply_back_and_a_restart() {
    let scratch = Scratch::new("grey_row_stored");
    scratch.put("game.shadows = high\n");
    let mut app = grey_app(&scratch);
    use KeyCode::{ArrowDown, ArrowRight, Enter, Escape};
    taps(
        &mut app,
        &[
            ArrowDown, ArrowRight, ArrowDown, ArrowRight, ArrowDown, Enter,
        ],
    );
    tap(&mut app, Escape);
    let file = scratch.text();
    assert!(file.contains("game.shadows = high"), "{file}");
    assert!(file.contains("game.haze = thick"), "{file}");
    drop(app);
    let mut reloaded = grey_app(&scratch);
    assert!(is_grey(&mut reloaded, 1));
    assert_eq!(value_shown(&mut reloaded, 1), "High");
}

#[test]
fn a_preset_still_sets_a_grey_row_on_another_tab() {
    let scratch = Scratch::new("grey_row_preset");
    let plugin = plugin_for_test(&scratch)
        .graphics_preset_values("High", &[("shadows", "high")])
        .screen(ScreenStyle::default());
    let mut app = screen_app_with(plugin);
    let mut rows = app.world_mut().resource_mut::<GameRows>();
    rows.register_game_row(light_row()).expect("a good row");
    rows.register_graphics_row(shadows_row())
        .expect("a good row");
    only_with_light_off(&mut app, "shadows", REASON);
    open(&mut app);
    keyboard_graphics_tab(&mut app);
    assert!(is_grey(&mut app, 1));
    use KeyCode::{ArrowDown, ArrowRight, Enter};
    taps(&mut app, &[ArrowRight, ArrowRight]);
    assert!(is_grey(&mut app, 1));
    assert_eq!(value_shown(&mut app, 1), "High");
    taps(&mut app, &[ArrowDown, ArrowDown, Enter]);
    app.update();
    let settings = app.world().resource::<Settings>();
    assert_eq!(settings.game_value("shadows"), Some("high"));
}

/// The Game tab opened by the pointer in a 1280x720 window.
fn laid_out_app(scratch: &Scratch, reason: &str) -> App {
    let plugin = plugin_for_test(scratch).screen(ScreenStyle::default());
    let mut app = pointer_app_with(plugin, uvec2(1280, 720));
    register_light_rows(&mut app);
    only_with_light_off(&mut app, "shadows", reason);
    open(&mut app);
    let tab = centre(&mut app, Target::Tab(Tab::Game));
    press_and_release(&mut app, tab);
    app.update();
    app
}

/// Where every row stands, and the grey row's label and value.
fn places(app: &mut App) -> Vec<Rect> {
    let mut places: Vec<Rect> = (0..=4)
        .map(|row| button_bounds(app, Target::Row(row)))
        .collect();
    let parts = shadows_parts(app);
    let label = *parts.first().expect("a label");
    let side = *parts.last().expect("a value side");
    assert!(app.world().get::<ValueSide>(side).is_some());
    let value = app.world().get::<Children>(side).expect("three parts")[1];
    places.extend([bounds(app, label), bounds(app, value)]);
    places
}

fn shadows_parts(app: &mut App) -> Vec<Entity> {
    let row = button(app, Target::Row(1));
    app.world().get::<Children>(row).expect("parts").to_vec()
}

#[test]
fn a_grey_row_keeps_every_height_and_place_however_long_its_reason() {
    let long = "Only with Golden light off, ".repeat(10);
    for (name, reason) in [("short", REASON), ("long", long.as_str())] {
        let scratch = Scratch::new(&format!("grey_row_places_{name}"));
        let mut app = laid_out_app(&scratch, reason);
        assert!(is_grey(&mut app, 1));
        let grey = places(&mut app);
        let [_, room, side] = shadows_parts(&mut app)[..] else {
            panic!("a label, a reason and a value");
        };
        let (room, side) = (bounds(&app, room), bounds(&app, side));
        assert!(room.max.x <= side.min.x + 0.5, "{room:?} over {side:?}");
        tap(&mut app, KeyCode::ArrowRight);
        app.update();
        assert!(!is_grey(&mut app, 1));
        assert_eq!(places(&mut app), grey, "{name}");
    }
}

#[test]
fn a_grey_row_under_the_pointer_is_neither_filled_nor_lifted_nor_pressed() {
    let scratch = Scratch::new("grey_row_selection_look");
    let style = ScreenStyle {
        motion: quick_motion(),
        selection: Some(crate::SelectionLook {
            raised: lit_fixture(),
            background: Color::srgb(0.2, 0.3, 0.4),
            text: Color::WHITE,
        }),
        ..default()
    };
    let mut app = grey_app_with(plugin_for_test(&scratch).screen(style));
    let row = button(&mut app, Target::Row(1));
    hover(&mut app, Target::Row(1));
    app.update();
    assert_eq!(button(&mut app, Target::Row(1)), row, "no redraw");
    assert_eq!(cursor(&mut app, 1), Some(inset_cursor()));
    assert_eq!(fill(&mut app, 1), Color::NONE);
    assert_eq!(raised_of(&app, row), RaisedNodes::default());
    assert_eq!(visual_child(&app, row), None);
    let dim = ScreenStyle::default().dim;
    assert!(
        text_colours(&mut app, 1)
            .iter()
            .all(|&colour| colour == dim)
    );
    let [back, _] = arrows(&mut app, 1);
    for held in [row, back] {
        press(&mut app, held, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(held).is_none());
    }
    hover(&mut app, Target::Row(2));
    assert_eq!(cursor(&mut app, 1), None);
}

#[test]
fn a_games_focus_outline_is_the_grey_rows_cursor() {
    let scratch = Scratch::new("grey_row_focus_outline");
    let focus = Outline::new(px(3), px(2), Color::WHITE);
    let style = ScreenStyle {
        focus_outline: Some(focus),
        ..default()
    };
    let mut app = grey_app_with(plugin_for_test(&scratch).screen(style));
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(cursor(&mut app, 1), Some(focus));
}

#[test]
fn a_selected_grey_row_at_the_end_of_a_long_list_is_seen_in_a_small_window() {
    let scratch = Scratch::new("grey_row_small_window");
    let size = PixelSize {
        width: 640,
        height: 360,
    };
    let plugin = plugin_for_test(&scratch)
        .defaults(Defaults {
            display: DisplaySettings { size, ..default() },
            ..default()
        })
        .screen(ScreenStyle::default());
    let mut app = pointer_app_with(plugin, uvec2(size.width, size.height));
    register_graphics_rows(&mut app, 30);
    let first = RowId::GameRow("gfx.0".into());
    only_when(&mut app, "gfx.29", first, "europe", REASON);
    open(&mut app);
    keyboard_graphics_tab(&mut app);
    // Up from Preset: Back, Apply, the last feature.
    taps(&mut app, &[KeyCode::ArrowUp; 3]);
    app.update();
    app.update();
    assert!(is_grey(&mut app, 30));
    assert_eq!(cursor(&mut app, 30), Some(inset_cursor()));
    let viewport = list_viewport(&mut app);
    let view = bounds(&app, viewport);
    let row = button_bounds(&mut app, Target::Row(30));
    assert!(
        row.min.y >= view.min.y - 1.0 && row.max.y <= view.max.y + 1.0,
        "{row:?} outside {view:?}"
    );
    let above = button_bounds(&mut app, Target::Row(29));
    assert_eq!(row.height(), above.height());
}

#[test]
fn a_met_condition_draws_the_screen_as_no_condition_does() {
    let scratch = Scratch::new("grey_row_met");
    scratch.put("game.light = off\n");
    let mut plain = screen_app(&scratch);
    register_light_rows(&mut plain);
    open(&mut plain);
    keyboard_game_tab(&mut plain);
    let plain = drawn(&mut plain);
    let mut conditioned = grey_app(&scratch);
    assert_eq!(drawn(&mut conditioned), plain);
}

#[test]
fn a_grey_row_stands_still_between_redraws_and_looks_the_same_after_one() {
    let scratch = Scratch::new("grey_row_redraws");
    let mut app = grey_app(&scratch);
    let row = button(&mut app, Target::Row(1));
    let first = drawn(&mut app);
    for _ in 0..3 {
        app.update();
        assert_eq!(button(&mut app, Target::Row(1)), row);
        assert_eq!(drawn(&mut app), first);
    }
    app.world_mut().resource_mut::<ScreenStyle>().row_gap = 7.0;
    app.update();
    assert_ne!(button(&mut app, Target::Row(1)), row, "drawn again");
    assert!(is_grey(&mut app, 1));
    assert_eq!(texts_of(&mut app, 1)[1], REASON);
}

#[test]
fn a_condition_the_screen_cannot_meet_greys_nothing_and_is_warned_once() {
    let scratch = Scratch::new("grey_row_problem");
    let mut app = screen_app(&scratch);
    register_light_rows(&mut app);
    let light = RowId::GameRow("light".into());
    only_when(&mut app, "shadows", light, "dim", REASON);
    let problems = RowConditions::problems::<TestAction>(app.world());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("\"dim\""), "{problems:?}");
    open(&mut app);
    keyboard_game_tab(&mut app);
    assert!(!is_grey(&mut app, 1));
    tap(&mut app, KeyCode::Escape);
    open(&mut app);
    let warned = &app.world().resource::<WarnedProblems>().0;
    assert_eq!(warned.iter().collect::<Vec<_>>(), [&problems[0]]);
}

#[test]
fn rows_without_help_lists_a_grey_row_like_any_other() {
    let scratch = Scratch::new("grey_row_without_help");
    let mut app = screen_app(&scratch);
    register_light_rows(&mut app);
    only_with_light_off(&mut app, "shadows", REASON);
    let missing = rows_without_help::<TestAction>(app.world());
    let shadows = MissingHelp::Row(RowId::GameRow("shadows".into()));
    assert!(missing.contains(&shadows), "{missing:?}");
}
