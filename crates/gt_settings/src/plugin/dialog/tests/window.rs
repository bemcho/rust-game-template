//! Dialogs in a window: laid out, with the input messages that winit sends.

use super::*;
use crate::plugin::screen::tests::{bounds, pointer_app_with, press_and_release, tap};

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

fn button_bounds<Marker: Component>(app: &mut App) -> Rect {
    let world = app.world_mut();
    let button = world
        .query_filtered::<Entity, With<Marker>>()
        .single(world)
        .expect("one such button");
    bounds(app, button)
}

#[test]
fn a_click_on_the_back_button_left_of_delete_goes_back() {
    let style = DialogStyle {
        back_button: Some("Back".into()),
        ..default()
    };
    let (mut app, _) = shown(deletable(2), style, 1.);
    let back = button_bounds::<DialogBack>(&mut app);
    let delete = button_bounds::<DialogDelete>(&mut app);
    assert!(back.max.x <= delete.min.x, "{back:?}, {delete:?}");
    press_and_release(&mut app, back.center());
    assert_eq!(chosen(&app), [DialogChoice::Back]);
}
