use super::conditions::is_grey;
use super::*;
use crate::plugin::tooltip::{TooltipBox, TooltipLine, ValueSide};
use crate::values::Defaults;
use crate::{
    MissingHelp, ReduceMotion, RowCondition, RowConditions, RowHelp, RowHelps, RowId,
    rows_without_help,
};

const STEP: Duration = Duration::from_millis(100);
/// Frames after the pointer or a key came to a row with the box not yet due.
const BEFORE_DUE: usize = 3;
/// Frames enough for the box to be due, placed and faded in.
const SETTLE: usize = 10;

const MODE_ABOUT: &str = "How the game takes the screen: a window of its own, a window \
    without a frame that covers the whole monitor, or the monitor for itself alone.";

fn describe(app: &mut App, row: RowId, about: &str, choices: &[(&str, &str)]) {
    let help = RowHelp {
        about: about.into(),
        choices: choices
            .iter()
            .map(|&(value, text)| (value.into(), text.into()))
            .collect(),
    };
    let mut helps = app.world_mut().resource_mut::<RowHelps>();
    helps.describe(row, help).expect("a good description");
}

fn describe_rows(app: &mut App) {
    let modes = [("windowed", "A window."), ("borderless", "No frame.")];
    describe(app, RowId::Mode, MODE_ABOUT, &modes);
    describe(app, RowId::Resolution, "The picture's size.", &[]);
    let vsync = [("on", "Smooth."), ("off", "Fast.")];
    describe(app, RowId::VSync, "Waits for the screen.", &vsync);
    describe(app, RowId::Master, "All sound.", &[]);
    let presets = [("Auto", "Chosen."), ("Low", "Fast."), ("High", "Fine.")];
    describe(app, RowId::Preset, "Overall quality.", &presets);
    describe(app, RowId::Action("jump".into()), "Jumps.", &[]);
}

fn timed_app(scratch: &Scratch, size: UVec2) -> App {
    // The stored display size is what the window gets.
    let display = DisplaySettings {
        size: PixelSize {
            width: size.x,
            height: size.y,
        },
        ..default()
    };
    let plugin = plugin_for_test(scratch)
        .defaults(Defaults {
            display,
            ..default()
        })
        .screen(ScreenStyle::default());
    let mut app = pointer_app_with(plugin, size);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    app
}

/// The described rows on the screen just opened: nothing has been moved or
/// pressed on it.
fn opened_app(scratch: &Scratch, size: UVec2) -> App {
    let mut app = timed_app(scratch, size);
    describe_rows(&mut app);
    open(&mut app);
    app
}

/// The described rows on the open screen, the pointer moved off them all, so
/// that nothing speaks yet.
fn help_app(scratch: &Scratch) -> App {
    help_app_sized(scratch, uvec2(1280, 720))
}

fn help_app_sized(scratch: &Scratch, size: UVec2) -> App {
    let mut app = opened_app(scratch, size);
    app.update();
    move_to(&mut app, vec2(5.0, 5.0));
    app
}

fn wait(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

fn the_box(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    let mut boxes = world.query_filtered::<Entity, With<TooltipBox>>();
    let found: Vec<_> = boxes.iter(world).collect();
    assert!(found.len() <= 1, "more than one box: {found:?}");
    found.first().copied()
}

fn shown_box(app: &mut App) -> Option<Entity> {
    let frame = the_box(app)?;
    let visibility = app.world().get::<Visibility>(frame);
    (visibility != Some(&Visibility::Hidden)).then_some(frame)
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
    let frame = shown_box(app).expect("a box");
    let about = lines(app, frame)[0];
    app.world().get::<TextColor>(about).unwrap().0.alpha()
}

fn value_side(app: &mut App, row: usize) -> Rect {
    let entity = button(app, Target::Row(row));
    let mut pending = vec![entity];
    while let Some(node) = pending.pop() {
        if app.world().get::<ValueSide>(node).is_some() {
            return bounds(app, node);
        }
        pending.extend(app.world().get::<Children>(node).into_iter().flatten());
    }
    panic!("row {row} has no value side");
}

fn assert_in_window_and_off_the_value(app: &mut App, row: usize, window: Vec2) {
    let frame = shown_box(app).expect("a box");
    let area = bounds(app, frame);
    let value = value_side(app, row);
    assert!(
        area.min.cmpge(Vec2::splat(-0.5)).all() && area.max.cmple(window + 0.5).all(),
        "row {row}: {area:?} leaves {window}"
    );
    let covered = area.intersect(value);
    assert!(covered.is_empty(), "row {row}: {area:?} covers {value:?}");
}

fn rest_pointer_on(app: &mut App, target: Target) -> Vec2 {
    let position = centre(app, target);
    move_to(app, position);
    position
}

fn show_tab(app: &mut App, tab: Tab) {
    let position = centre(app, Target::Tab(tab));
    press_and_release(app, position);
    app.update();
}

#[test]
fn a_box_comes_after_the_delay_and_leaves_with_the_pointer() {
    let scratch = Scratch::new("tooltip_delay");
    let mut app = help_app(&scratch);
    rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, BEFORE_DUE);
    assert_eq!(the_box(&mut app), None, "after 300 ms");
    wait(&mut app, 2);
    assert_eq!(says(&mut app), [MODE_ABOUT, "windowed: A window."]);
    move_to(&mut app, vec2(5.0, 5.0));
    assert_eq!(the_box(&mut app), None, "out at once");
}

/// The box stands right of the row, their tops level.
fn assert_box_beside_row(app: &mut App, row: usize) {
    let row = button(app, Target::Row(row));
    let row = bounds(app, row);
    let frame = shown_box(app).expect("a box");
    let area = bounds(app, frame);
    assert!(
        (area.min.x - (row.max.x + 12.0)).abs() < 1.5,
        "{area:?} {row:?}"
    );
    assert!((area.min.y - row.min.y).abs() < 1.5, "{area:?} {row:?}");
}

#[test]
fn opening_settings_speaks_of_the_selected_row_until_the_pointer_moves() {
    let scratch = Scratch::new("tooltip_opening");
    // Wide enough to stand beside a row.
    let mut app = opened_app(&scratch, uvec2(1920, 1080));
    wait(&mut app, BEFORE_DUE);
    assert_eq!(the_box(&mut app), None, "before the delay");
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), [MODE_ABOUT, "windowed: A window."]);
    assert_box_beside_row(&mut app, 0);
    move_to(&mut app, vec2(5.0, 5.0));
    assert_eq!(the_box(&mut app), None);
}

/// No node of the feature: none marked as its own, and nothing under the root
/// but the panel.
fn assert_no_tooltip_nodes(app: &mut App) {
    let world = app.world_mut();
    let mut marked = world.query_filtered::<(), Or<(With<TooltipBox>, With<TooltipLine>)>>();
    assert_eq!(marked.iter(world).count(), 0);
    let screen = world.resource::<Screen<TestAction>>();
    let children = world.get::<Children>(screen.root).expect("a panel");
    assert_eq!(children.to_vec(), [screen.panel]);
}

#[test]
fn a_game_without_descriptions_gets_no_node_for_a_tooltip() {
    let scratch = Scratch::new("tooltip_undescribed");
    let mut app = timed_app(&scratch, uvec2(1280, 720));
    open(&mut app);
    assert_no_tooltip_nodes(&mut app);
    wait(&mut app, SETTLE);
    assert_no_tooltip_nodes(&mut app);
    rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, SETTLE);
    assert_no_tooltip_nodes(&mut app);
}

#[test]
fn the_keys_show_the_selected_rows_box_beside_the_row() {
    let scratch = Scratch::new("tooltip_keys");
    let mut app = help_app_sized(&scratch, uvec2(1920, 1080));
    tap(&mut app, KeyCode::ArrowDown);
    wait(&mut app, BEFORE_DUE - 1);
    assert_eq!(the_box(&mut app), None, "after 300 ms");
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["The picture's size."]);
    assert_box_beside_row(&mut app, 1);
}

#[test]
fn a_resting_pointer_never_takes_the_box_back_from_the_keys() {
    let scratch = Scratch::new("tooltip_keys_over_pointer");
    let mut app = help_app(&scratch);
    rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, SETTLE);
    tap(&mut app, KeyCode::ArrowDown);
    for frame in 0..60 {
        app.update();
        let said = says(&mut app);
        assert!(
            said.is_empty() || said == ["The picture's size."],
            "frame {frame}: {said:?}"
        );
    }
    assert_eq!(says(&mut app), ["The picture's size."]);
}

#[test]
fn a_moved_pointer_takes_the_box_to_itself_from_the_keys() {
    let scratch = Scratch::new("tooltip_pointer_over_keys");
    let mut app = help_app(&scratch);
    tap(&mut app, KeyCode::ArrowDown);
    wait(&mut app, SETTLE);
    let at = rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, SETTLE);
    let frame = shown_box(&mut app).expect("a box");
    let area = bounds(&app, frame);
    assert!((area.min.x - (at.x + 12.0)).abs() < 1.5, "{area:?} {at}");
}

#[test]
fn clicking_an_arrow_keeps_one_box_and_changes_its_second_line() {
    let scratch = Scratch::new("tooltip_arrows");
    let mut app = help_app(&scratch);
    show_tab(&mut app, Tab::Graphics);
    let forward = Target::Step {
        row: 0,
        forward: true,
    };
    rest_pointer_on(&mut app, forward);
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["Overall quality.", "Auto: Chosen."]);
    let first = shown_box(&mut app);
    click_here(&mut app);
    assert_eq!(says(&mut app), ["Overall quality.", "Low: Fast."]);
    assert_eq!(shown_box(&mut app), first);
    click_here(&mut app);
    assert_eq!(says(&mut app), ["Overall quality.", "High: Fine."]);
    assert_eq!(shown_box(&mut app), first);
}

#[test]
fn rows_drawn_again_under_a_resting_pointer_leave_the_box_as_it_is() {
    let scratch = Scratch::new("tooltip_redraw");
    let mut app = help_app(&scratch);
    rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, SETTLE);
    let first = shown_box(&mut app);
    let row = button(&mut app, Target::Row(0));
    app.world_mut().resource_mut::<ScreenStyle>().row_gap = 7.0;
    for frame in 0..4 {
        app.update();
        assert_eq!(shown_box(&mut app), first, "frame {frame}");
    }
    assert_ne!(button(&mut app, Target::Row(0)), row, "drawn again");
}

#[test]
fn a_new_tooltip_colour_paints_the_box_and_draws_no_row_again() {
    let scratch = Scratch::new("tooltip_colour");
    let mut app = help_app(&scratch);
    rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, SETTLE);
    let row = button(&mut app, Target::Row(0));
    let brass = Color::srgb(0.7, 0.5, 0.2);
    app.world_mut()
        .resource_mut::<ScreenStyle>()
        .tooltip_background = Some(brass);
    wait(&mut app, 2);
    let frame = shown_box(&mut app).expect("a box");
    let background = app.world().get::<BackgroundColor>(frame);
    assert_eq!(background, Some(&BackgroundColor(brass)));
    assert_eq!(button(&mut app, Target::Row(0)), row);
}

/// The keys' box of the Mode row, over the back arrow of VSync, where the
/// pointer rests.
fn box_over_an_arrow(scratch: &Scratch) -> (App, Vec2) {
    let mut app = help_app(scratch);
    let back = Target::Step {
        row: 2,
        forward: false,
    };
    let arrow = rest_pointer_on(&mut app, back);
    tap(&mut app, KeyCode::ArrowUp);
    tap(&mut app, KeyCode::ArrowUp);
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app)[0], MODE_ABOUT);
    let frame = shown_box(&mut app).expect("a box");
    let area = bounds(&app, frame);
    assert!(area.contains(arrow), "{area:?} is not over {arrow}");
    (app, arrow)
}

#[test]
fn the_box_takes_no_hover_from_the_row_under_it() {
    let scratch = Scratch::new("tooltip_hover_through");
    let (mut app, arrow) = box_over_an_arrow(&scratch);
    move_to(&mut app, arrow + Vec2::X);
    let screen = app.world().resource::<Screen<TestAction>>();
    assert_eq!(screen.menu.selected(), 2, "VSync was not hovered");
}

#[test]
fn the_box_takes_no_click_from_the_row_under_it() {
    let scratch = Scratch::new("tooltip_click_through");
    let (mut app, _) = box_over_an_arrow(&scratch);
    assert!(shows(&mut app, "on"));
    click_here(&mut app);
    assert!(shows(&mut app, "off"), "VSync was not clicked");
}

#[test]
fn no_box_while_a_key_is_awaited() {
    let scratch = Scratch::new("tooltip_capture");
    let mut app = help_app(&scratch);
    show_tab(&mut app, Tab::Controls);
    let row = rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["Jumps."]);
    press_and_release(&mut app, row);
    assert!(
        app.world()
            .resource::<Screen<TestAction>>()
            .capture
            .is_some()
    );
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None);
}

#[test]
fn the_key_that_ends_a_capture_leaves_the_box_with_the_pointer() {
    let scratch = Scratch::new("tooltip_after_capture");
    let mut app = help_app(&scratch);
    show_tab(&mut app, Tab::Controls);
    let at = rest_pointer_on(&mut app, Target::Row(0));
    press_and_release(&mut app, at);
    app.update();
    tap(&mut app, KeyCode::Escape);
    assert!(
        app.world()
            .resource::<Screen<TestAction>>()
            .capture
            .is_none()
    );
    wait(&mut app, SETTLE);
    let frame = shown_box(&mut app).expect("a box");
    let area = bounds(&app, frame);
    assert!((area.min.x - (at.x + 12.0)).abs() < 1.5, "{area:?} {at}");
}

#[test]
fn no_box_while_a_layer_over_the_screen_holds_the_focus() {
    let scratch = Scratch::new("tooltip_layer");
    let mut app = help_app(&scratch);
    let layer = app.world_mut().spawn_empty().id();
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(layer, FocusCause::Navigated);
    rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None);
    app.world_mut().despawn(layer);
    wait(&mut app, SETTLE);
    assert!(shown_box(&mut app).is_some());
}

#[test]
fn no_box_on_the_keep_or_revert_page() {
    use KeyCode::{ArrowDown, ArrowRight, Enter};
    let scratch = Scratch::new("tooltip_confirm");
    let mut app = help_app(&scratch);
    taps(
        &mut app,
        &[ArrowRight, ArrowDown, ArrowDown, ArrowDown, Enter],
    );
    assert!(app.world().contains_resource::<PendingDisplay>());
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None, "by the keys");
    rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None, "by the pointer");
}

fn scrolled_graphics_app(scratch: &Scratch) -> App {
    const ROWS: usize = 30;
    let mut app = timed_app(scratch, uvec2(1280, 720));
    register_graphics_rows(&mut app, ROWS);
    for index in 0..ROWS {
        let row = RowId::GameRow(format!("gfx.{index}"));
        describe(&mut app, row, &format!("About {index}."), &[]);
    }
    open(&mut app);
    app.update();
    show_tab(&mut app, Tab::Graphics);
    app
}

/// The graphics row under `at`; Preset is row 0, so row `n` is `gfx.{n-1}`.
fn row_at(app: &mut App, at: Vec2) -> usize {
    (1..=30)
        .find(|&row| {
            let entity = button(app, Target::Row(row));
            bounds(app, entity).contains(at)
        })
        .expect("a row under the pointer")
}

#[test]
fn a_scrolled_list_hides_the_box_and_then_speaks_of_the_row_under_the_pointer() {
    let scratch = Scratch::new("tooltip_wheel");
    let mut app = scrolled_graphics_app(&scratch);
    let at = rest_pointer_on(&mut app, Target::Row(5));
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["About 4."]);

    // Too little to bring another row under the pointer.
    trackpad(&mut app, -3.0);
    assert_eq!(the_box(&mut app), None, "a moving list");
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["About 4."]);

    trackpad(&mut app, -120.0);
    assert_eq!(the_box(&mut app), None, "a moving list");
    wait(&mut app, SETTLE);
    let row = row_at(&mut app, at);
    assert!(row > 5, "scrolled to row {row}");
    assert_eq!(says(&mut app), [format!("About {}.", row - 1)]);
}

#[test]
fn no_box_for_a_selected_row_scrolled_out_of_sight() {
    let scratch = Scratch::new("tooltip_out_of_sight");
    let mut app = scrolled_graphics_app(&scratch);
    tap(&mut app, KeyCode::ArrowDown);
    let viewport = list_viewport(&mut app);
    app.world_mut()
        .get_mut::<ScrollPosition>(viewport)
        .unwrap()
        .y = 500.0;
    wait(&mut app, SETTLE);
    assert_eq!(the_box(&mut app), None);
}

#[test]
fn the_pointer_on_the_visible_strip_of_a_row_gets_its_box() {
    let scratch = Scratch::new("tooltip_strip");
    let mut app = scrolled_graphics_app(&scratch);
    let viewport = list_viewport(&mut app);
    let view = bounds(&app, viewport);
    let row = button(&mut app, Target::Row(3));
    let row = bounds(&app, row);
    // All but the row's last 8 pixels go out of sight.
    app.world_mut()
        .get_mut::<ScrollPosition>(viewport)
        .unwrap()
        .y = row.max.y - view.min.y - 8.0;
    app.update();
    let scrolled = button(&mut app, Target::Row(3));
    let middle = bounds(&app, scrolled).center().y;
    assert!(middle < view.min.y, "{middle} is in {view:?}");
    move_to(&mut app, vec2(row.center().x, view.min.y + 4.0));
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["About 2."]);
}

#[test]
fn closing_and_opening_again_brings_no_old_box_or_delay() {
    let scratch = Scratch::new("tooltip_reopen");
    let mut app = help_app(&scratch);
    rest_pointer_on(&mut app, Target::Row(2));
    wait(&mut app, SETTLE);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(the_box(&mut app), None);
    open(&mut app);
    wait(&mut app, BEFORE_DUE);
    assert_eq!(the_box(&mut app), None, "before the delay");
    wait(&mut app, SETTLE);
    // The selected row speaks, not the one the pointer still rests on.
    assert_eq!(says(&mut app), [MODE_ABOUT, "windowed: A window."]);
}

#[test]
fn another_tab_drops_the_box_and_starts_the_delay_again() {
    let scratch = Scratch::new("tooltip_tab");
    let mut app = help_app(&scratch);
    rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, SETTLE);
    tap(&mut app, KeyCode::Tab);
    assert_eq!(the_box(&mut app), None);
    wait(&mut app, BEFORE_DUE - 1);
    assert_eq!(the_box(&mut app), None, "after 300 ms");
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["All sound."]);
}

#[test]
fn the_box_fades_in() {
    let scratch = Scratch::new("tooltip_fade");
    let mut app = help_app(&scratch);
    rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, BEFORE_DUE + 2);
    assert!(alpha(&mut app) < 1.0);
    wait(&mut app, 2);
    assert_eq!(alpha(&mut app), 1.0);
}

#[test]
fn reduce_motion_shows_the_box_without_a_fade() {
    let scratch = Scratch::new("tooltip_no_fade");
    let mut app = help_app(&scratch);
    app.world_mut().resource_mut::<ReduceMotion>().forced = true;
    rest_pointer_on(&mut app, Target::Row(0));
    wait(&mut app, BEFORE_DUE + 2);
    assert_eq!(alpha(&mut app), 1.0);
}

#[test]
fn a_small_or_scaled_window_keeps_the_box_inside_and_off_the_value() {
    let scratch = Scratch::new("tooltip_small");
    for (size, scale) in [(uvec2(640, 360), 1.0), (uvec2(1280, 720), 2.0)] {
        let mut app = timed_app(&scratch, size);
        app.insert_resource(UiScale(scale));
        describe_rows(&mut app);
        open(&mut app);
        app.update();
        for row in 0..3 {
            rest_pointer_on(&mut app, Target::Row(row));
            wait(&mut app, SETTLE);
            assert_in_window_and_off_the_value(&mut app, row, size.as_vec2());
        }
    }
}

/// Makes each logical pixel of the window `scale` physical ones, as a HiDPI
/// monitor does.
fn set_window_scale(app: &mut App, scale: f32) {
    let window = primary_window(app);
    let mut window = app.world_mut().get_mut::<Window>(window).unwrap();
    window.resolution.set_scale_factor_override(Some(scale));
    let mut cameras = app.world_mut().query::<&mut Camera>();
    for mut camera in cameras.iter_mut(app.world_mut()) {
        camera.computed.target_info.as_mut().unwrap().scale_factor = scale;
    }
    app.update();
}

/// With the pointer on a row's left end and a box narrow enough to stand clear
/// of the value there, the box's corner is the gap away on both axes.
fn assert_box_a_gap_from_the_pointer(window_scale: f32, ui_scale: f32) {
    let scratch = Scratch::new("tooltip_scaled_pointer");
    // Physical pixels, 1280x720 of the UI's at either scale of 2.
    let mut app = timed_app(&scratch, uvec2(2560, 1440));
    set_window_scale(&mut app, window_scale);
    app.insert_resource(UiScale(ui_scale));
    app.world_mut().resource_mut::<ScreenStyle>().tooltip_width = 100.0;
    describe(&mut app, RowId::Mode, "Mode.", &[]);
    open(&mut app);
    app.update();
    let per_ui_pixel = window_scale * ui_scale;
    let row = button(&mut app, Target::Row(0));
    let row = bounds(&app, row);
    let pointer = vec2(row.min.x + 4.0 * per_ui_pixel, row.center().y);
    move_to(&mut app, pointer / window_scale);
    wait(&mut app, SETTLE);
    let frame = shown_box(&mut app).expect("a box");
    let corner = bounds(&app, frame).min;
    let wanted = pointer + Vec2::splat(12.0 * per_ui_pixel);
    assert!(
        corner.abs_diff_eq(wanted, 1.5),
        "window x{window_scale}, UI x{ui_scale}: {corner}, not {wanted}"
    );
}

#[test]
fn a_scaled_ui_keeps_the_box_by_the_pointer() {
    assert_box_a_gap_from_the_pointer(1.0, 2.0);
}

#[test]
fn a_hidpi_window_keeps_the_box_by_the_pointer() {
    assert_box_a_gap_from_the_pointer(2.0, 1.0);
}

#[test]
fn rows_without_help_names_every_kind_of_row_and_the_missing_choices() {
    let scratch = Scratch::new("tooltip_missing");
    let plugin = plugin_for_test(&scratch)
        .screen(ScreenStyle::default())
        .reduce_motion_row(true);
    let mut app = app(plugin);
    let mut rows = app.world_mut().resource_mut::<GameRows>();
    rows.register_graphics_row(graphics_row("clouds", "Clouds"))
        .unwrap();
    rows.register_game_row(graphics_row("news", "News"))
        .unwrap();
    describe(&mut app, RowId::Mode, "a", &[("windowed", "b")]);
    describe(&mut app, RowId::VSync, "a", &[]);
    let presets = [("Auto", "b"), ("Low", "b"), ("High", "b")];
    describe(&mut app, RowId::Preset, "a", &presets);
    describe(&mut app, RowId::Master, "a", &[]);
    describe(
        &mut app,
        RowId::GameRow("clouds".into()),
        "a",
        &[("world", "b")],
    );
    describe(&mut app, RowId::Action("jump".into()), "a", &[]);

    let choices = |row, values: &[&str]| MissingHelp::Choices {
        row,
        values: values.iter().map(|&value| value.into()).collect(),
    };
    let row = MissingHelp::Row;
    assert_eq!(
        rows_without_help::<TestAction>(app.world()),
        [
            choices(RowId::Mode, &["borderless", "fullscreen"]),
            row(RowId::Resolution),
            row(RowId::ReduceMotion),
            row(RowId::Volume("music".into())),
            choices(RowId::GameRow("clouds".into()), &["europe"]),
            row(RowId::Action("crouch".into())),
            row(RowId::Action("drive.forward".into())),
            row(RowId::GameRow("news".into())),
        ]
    );
}

#[test]
fn a_description_of_no_row_is_a_problem_warned_of_once() {
    let scratch = Scratch::new("tooltip_problems");
    let mut app = help_app(&scratch);
    describe(&mut app, RowId::GameRow("nowhere".into()), "a", &[]);
    let problems = RowHelps::problems::<TestAction>(app.world());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("nowhere"), "{problems:?}");
    for _ in 0..2 {
        tap(&mut app, KeyCode::Escape);
        open(&mut app);
    }
    let warned = &app.world().resource::<WarnedProblems>().0;
    assert_eq!(warned.iter().collect::<Vec<_>>(), [&problems[0]]);
}

#[test]
fn a_grey_row_shows_its_tooltip_to_the_keys_and_the_pointer() {
    let scratch = Scratch::new("tooltip_grey_row");
    let mut app = timed_app(&scratch, uvec2(1280, 720));
    register_graphics_rows(&mut app, 2);
    let condition = RowCondition {
        row: RowId::GameRow("gfx.0".into()),
        values: vec!["europe".into()],
        reason: "Only in Europe".into(),
    };
    app.world_mut()
        .resource_mut::<RowConditions>()
        .enable_when("gfx.1", condition)
        .expect("a good condition");
    describe(&mut app, RowId::GameRow("gfx.1".into()), "About 1.", &[]);
    open(&mut app);
    app.update();
    show_tab(&mut app, Tab::Graphics);
    // Preset is above the two features.
    assert!(is_grey(&mut app, 2));
    tap(&mut app, KeyCode::ArrowDown);
    tap(&mut app, KeyCode::ArrowDown);
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["About 1."]);
    move_to(&mut app, vec2(5.0, 5.0));
    rest_pointer_on(&mut app, Target::Row(2));
    wait(&mut app, SETTLE);
    assert_eq!(says(&mut app), ["About 1."]);
}
