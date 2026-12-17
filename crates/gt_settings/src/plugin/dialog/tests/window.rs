//! Dialogs in a window: laid out, with the input messages that winit sends.

use bevy::input::ButtonState;
use bevy::text::LineBreak;
use bevy::time::TimeUpdateStrategy;
use bevy::ui::CalculatedClip;
use bevy::window::PrimaryWindow;

use super::*;
use crate::plugin::raised::LiftVisual;
use crate::plugin::raised::tests::raised_fixture;
use crate::plugin::screen::tests::{
    bounds, click_here, mouse, move_to, pointer_app_with, press_and_release, tap, trackpad,
};
use crate::plugin::tests::key;

fn shown(dialog: Dialog, style: DialogStyle, scale: f32) -> (App, Entity) {
    let mut app = pointer_app_with(DialogPlugin, uvec2(2560, 1800));
    app.init_resource::<Chosen>()
        .add_systems(Update, collect.after(DialogSystems::Input))
        .insert_resource(UiScale(scale));
    let dialog = app.world_mut().spawn((dialog, style)).id();
    app.update();
    app.update();
    (app, dialog)
}

fn deletable(count: usize) -> Dialog {
    let mut rows = rows(count);
    for row in &mut rows {
        row.delete = Some(question());
    }
    Dialog {
        title: "title".into(),
        hint: "hint".into(),
        rows,
        delete_button: Some("Delete".into()),
        ..default()
    }
}

fn answer_node(app: &mut App, yes: bool) -> Entity {
    let world = app.world_mut();
    world
        .query::<(Entity, &DialogAnswer)>()
        .iter(world)
        .find_map(|(entity, answer)| (answer.yes == yes).then_some(entity))
        .expect("an answer")
}

fn answer_bounds(app: &mut App, yes: bool) -> Rect {
    let answer = answer_node(app, yes);
    bounds(app, answer)
}

#[test]
fn the_answers_stand_in_the_styles_order_and_a_click_gives_the_one_it_is_on() {
    for (answers, yes_is_left) in [(AnswerOrder::YesFirst, true), (AnswerOrder::NoFirst, false)] {
        for yes in [true, false] {
            let style = DialogStyle {
                answers,
                ..default()
            };
            let (mut app, _) = shown(deletable(2), style, 1.);
            tap(&mut app, KeyCode::Delete);
            let clicked = answer_bounds(&mut app, yes);
            let other = answer_bounds(&mut app, !yes);
            assert_eq!(clicked.max.x <= other.min.x, yes == yes_is_left);

            press_and_release(&mut app, clicked.center());
            let answer = DialogChoice::Answer {
                row: 0,
                asked: Asked::Delete,
                yes,
            };
            assert_eq!(chosen(&app), [answer], "{answers:?}");
        }
    }
}

fn the_one<Marker: Component>(app: &mut App) -> Entity {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<Marker>>()
        .single(world)
        .expect("one such node")
}

fn bounds_of<Marker: Component>(app: &mut App) -> Rect {
    let node = the_one::<Marker>(app);
    bounds(app, node)
}

#[test]
fn a_click_on_the_back_button_left_of_delete_goes_back() {
    let style = DialogStyle {
        back_button: Some("Back".into()),
        ..default()
    };
    let (mut app, _) = shown(deletable(2), style, 1.);
    let back = bounds_of::<DialogBack>(&mut app);
    let delete = bounds_of::<DialogDelete>(&mut app);
    assert!(back.max.x <= delete.min.x, "{back:?}, {delete:?}");
    press_and_release(&mut app, back.center());
    assert_eq!(chosen(&app), [DialogChoice::Back]);
}

/// What a row and the gap under it take in [`scrolling_style`].
const ROW_STEP: f32 = 48.;
/// The room for a focus outline above the first row and below the last.
const LIST_PADDING: f32 = 8.;

/// Five rows fit the viewport, so a list of ten ends at five steps.
fn scrolling_style() -> DialogStyle {
    DialogStyle {
        list: Node {
            row_gap: px(12),
            padding: UiRect::vertical(px(LIST_PADDING)),
            ..default()
        },
        viewport: Some(Node {
            height: px(244),
            flex_shrink: 0.0,
            ..default()
        }),
        row: Node {
            height: px(36),
            ..default()
        },
        ..default()
    }
}

fn scroll_y(app: &mut App) -> f32 {
    let viewport = the_one::<DialogViewport>(app);
    app.world()
        .get::<ScrollPosition>(viewport)
        .expect("an offset")
        .y
}

fn row_bounds(app: &mut App, dialog: Entity, row: usize) -> Rect {
    let row = drawn_row(app, dialog, row);
    bounds(app, row)
}

fn assert_lit_whole(app: &mut App, dialog: Entity, lit: usize) {
    assert_eq!(cursor(app, dialog), lit);
    let view = bounds_of::<DialogViewport>(app);
    let row = row_bounds(app, dialog, lit);
    let padding = LIST_PADDING * app.world().resource::<UiScale>().0;
    assert!(
        row.min.y >= view.min.y + padding && row.max.y <= view.max.y - padding,
        "row {lit} {row:?} outside {view:?} with padding {padding}"
    );
}

/// The list as it is after the next layout, which applies the new offset.
fn settle(app: &mut App) {
    app.update();
    app.update();
}

#[test]
fn the_keys_show_every_lit_row_whole_to_the_last_and_back() {
    for scale in [1., 2.] {
        let (mut app, dialog) = shown(deletable(10), scrolling_style(), scale);
        let down = (1..10).map(|row| (KeyCode::ArrowDown, row));
        let up = (0..9).rev().map(|row| (KeyCode::ArrowUp, row));
        for (key_code, row) in down.chain(up) {
            let before = scroll_y(&mut app);
            tap(&mut app, key_code);
            assert_lit_whole(&mut app, dialog, row);
            let after = scroll_y(&mut app);
            assert!((after - before).abs() <= ROW_STEP, "{before} to {after}");
            app.update();
            assert_eq!(scroll_y(&mut app), after, "an idle frame");
            if row == 9 {
                assert_eq!(after, 5. * ROW_STEP);
            }
        }
        assert_eq!(scroll_y(&mut app), 0.);

        tap(&mut app, KeyCode::ArrowUp);
        assert_lit_whole(&mut app, dialog, 9);
    }
}

#[test]
fn wheel_travel_adds_up_and_lights_nothing_under_a_resting_pointer() {
    for scale in [1., 2.] {
        let (mut app, dialog) = shown(deletable(10), scrolling_style(), scale);
        let at = row_bounds(&mut app, dialog, 1).center();
        move_to(&mut app, at);
        for (travel, offset) in [
            (-20., 0.),
            (-20., ROW_STEP),
            (20., 0.),
            (-1000., 5. * ROW_STEP),
            (1000., 0.),
            (-1000., 5. * ROW_STEP),
        ] {
            trackpad(&mut app, travel);
            assert_eq!(scroll_y(&mut app), offset, "after {travel}");
            settle(&mut app);
            assert_eq!(scroll_y(&mut app), offset, "idle after {travel}");
            assert_eq!(cursor(&app, dialog), 1);
        }

        tap(&mut app, KeyCode::ArrowDown);
        assert_lit_whole(&mut app, dialog, 2);
        assert_eq!(scroll_y(&mut app), 2. * ROW_STEP);
    }
}

#[test]
fn a_row_removed_while_the_last_is_lit_leaves_the_new_last_row_whole() {
    for scale in [1., 2.] {
        let (mut app, dialog) = shown(deletable(10), scrolling_style(), scale);
        tap(&mut app, KeyCode::ArrowUp);
        assert_lit_whole(&mut app, dialog, 9);

        for (left, offset) in [(9, 4. * ROW_STEP), (3, 0.)] {
            let mut content = app.world_mut().get_mut::<Dialog>(dialog).expect("a dialog");
            content.rows.truncate(left);
            settle(&mut app);
            assert_lit_whole(&mut app, dialog, left - 1);
            assert_eq!(scroll_y(&mut app), offset);
        }
    }
}

#[test]
fn a_question_and_a_changed_row_bring_back_a_lit_row_that_was_scrolled_away() {
    let (mut app, dialog) = shown(deletable(10), scrolling_style(), 1.);
    let at = row_bounds(&mut app, dialog, 1).center();
    move_to(&mut app, at);
    trackpad(&mut app, -1000.);
    tap(&mut app, KeyCode::Delete);
    assert_lit_whole(&mut app, dialog, 1);

    tap(&mut app, KeyCode::Escape);
    trackpad(&mut app, -1000.);
    assert_eq!(scroll_y(&mut app), 5. * ROW_STEP);
    let mut content = app.world_mut().get_mut::<Dialog>(dialog).expect("a dialog");
    content.rows[1].name = "saved".into();
    settle(&mut app);
    assert_lit_whole(&mut app, dialog, 1);
}

#[test]
fn a_question_opens_and_closes_over_a_list_that_stays_where_it_was() {
    let (mut app, dialog) = shown(deletable(10), scrolling_style(), 1.);
    for _ in 0..7 {
        tap(&mut app, KeyCode::ArrowDown);
    }
    for key_code in [KeyCode::Delete, KeyCode::Escape] {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            key(&mut app, key_code, state);
            app.update();
            assert_lit_whole(&mut app, dialog, 7);
            assert_eq!(scroll_y(&mut app), 3. * ROW_STEP, "{key_code:?} {state:?}");
        }
    }
}

#[test]
fn a_resize_leaves_the_lit_row_whole() {
    for scale in [1., 2.] {
        let (mut app, dialog) = shown(deletable(10), scrolling_style(), scale);
        for _ in 0..4 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        assert_eq!(scroll_y(&mut app), 0.);
        let resize = |app: &mut App, height: f32| {
            let viewport = the_one::<DialogViewport>(app);
            let mut node = app.world_mut().get_mut::<Node>(viewport).expect("a node");
            node.height = px(height);
            settle(app);
        };

        resize(&mut app, 244. - ROW_STEP);
        assert_lit_whole(&mut app, dialog, 4);
        assert_eq!(scroll_y(&mut app), ROW_STEP);

        let at = row_bounds(&mut app, dialog, 4).center();
        move_to(&mut app, at);
        trackpad(&mut app, -1000.);
        assert_eq!(scroll_y(&mut app), 6. * ROW_STEP);
        resize(&mut app, 244.);
        assert_lit_whole(&mut app, dialog, 4);
        assert_eq!(scroll_y(&mut app), 4. * ROW_STEP);
    }
}

#[test]
fn a_list_that_fits_does_not_scroll_and_stands_as_it_does_without_a_viewport() {
    for scale in [1., 2.] {
        let style = |viewport: Option<Node>| DialogStyle {
            viewport,
            ..scrolling_style()
        };
        let (mut plain, plain_dialog) = shown(deletable(3), style(None), scale);
        let (mut app, dialog) = shown(deletable(3), style(Some(Node::default())), scale);
        let at = row_bounds(&mut app, dialog, 1).center();
        move_to(&mut app, at);
        trackpad(&mut app, -1000.);
        settle(&mut app);

        assert_eq!(scroll_y(&mut app), 0.);
        assert_eq!(
            bounds_of::<DialogPanel>(&mut app),
            bounds_of::<DialogPanel>(&mut plain)
        );
        for row in 0..3 {
            assert_eq!(
                row_bounds(&mut app, dialog, row),
                row_bounds(&mut plain, plain_dialog, row)
            );
        }
    }
}

#[test]
fn only_the_rows_move_in_a_panel_of_a_bounded_height() {
    for scale in [1., 2.] {
        let mut style = scrolling_style();
        style.panel.max_height = px(400);
        style.viewport = Some(Node::default());
        let (mut app, dialog) = shown(deletable(10), style, scale);
        let fixed_parts = |app: &mut App| {
            [
                bounds_of::<DialogPanel>(app),
                bounds_of::<DialogTitle>(app),
                bounds_of::<DialogHint>(app),
                bounds_of::<DialogDelete>(app),
            ]
        };
        let before = fixed_parts(&mut app);
        let [panel, .., delete] = before;
        assert_eq!(panel.height(), 400. * scale);
        assert!(delete.max.y < panel.max.y, "{delete:?} in {panel:?}");

        tap(&mut app, KeyCode::ArrowUp);
        assert_lit_whole(&mut app, dialog, 9);
        assert!(scroll_y(&mut app) > 0.);
        assert_eq!(fixed_parts(&mut app), before);
    }
}

#[test]
fn a_panel_that_scales_up_as_it_opens_does_not_scroll_to_a_row_that_fits() {
    for scale_from in [0.96, 0.] {
        let style = DialogStyle {
            motion: Motion {
                standard: Duration::from_millis(180),
                scale_from,
                ..default()
            },
            ..scrolling_style()
        };
        let mut app = pointer_app_with(DialogPlugin, uvec2(2560, 1800));
        let frame = Duration::from_millis(30);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(frame));
        let opened = (deletable(10), style, DialogCursor::at(4));
        let dialog = app.world_mut().spawn(opened).id();
        for frame in 0..8 {
            app.update();
            assert_eq!(scroll_y(&mut app), 0., "from {scale_from}, frame {frame}");
        }
        assert_lit_whole(&mut app, dialog, 4);
    }
}

/// [`shown`], with a clock that moves by frames and [`wait`] alone, and collectors
/// of the cues and of the clicks that reach the window.
fn shown_to_a_fast_hand(dialog: Dialog, style: DialogStyle, scale: f32) -> (App, Entity) {
    let (mut app, dialog) = shown(dialog, style, scale);
    let frame = Duration::from_millis(20);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(frame))
        .init_resource::<Moves>()
        .init_resource::<Heard>()
        .add_systems(Update, collect_moves.after(DialogSystems::Input));
    let window = the_one::<PrimaryWindow>(&mut app);
    app.world_mut()
        .entity_mut(window)
        .observe(|_: On<PointerClick>, mut heard: ResMut<Heard>| heard.0 += 1);
    (app, dialog)
}

fn asking(app: &App, dialog: Entity) -> Option<(usize, Asked)> {
    let cursor = app.world().get::<DialogCursor>(dialog);
    cursor.expect("a dialog").asking()
}

/// A dialog that one click made ask its question, and the place of that click: the
/// question's yes stands there now.
fn asked_by_a_click(asked: Asked, scale: f32) -> (App, Entity, Vec2) {
    let mut content = deletable(1);
    content.rows[0].confirm = Some(question());
    if asked == Asked::Pick {
        // The question's one line makes the panel shrink by five, which brings the
        // answers up to where the row was.
        content.hint = "1\n2\n3\n4\n5\n6".into();
    }
    let style = DialogStyle {
        hint_under_title: true,
        ..default()
    };
    let (mut app, dialog) = shown_to_a_fast_hand(content, style, scale);
    let (opener, input) = match asked {
        Asked::Pick => (KeyCode::Enter, row_bounds(&mut app, dialog, 0)),
        Asked::Delete => (KeyCode::Delete, bounds_of::<DialogDelete>(&mut app)),
    };
    let at = click_where_yes_will_stand(&mut app, opener, input);
    assert_eq!(asking(&app, dialog), Some((0, asked)));
    assert!(answer_bounds(&mut app, true).contains(at));
    moves(&mut app);
    (app, dialog, at)
}

/// Clicks on the part of `input` where the yes of the question stands that `opener`
/// asks, and gives the place.
fn click_where_yes_will_stand(app: &mut App, opener: KeyCode, input: Rect) -> Vec2 {
    tap(app, opener);
    let shared = input.intersect(answer_bounds(app, true));
    assert!(shared.size().min_element() > 10., "{opener:?}: {shared:?}");
    tap(app, KeyCode::Escape);
    app.world_mut().resource_mut::<Chosen>().0.clear();

    let at = shared.center();
    press_and_release(app, at);
    at
}

fn answered(asked: Asked, yes: bool) -> DialogChoice {
    DialogChoice::Answer { row: 0, asked, yes }
}

#[test]
fn no_further_click_of_a_burst_answers_the_question_that_the_first_one_asked() {
    for scale in [1., 2.] {
        for asked in [Asked::Delete, Asked::Pick] {
            let (mut app, dialog, at) = asked_by_a_click(asked, scale);
            // Each soon after the one before it, the later two long after the first.
            for slip in [Vec2::ZERO, vec2(4., 4.), vec2(-4., 0.)] {
                wait(&mut app, Duration::from_millis(400));
                press_and_release(&mut app, at + slip);
                assert_eq!(asking(&app, dialog), Some((0, asked)), "{slip}");
                assert!(chosen(&app).is_empty(), "{slip}");
                assert!(moves(&mut app).is_empty(), "a cue, {slip}");
            }
            assert_eq!(app.world().resource::<Heard>().0, 0, "behind the dialog");

            wait_out_a_double_click(&mut app);
            press_and_release(&mut app, at);
            assert_eq!(chosen(&app), [answered(asked, true)]);
        }
    }
}

/// A place on the question's yes that is too far from `at` to count as the same.
fn elsewhere_on_yes(app: &mut App, at: Vec2) -> Vec2 {
    let yes = answer_bounds(app, true);
    let to_the_right = at.x < yes.center().x;
    let x = if to_the_right {
        yes.max.x - 2.
    } else {
        yes.min.x + 2.
    };
    let place = vec2(x, at.y);
    assert!(place.distance(at) > 10., "{at} and {place} on {yes:?}");
    place
}

/// A press at `from`, let go at `to` after more than `held`.
fn press_and_slip(app: &mut App, from: Vec2, held: Duration, to: Vec2) {
    move_to(app, from);
    mouse(app, MouseButton::Left, ButtonState::Pressed);
    wait(app, held);
    move_to(app, to);
    mouse(app, MouseButton::Left, ButtonState::Released);
}

const LONGER_THAN_A_DOUBLE_CLICK: Duration = Duration::from_millis(600);

#[test]
fn a_second_press_in_time_answers_nothing_however_it_is_let_go() {
    for (held, slips) in [
        (LONGER_THAN_A_DOUBLE_CLICK, false),
        (Duration::ZERO, true),
        (LONGER_THAN_A_DOUBLE_CLICK, true),
    ] {
        let (mut app, dialog, at) = asked_by_a_click(Asked::Delete, 1.);
        let slipped = elsewhere_on_yes(&mut app, at);
        let to = if slips { slipped } else { at };
        press_and_slip(&mut app, at, held, to);
        assert_eq!(asking(&app, dialog), Some((0, Asked::Delete)), "{held:?}");
        // The burst goes on from where the button was let go.
        press_and_release(&mut app, to);
        assert_eq!(asking(&app, dialog), Some((0, Asked::Delete)), "{held:?}");
        assert!(chosen(&app).is_empty(), "{held:?}, {slips}");

        wait_out_a_double_click(&mut app);
        press_and_release(&mut app, to);
        assert_eq!(chosen(&app), [answered(Asked::Delete, true)]);
    }
}

#[test]
fn a_press_after_the_time_answers_also_when_it_is_held_and_slips() {
    let (mut app, _, at) = asked_by_a_click(Asked::Delete, 1.);
    let slipped = elsewhere_on_yes(&mut app, at);
    wait_out_a_double_click(&mut app);
    press_and_slip(&mut app, at, LONGER_THAN_A_DOUBLE_CLICK, slipped);
    assert_eq!(chosen(&app), [answered(Asked::Delete, true)]);
}

#[test]
fn a_refused_press_that_slips_off_the_button_refuses_no_later_click() {
    let (mut app, _, at) = asked_by_a_click(Asked::Delete, 1.);
    let beside = Vec2::ONE;
    press_and_slip(&mut app, at, Duration::ZERO, beside);
    wait_out_a_double_click(&mut app);
    press_and_slip(&mut app, beside, Duration::ZERO, at);
    assert!(chosen(&app).is_empty(), "pressed beside the button");
    press_and_release(&mut app, at);
    assert_eq!(chosen(&app), [answered(Asked::Delete, true)]);
}

/// By hand, as picking sends no click without a press.
#[test]
fn a_refused_press_refuses_no_click_of_another_pointer() {
    let (mut app, _, at) = asked_by_a_click(Asked::Delete, 1.);
    mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
    let mut click = click_event(answer_node(&mut app, true), PointerButton::Primary);
    click.pointer.id = PointerId::Touch(1);
    click.pointer.position = at;
    app.world_mut().trigger(click);
    app.update();
    assert_eq!(chosen(&app), [answered(Asked::Delete, true)]);
}

#[test]
fn right_after_a_double_click_another_button_and_a_key_answer() {
    for scale in [1., 2.] {
        for asked in [Asked::Delete, Asked::Pick] {
            let (mut app, _, at) = asked_by_a_click(asked, scale);
            press_and_release(&mut app, at);
            let no = answer_bounds(&mut app, false).center();
            press_and_release(&mut app, no);
            assert_eq!(chosen(&app), [answered(asked, false)]);

            let (mut app, _, at) = asked_by_a_click(asked, scale);
            press_and_release(&mut app, at);
            tap(&mut app, KeyCode::Enter);
            assert_eq!(chosen(&app), [answered(asked, true)]);
        }
    }
}

#[test]
fn a_double_click_on_a_menu_picks_nothing_in_the_window_that_opens_over_it() {
    for scale in [1., 2.] {
        let style = DialogStyle::default();
        let over = DialogStyle {
            z: style.z + 1,
            ..default()
        };
        let (mut app, menu) = shown_to_a_fast_hand(deletable(2), style, scale);
        let at = row_bounds(&mut app, menu, 1).center();
        press_and_release(&mut app, at);
        assert_eq!(chosen(&app), [DialogChoice::Row(1)]);

        let window = app.world_mut().spawn((deletable(2), over)).id();
        settle(&mut app);
        assert!(row_bounds(&mut app, window, 1).contains(at));
        for _ in 0..2 {
            press_and_release(&mut app, at);
            assert_eq!(chosen(&app), [DialogChoice::Row(1)]);
        }

        wait_out_a_double_click(&mut app);
        press_and_release(&mut app, at);
        assert_eq!(chosen(&app), [DialogChoice::Row(1), DialogChoice::Row(1)]);
    }
}

#[test]
fn a_row_that_still_stands_is_picked_as_fast_as_it_is_clicked() {
    let (mut app, dialog) = shown_to_a_fast_hand(deletable(2), DialogStyle::default(), 1.);
    let at = row_bounds(&mut app, dialog, 1).center();
    for clicks in 1..=3 {
        press_and_release(&mut app, at);
        assert_eq!(chosen(&app), vec![DialogChoice::Row(1); clicks]);
    }
}

#[test]
fn an_answer_does_not_look_held_under_a_press_that_will_not_give_it() {
    let (mut app, dialog, _) = asked_by_a_click(Asked::Delete, 1.);
    let mut style = app.world_mut().get_mut::<DialogStyle>(dialog).unwrap();
    style.button_pressed = raised_fixture(3.);
    app.update();
    let yes = answer_node(&mut app, true);
    let press_looks_held = |app: &mut App| {
        mouse(app, MouseButton::Left, ButtonState::Pressed);
        let held = app.world().get::<Pressed>(yes).is_some();
        mouse(app, MouseButton::Left, ButtonState::Released);
        held
    };
    assert!(!press_looks_held(&mut app));
    wait_out_a_double_click(&mut app);
    assert!(press_looks_held(&mut app));
}

/// The gap between a row's text and its Delete in [`on_row_style`].
const ROW_GAP: f32 = 16.;

/// A list of names and details, 38 px a row, with Delete on the lit one.
fn on_row_style() -> DialogStyle {
    DialogStyle {
        delete_place: DeletePlace::OnLitRow,
        row: Node {
            min_height: px(38),
            align_items: AlignItems::Center,
            column_gap: px(ROW_GAP),
            padding: UiRect::horizontal(px(20)),
            border: UiRect::all(px(1)),
            ..default()
        },
        name: Some(Node {
            width: px(72),
            flex_shrink: 0.0,
            ..default()
        }),
        ..default()
    }
}

fn with_details(mut dialog: Dialog) -> Dialog {
    for row in &mut dialog.rows {
        row.detail = "Month 1, day 19".into();
    }
    dialog
}

fn delete_on_row(app: &mut App, row: usize) -> Entity {
    let world = app.world_mut();
    world
        .query::<(Entity, &DialogDelete)>()
        .iter(world)
        .find_map(|(entity, button)| (button.row == Some(row)).then_some(entity))
        .expect("a Delete on the row")
}

fn delete_bounds(app: &mut App, row: usize) -> Rect {
    let button = delete_on_row(app, row);
    bounds(app, button)
}

/// The pointer goes in a straight line and in small steps, as a hand moves it.
fn glide(app: &mut App, from: Vec2, to: Vec2) {
    const STEPS: u8 = 30;
    for step in 0..=STEPS {
        move_to(app, from.lerp(to, f32::from(step) / f32::from(STEPS)));
    }
}

#[test]
fn a_pointer_that_crossed_other_rows_deletes_the_row_it_stopped_on() {
    for scale in [1., 1.25] {
        for (row, answers) in [(0, AnswerOrder::YesFirst), (2, AnswerOrder::NoFirst)] {
            let style = DialogStyle {
                answers,
                ..on_row_style()
            };
            let (mut app, dialog) = shown(with_details(deletable(4)), style, scale);
            let first = row_bounds(&mut app, dialog, 0);
            let start = vec2(first.min.x + 5., first.center().y);
            let button = delete_bounds(&mut app, row).center();
            glide(&mut app, start, button);
            assert_eq!(cursor(&app, dialog), row);
            click_here(&mut app);
            assert_eq!(asking(&app, dialog), Some((row, Asked::Delete)));
            assert!(chosen(&app).is_empty(), "the row was picked");

            let yes = answer_bounds(&mut app, true).center();
            press_and_release(&mut app, yes);
            let deleted = DialogChoice::Answer {
                row,
                asked: Asked::Delete,
                yes: true,
            };
            assert_eq!(chosen(&app), [deleted]);
        }
    }
}

/// Where a click lands on row 1 of a dialog whose lit row is row 1, and whether it
/// lands on the row's Delete.
fn click_on_row_1(place: impl Fn(Rect) -> Vec2, on_delete: bool) {
    let content = with_details(deletable(2));
    let (mut app, dialog) = shown_to_a_fast_hand(content, on_row_style(), 1.);
    let button = delete_bounds(&mut app, 1);
    let at = place(button);
    move_to(&mut app, at);
    moves(&mut app);
    click_here(&mut app);
    let (asked, picked) = if on_delete {
        (Some((1, Asked::Delete)), vec![])
    } else {
        (None, vec![DialogChoice::Row(1)])
    };
    assert_eq!(asking(&app, dialog), asked, "at {at} of {button:?}");
    assert_eq!(chosen(&app), picked, "at {at} of {button:?}");
    assert_eq!(moves(&mut app), [MenuMove::Confirm], "one input at {at}");
}

#[test]
fn a_click_on_a_rows_delete_asks_and_one_beside_it_picks() {
    click_on_row_1(|button| button.center(), true);
    click_on_row_1(|button| vec2(button.min.x + 1., button.center().y), true);
    click_on_row_1(|button| vec2(button.min.x - 1., button.center().y), false);
    click_on_row_1(|button| vec2(button.center().x, button.min.y - 1.), false);
    // On the detail.
    click_on_row_1(|button| vec2(button.min.x - 40., button.center().y), false);
}

#[test]
fn a_disabled_row_that_can_be_deleted_is_deleted_by_its_button_and_picks_nothing() {
    let mut content = with_details(deletable(3));
    content.rows[1].enabled = false;
    let (mut app, dialog) = shown_to_a_fast_hand(content, on_row_style(), 1.);
    let button = delete_bounds(&mut app, 1);
    move_to(&mut app, vec2(button.min.x - 40., button.center().y));
    assert_eq!(cursor(&app, dialog), 1);
    click_here(&mut app);
    assert!(chosen(&app).is_empty() && asking(&app, dialog).is_none());

    wait_out_a_double_click(&mut app);
    press_and_release(&mut app, button.center());
    assert_eq!(asking(&app, dialog), Some((1, Asked::Delete)));
}

#[test]
fn a_row_that_cannot_be_deleted_has_no_button_and_its_whole_width_picks() {
    let mut content = with_details(deletable(2));
    content.rows[1].delete = None;
    let (mut app, dialog) = shown_to_a_fast_hand(content, on_row_style(), 1.);
    let lit_button = delete_bounds(&mut app, 0);
    let row = row_bounds(&mut app, dialog, 1);
    press_and_release(&mut app, vec2(lit_button.center().x, row.center().y));
    assert_eq!(chosen(&app), [DialogChoice::Row(1)]);
    let world = app.world_mut();
    let buttons = world.query::<&DialogDelete>().iter(world).count();
    assert_eq!(buttons, 1);
}

#[test]
fn a_rows_delete_ticks_once_and_keeps_its_row_lit() {
    let (mut app, dialog) = shown_to_a_fast_hand(with_details(deletable(2)), on_row_style(), 1.);
    crate::plugin::tests::watch_widgets(&mut app);
    let row = drawn_row(&mut app, dialog, 1);
    let button = delete_bounds(&mut app, 1);
    let delete = delete_on_row(&mut app, 1);
    let entered = |widget| {
        vec![WidgetMoved {
            widget,
            kind: MenuMove::Hover,
        }]
    };

    move_to(&mut app, vec2(button.min.x - 40., button.center().y));
    assert_eq!(moves(&mut app), [MenuMove::Hover]);
    assert_eq!(crate::plugin::tests::widget_moves(&mut app), entered(row));
    for nudge in [0., 2., 4.] {
        move_to(&mut app, button.center() + vec2(nudge, 0.));
        let first = nudge == 0.;
        let tick = if first { vec![MenuMove::Hover] } else { vec![] };
        assert_eq!(moves(&mut app), tick, "{nudge}");
        let cue = if first { entered(delete) } else { vec![] };
        assert_eq!(crate::plugin::tests::widget_moves(&mut app), cue, "{nudge}");
        assert_eq!(cursor(&app, dialog), 1);
    }
}

#[test]
fn a_double_click_on_a_rows_delete_answers_nothing_where_yes_comes() {
    for scale in [1., 1.25] {
        let mut content = deletable(1);
        // The question's one line makes the panel shrink by three, and its answers
        // come in under the list: yes stands where the row's Delete was.
        content.hint = "1\n2\n3\n4".into();
        let style = DialogStyle {
            answers: AnswerOrder::NoFirst,
            hint_under_title: true,
            buttons: Node {
                justify_content: JustifyContent::FlexEnd,
                ..default()
            },
            ..on_row_style()
        };
        let (mut app, dialog) = shown_to_a_fast_hand(content, style, scale);
        let button = delete_bounds(&mut app, 0);
        let at = click_where_yes_will_stand(&mut app, KeyCode::Delete, button);
        assert_eq!(asking(&app, dialog), Some((0, Asked::Delete)));
        press_and_release(&mut app, at);
        assert_eq!(asking(&app, dialog), Some((0, Asked::Delete)), "{scale}");
        assert!(chosen(&app).is_empty(), "{scale}");

        wait_out_a_double_click(&mut app);
        press_and_release(&mut app, at);
        assert_eq!(chosen(&app), [answered(Asked::Delete, true)]);
    }
}

/// The press bubbles from a row's Delete to its row, and only the Delete judges it.
#[test]
fn a_double_click_asks_nothing_of_a_rows_delete_that_came_under_it() {
    let content = with_details(deletable(2));
    // The first click acts on a button of a window that then closes, and one like
    // it opens in its place: the Delete of its lit row stands under the pointer.
    let (mut app, closing) = shown_to_a_fast_hand(content.clone(), on_row_style(), 1.);
    let at = delete_bounds(&mut app, 0).center();
    press_and_release(&mut app, at);
    assert_eq!(asking(&app, closing), Some((0, Asked::Delete)));
    app.world_mut().entity_mut(closing).despawn();
    let window = app.world_mut().spawn((content, on_row_style())).id();
    settle(&mut app);
    let button = delete_bounds(&mut app, 0);
    assert!(button.contains(at), "{at} on {button:?}");

    press_and_release(&mut app, at);
    assert!(
        asking(&app, window).is_none(),
        "meant for the window that closed"
    );
    assert!(chosen(&app).is_empty());

    press_and_release(&mut app, vec2(button.min.x - 40., at.y));
    assert_eq!(chosen(&app), [DialogChoice::Row(0)]);
    assert_eq!(asking(&app, window), None);

    wait_out_a_double_click(&mut app);
    press_and_release(&mut app, at);
    assert_eq!(asking(&app, window), Some((0, Asked::Delete)));
}

/// Where every text of the dialog stands, in the order of its entities.
fn text_places(app: &mut App) -> Vec<Rect> {
    let world = app.world_mut();
    let mut texts: Vec<Entity> = world
        .query_filtered::<Entity, With<Text>>()
        .iter(world)
        .collect();
    texts.sort_unstable();
    texts.into_iter().map(|text| bounds(app, text)).collect()
}

#[test]
fn no_text_moves_when_the_light_moves() {
    for scale in [1., 1.25] {
        let (mut app, dialog) = shown(with_details(deletable(3)), on_row_style(), scale);
        let before = text_places(&mut app);
        for row in [1, 2] {
            let detail = row_bounds(&mut app, dialog, row);
            move_to(&mut app, vec2(detail.min.x + 5., detail.center().y));
            settle(&mut app);
            assert_eq!(cursor(&app, dialog), row);
            assert_eq!(text_places(&mut app), before, "row {row} lit at {scale}");
        }
    }
}

/// The node that holds a drawn row's parts: its lifted face, or the row itself.
fn parts_holder(app: &App, row: Entity) -> Entity {
    let children = app.world().get::<Children>(row);
    let children = children.map_or_else(Vec::new, |children| children.to_vec());
    children
        .into_iter()
        .find(|&child| app.world().get::<LiftVisual>(child).is_some())
        .unwrap_or(row)
}

/// The detail's text in row `row`, and the node it is cut off in.
fn detail_of(app: &mut App, dialog: Entity, row: usize) -> (Entity, Entity) {
    let row = drawn_row(app, dialog, row);
    let holder = parts_holder(app, row);
    let parts = app
        .world()
        .get::<Children>(holder)
        .expect("a name and a detail");
    let room = parts[1];
    let texts = app.world().get::<Children>(room).expect("the detail");
    (texts[0], room)
}

/// [`on_row_style`] with a selection, which lifts each row's face off its hit node.
fn lifted_on_row_style() -> DialogStyle {
    DialogStyle {
        selection: Some(crate::SelectionLook {
            raised: raised_fixture(8.),
            background: Color::srgb(0.7, 0.9, 0.9),
            text: Color::BLACK,
        }),
        ..on_row_style()
    }
}

#[test]
fn the_longest_detail_never_touches_the_button() {
    let long = "Month 12, day 30, Dusk, the earlier rules, 59 minutes ago, ".repeat(3);
    let trees = [("flat", on_row_style()), ("lifted", lifted_on_row_style())];
    for (tree, row_style) in trees {
        for linebreak in [LineBreak::NoWrap, LineBreak::WordOrCharacter] {
            for scale in [1., 1.25] {
                let mut content = with_details(deletable(2));
                content.rows[0].detail.clone_from(&long);
                let mut style = DialogStyle {
                    detail_linebreak: linebreak,
                    ..row_style.clone()
                };
                style.panel.width = px(560);
                let (mut app, dialog) = shown(content, style, scale);
                let drawn = drawn_row(&mut app, dialog, 0);
                let lifted = parts_holder(&app, drawn) != drawn;
                assert_eq!(lifted, tree == "lifted", "{tree}: the tree it claims");
                let row = row_bounds(&mut app, dialog, 0);
                let button = delete_bounds(&mut app, 0);
                assert!(
                    row.contains(button.min) && row.contains(button.max),
                    "{tree}: {button:?} in {row:?}"
                );
                let (text, room) = detail_of(&mut app, dialog, 0);
                let room = bounds(&app, room);
                let gap = button.min.x - room.max.x;
                assert!(
                    gap >= ROW_GAP * scale - 1.,
                    "{tree} {linebreak:?} at {scale}: {gap}"
                );
                let words = bounds(&app, text);
                let clip = app.world().get::<CalculatedClip>(text);
                match linebreak {
                    LineBreak::NoWrap => {
                        assert!(words.max.x > button.min.x, "{tree}: the detail is long");
                        let middle = words.center().y;
                        let Some(clip) = clip else {
                            panic!("{tree}: the detail is not cut off")
                        };
                        assert!(clip.contains_point(vec2(room.max.x - 1., middle)));
                        assert!(!clip.contains_point(vec2(room.max.x + 1., middle)));
                        let line = 38. * scale;
                        assert!((row.height() - line).abs() <= 1., "{row:?} is one line");
                    }
                    _ => {
                        assert!(words.max.x <= room.max.x + 1., "{words:?} in {room:?}");
                        assert!(row.height() > 38. * scale + 1., "{row:?} wraps");
                    }
                }
            }
        }
    }
}

#[test]
fn a_rows_delete_is_reached_in_a_scrolled_list() {
    let style = DialogStyle {
        delete_place: DeletePlace::OnLitRow,
        ..scrolling_style()
    };
    let (mut app, dialog) = shown_to_a_fast_hand(deletable(10), style, 1.);
    for _ in 0..7 {
        tap(&mut app, KeyCode::ArrowDown);
    }
    assert_lit_whole(&mut app, dialog, 7);
    let offset = scroll_y(&mut app);
    let button = delete_bounds(&mut app, 7);
    let view = bounds_of::<DialogViewport>(&mut app);
    assert!(view.contains(button.min) && view.contains(button.max));
    press_and_release(&mut app, button.center());
    assert_eq!(asking(&app, dialog), Some((7, Asked::Delete)));
    assert_eq!(scroll_y(&mut app), offset);
}

#[test]
fn in_a_row_of_buttons_each_has_its_delete_at_its_right_end() {
    let content = Dialog {
        direction: DialogDirection::Row,
        ..deletable(2)
    };
    let style = DialogStyle {
        delete_place: DeletePlace::OnLitRow,
        ..default()
    };
    let (mut app, dialog) = shown_to_a_fast_hand(content, style, 1.);
    let [first, second] = [0, 1].map(|row| row_bounds(&mut app, dialog, row));
    assert!(first.max.x <= second.min.x, "side by side");
    let button = delete_bounds(&mut app, 1);
    assert!(second.contains(button.min) && second.contains(button.max));
    // Straight onto the button of a row that is not lit: the move lights the row,
    // and the click a frame later finds its button.
    press_and_release(&mut app, button.center());
    assert_eq!(asking(&app, dialog), Some((1, Asked::Delete)));
}
