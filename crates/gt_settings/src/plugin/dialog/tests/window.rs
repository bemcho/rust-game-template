//! Dialogs in a window: laid out, with the input messages that winit sends.

use bevy::input::ButtonState;
use bevy::time::TimeUpdateStrategy;

use super::*;
use crate::plugin::screen::tests::{
    bounds, move_to, pointer_app_with, press_and_release, tap, trackpad,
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

fn answer_bounds(app: &mut App, yes: bool) -> Rect {
    let world = app.world_mut();
    let answer = world
        .query::<(Entity, &DialogAnswer)>()
        .iter(world)
        .find_map(|(entity, answer)| (answer.yes == yes).then_some(entity))
        .expect("an answer");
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
