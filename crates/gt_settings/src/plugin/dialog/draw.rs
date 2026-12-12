//! What a dialog shows: its tree, the lit row and answer, and the hiding under
//! the settings screen.

use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed};

use super::super::hover::CursorHover;
use super::super::motion::{MotionClock, Tween};
use super::super::raised::{HeldBy, RaisedNode, paint_outline};
use super::top_dialog;
use super::{
    Dialog, DialogAnswer, DialogCursor, DialogDelete, DialogHint, DialogPanel, DialogRowNode,
    DialogStyle, DialogTitle, TextLook,
};
use crate::dialog::{Asked, DialogDirection, DialogRow, Question};
use crate::plugin::{HoverItem, Hoverable, SettingsOpen};

/// What a dialog's children show of its question: put on the root when they
/// were built, so that a question opening or closing builds them again.
#[derive(Component)]
pub(super) struct Drawn {
    asking: Option<(usize, Asked)>,
}

/// Builds a dialog's children afresh when the dialog, its style or its question
/// changed.
pub(super) fn draw_dialogs(
    mut commands: Commands,
    mut dialogs: Query<(Entity, Ref<Dialog>, Ref<DialogStyle>, &mut DialogCursor)>,
    drawn: Query<&Drawn>,
) {
    for (root, dialog, style, mut cursor) in &mut dialogs {
        // The game may have shortened the rows in this very frame.
        let mut state = cursor.0;
        // A row may have lost its question after it was asked.
        if state.fit(&dialog.rows) {
            cursor.set_if_neq(DialogCursor(state));
        }
        let question = state.question(&dialog.rows);
        let asking = state.asking();
        let drawn_asking = drawn.get(root).ok().map(|drawn| drawn.asking);
        if !dialog.is_changed() && !style.is_changed() && drawn_asking == Some(asking) {
            continue;
        }
        commands
            .entity(root)
            .despawn_children()
            .with_children(|root_node| spawn_panel(root_node, root, &dialog, &style, question))
            .insert(Drawn { asking });
    }
}

fn spawn_panel(
    root_node: &mut ChildSpawnerCommands,
    root: Entity,
    dialog: &Dialog,
    style: &DialogStyle,
    question: Option<&Question>,
) {
    let panel = (
        DialogPanel,
        style.panel.clone(),
        BorderColor::all(style.panel_border),
        BackgroundColor(style.panel_background),
    );
    root_node.spawn(panel).with_children(|panel| {
        let title = question.map_or(&dialog.title, |question| &question.text);
        let heading = style.heading_font.as_ref().or(style.font.as_ref());
        panel.spawn((DialogTitle, text(title, &style.title, heading)));
        if style.hint_under_title {
            spawn_hint(panel, dialog, style, question);
        }
        spawn_list(panel, root, dialog, style);
        if !style.hint_under_title {
            spawn_hint(panel, dialog, style, question);
        }
        spawn_buttons(panel, root, dialog, style, question);
    });
}

/// The hint, or the question's while one is asked; nothing when it is empty.
fn spawn_hint(
    panel: &mut ChildSpawnerCommands,
    dialog: &Dialog,
    style: &DialogStyle,
    question: Option<&Question>,
) {
    let hint = question.map_or(&dialog.hint, |question| &question.hint);
    if !hint.is_empty() {
        panel.spawn((DialogHint, text(hint, &style.hint, style.font.as_ref())));
    }
}

fn spawn_list(
    panel: &mut ChildSpawnerCommands,
    root: Entity,
    dialog: &Dialog,
    style: &DialogStyle,
) {
    let flex_direction = match dialog.direction {
        DialogDirection::Column => FlexDirection::Column,
        DialogDirection::Row => FlexDirection::Row,
    };
    let list = Node {
        flex_direction,
        ..style.list.clone()
    };
    panel.spawn(list).with_children(|list| {
        for (row, content) in dialog.rows.iter().enumerate() {
            let node = (
                DialogRowNode { dialog: root, row },
                CursorHover(Hoverable {
                    live: content.enabled,
                    ..Hoverable::new(root, row as u32 + 3)
                }),
                style.row.clone(),
                BorderColor::all(style.row_border),
                BackgroundColor(style.row_background),
            );
            list.spawn(node)
                .with_children(|line| spawn_row_texts(line, content, style));
        }
    });
}

/// A row's words: the name and, when the style lines names up, the detail.
fn spawn_row_texts(line: &mut ChildSpawnerCommands, row: &DialogRow, style: &DialogStyle) {
    let color = if row.enabled {
        style.row_text.color
    } else {
        style.dim
    };
    let look = TextLook {
        color,
        ..style.row_text.clone()
    };
    let body = style.font.as_ref();
    let Some(name) = &style.name else {
        line.spawn((text(&row.name, &look, body), Pickable::IGNORE));
        return;
    };
    line.spawn((text(&row.name, &look, body), name.clone(), Pickable::IGNORE));
    let detail = TextLook {
        layout: TextLayout::no_wrap(),
        ..look
    };
    let Some(mono) = style.mono_font.as_ref() else {
        line.spawn((text(&row.detail, &detail, body), Pickable::IGNORE));
        return;
    };
    line.spawn((text("", &detail, body), Pickable::IGNORE))
        .with_children(|spans| {
            let mut remaining = row.detail.as_str();
            // ASCII digits cannot occur inside a multibyte character.
            for run in row
                .detail
                .as_bytes()
                .chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit())
            {
                let (content, rest) = remaining.split_at(run.len());
                remaining = rest;
                let font = if run[0].is_ascii_digit() {
                    Some(mono)
                } else {
                    body
                };
                spans.spawn((
                    TextSpan::new(content),
                    text_font(&detail, font),
                    TextColor(color),
                    Pickable::IGNORE,
                ));
            }
        });
}

/// The buttons under the list: the question's two answers while one is asked,
/// else the delete button while a row may be deleted.
fn spawn_buttons(
    panel: &mut ChildSpawnerCommands,
    root: Entity,
    dialog: &Dialog,
    style: &DialogStyle,
    question: Option<&Question>,
) {
    let asks = dialog
        .rows
        .iter()
        .any(|row| row.confirm.is_some() || row.delete.is_some());
    if dialog.delete_button.is_none() && !asks {
        return;
    }
    panel.spawn(style.buttons.clone()).with_children(|buttons| {
        if let Some(question) = question {
            let yes = DialogAnswer {
                dialog: root,
                yes: true,
            };
            let no = DialogAnswer {
                dialog: root,
                yes: false,
            };
            spawn_button(
                buttons,
                (yes, CursorHover(Hoverable::new(root, 1))),
                &question.yes,
                style,
            );
            spawn_button(
                buttons,
                (no, CursorHover(Hoverable::new(root, 2))),
                &question.no,
                style,
            );
        } else if let Some(word) = &dialog.delete_button
            && dialog.rows.iter().any(|row| row.delete.is_some())
        {
            // Hovering lights it: it has no cursor of its own, and the row it
            // deletes stays lit.
            let delete = (DialogDelete { dialog: root }, Hoverable::new(root, 0));
            spawn_button(buttons, delete, word, style);
        }
    });
}

fn spawn_button(
    buttons: &mut ChildSpawnerCommands,
    marker: impl Bundle,
    word: &str,
    style: &DialogStyle,
) {
    let button = (
        marker,
        style.button.clone(),
        BorderColor::all(style.button_border),
        BackgroundColor(style.button_background),
    );
    let font = style.button_font.as_ref().or(style.font.as_ref());
    let label = (text(word, &style.button_text, font), Pickable::IGNORE);
    buttons.spawn(button).with_child(label);
}

fn text(content: &str, look: &TextLook, handle: Option<&Handle<Font>>) -> impl Bundle {
    (
        Text::new(content),
        text_font(look, handle),
        TextColor(look.color),
        look.layout,
    )
}

fn text_font(look: &TextLook, handle: Option<&Handle<Font>>) -> TextFont {
    let mut font = TextFont::from_font_size(look.size);
    if let Some(handle) = handle {
        font = font.with_font(handle.clone());
    }
    font
}

/// The delete button, which the pointer lights.
type DeleteButton = (
    Entity,
    &'static DialogDelete,
    &'static Hoverable,
    &'static mut BackgroundColor,
);

/// Lights the row under the cursor and the lit answer, and the delete button
/// while the pointer is over it; the others wear their own background. Nothing
/// is rebuilt, and colors that are right are not written.
pub(super) fn light_dialogs(
    dialogs: Query<(&Dialog, &DialogCursor, &DialogStyle)>,
    hover: Res<HoverItem>,
    mut rows: Query<(Entity, &DialogRowNode, &mut BackgroundColor)>,
    mut answers: Query<(Entity, &DialogAnswer, &mut BackgroundColor), Without<DialogRowNode>>,
    mut deletes: Query<DeleteButton, (Without<DialogRowNode>, Without<DialogAnswer>)>,
    children: Query<&Children>,
    mut inks: Query<&mut TextColor>,
) {
    for (entity, delete, item, mut background) in &mut deletes {
        if let Ok((_, _, style)) = dialogs.get(delete.dialog) {
            let lit = hover.is_over(*item);
            let color = if lit && style.focus_outline.is_none() {
                style.lit_background
            } else {
                style.button_background
            };
            background.set_if_neq(BackgroundColor(color));
            if let Some(lit_text) = style.lit_text.filter(|_| style.focus_outline.is_none()) {
                let ink = if lit {
                    lit_text
                } else {
                    style.button_text.color
                };
                paint_text(entity, ink, &children, &mut inks);
            }
        }
    }
    for (entity, node, mut background) in &mut rows {
        if let Ok((dialog, cursor, style)) = dialogs.get(node.dialog) {
            let lit = node.row == cursor.lit();
            let color = if lit && style.focus_outline.is_none() {
                style.lit_background
            } else {
                style.row_background
            };
            background.set_if_neq(BackgroundColor(color));
            if let Some(lit_text) = style.lit_text.filter(|_| style.focus_outline.is_none())
                && let Some(row) = dialog.rows.get(node.row)
                && row.enabled
            {
                let ink = if lit { lit_text } else { style.row_text.color };
                paint_text(entity, ink, &children, &mut inks);
            }
        }
    }
    for (entity, answer, mut background) in &mut answers {
        if let Ok((_, cursor, style)) = dialogs.get(answer.dialog) {
            let lit = answer.yes == cursor.yes_lit();
            let color = if lit && style.focus_outline.is_none() {
                style.lit_background
            } else {
                style.button_background
            };
            background.set_if_neq(BackgroundColor(color));
            if let Some(lit_text) = style.lit_text.filter(|_| style.focus_outline.is_none()) {
                let ink = if lit {
                    lit_text
                } else {
                    style.button_text.color
                };
                paint_text(entity, ink, &children, &mut inks);
            }
        }
    }
}

type RaisedWidget = (
    Entity,
    Option<&'static DialogRowNode>,
    Option<&'static DialogAnswer>,
    Option<&'static DialogDelete>,
    Option<&'static CursorHover>,
    Option<&'static Hoverable>,
    Has<Pressed>,
    Has<InteractionDisabled>,
    Option<&'static Outline>,
);

type RaisedWidgets = Or<(With<DialogRowNode>, With<DialogAnswer>, With<DialogDelete>)>;

#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct WidgetLooks<'w, 's> {
    raised: Query<'w, 's, RaisedNode>,
    transforms: Query<'w, 's, (&'static mut UiTransform, Option<&'static Tween>)>,
}

pub(super) fn paint_raised(
    dialogs: Query<(Entity, &Dialog, &DialogCursor, &DialogStyle)>,
    panels: Query<(Entity, &ChildOf), With<DialogPanel>>,
    widgets: Query<RaisedWidget, RaisedWidgets>,
    mut looks: WidgetLooks,
    (clock, hover, settings): (MotionClock, Res<HoverItem>, Option<Res<SettingsOpen>>),
    mut commands: Commands,
) {
    let top = top_dialog(
        dialogs
            .iter()
            .map(|(entity, _, _, style)| (entity, style.z)),
    );
    for (entity, parent) in &panels {
        if let Ok((_, _, _, style)) = dialogs.get(parent.parent())
            && let Ok(mut panel) = looks.raised.get_mut(entity)
        {
            panel.paint(&mut commands, &style.raised, style.panel.border_radius);
        }
    }
    for (entity, row, answer, delete, cursor_item, item, pressed, disabled, outline) in &widgets {
        let owner = row
            .map(|r| r.dialog)
            .or_else(|| answer.map(|a| a.dialog))
            .or_else(|| delete.map(|d| d.dialog));
        let Some(owner) = owner else { continue };
        let Ok((_, dialog, cursor, style)) = dialogs.get(owner) else {
            continue;
        };
        let item = item.copied().or_else(|| cursor_item.map(|item| item.0));
        let live = settings.is_none()
            && top == Some(owner)
            && !disabled
            && item.is_some_and(|item| item.live);
        let lit = if let Some(row) = row {
            row.row == cursor.0.lit()
        } else if let Some(answer) = answer {
            answer.yes == cursor.0.yes_lit()
        } else {
            item.is_some_and(|item| hover.is_over(item))
        };
        if let Some(focus) = &style.focus_outline {
            let focus = (live && lit && delete.is_none()).then_some(focus);
            paint_outline(commands.entity(entity), outline, focus);
        }
        let can_delete = delete.is_none()
            || dialog
                .rows
                .get(cursor.0.lit())
                .is_some_and(|row| row.enabled && row.delete.is_some());
        if (!live || !can_delete) && pressed {
            commands.entity(entity).remove::<(Pressed, HeldBy)>();
        }
        let motion = style.motion;
        if let Ok((mut transform, tween)) = looks.transforms.get_mut(entity)
            && (motion.lift_px != 0.0
                || motion.press_px != 0.0
                || tween.is_some()
                || transform.translation.y != px(0))
        {
            let hovered = item.is_some_and(|item| hover.is_over_widget(item));
            let focused = lit && style.focus_outline.is_some() && delete.is_none();
            let target = if pressed {
                motion.press_px
            } else if hovered || focused {
                -motion.lift_px
            } else {
                0.0
            };
            if transform.translation.y != px(target) || tween.is_some() || !live {
                clock.offset(
                    commands.entity(entity),
                    &mut transform,
                    tween,
                    motion,
                    target,
                    live && can_delete,
                );
            }
        }
        if row.is_some() {
            continue;
        }
        let raised = if live && can_delete && pressed && style.button_pressed != Default::default()
        {
            &style.button_pressed
        } else if lit && style.button_lit != Default::default() {
            &style.button_lit
        } else {
            &style.button_raised
        };
        if let Ok(mut node) = looks.raised.get_mut(entity) {
            node.paint(&mut commands, raised, style.button.border_radius);
        }
    }
}

pub(super) fn sample_entrances(
    mut dialogs: Query<(Entity, &DialogStyle, &Tween, &mut BackgroundColor), With<Dialog>>,
    mut panels: Query<(&ChildOf, &mut UiTransform), With<DialogPanel>>,
    clock: MotionClock,
    mut commands: Commands,
) {
    for (entity, style, tween, mut scrim) in &mut dialogs {
        let (progress, done) = if style.motion.standard.is_zero() {
            (1.0, true)
        } else {
            clock.entrance_progress(tween)
        };
        let backdrop = style.backdrop.with_alpha(style.backdrop.alpha() * progress);
        scrim.set_if_neq(BackgroundColor(backdrop));
        for (parent, mut panel) in &mut panels {
            if parent.parent() == entity {
                let mut pose = UiTransform::IDENTITY;
                pose.translation.y = px(style.motion.rise_px * (1.0 - progress));
                pose.scale = Vec2::splat(style.motion.scale_from.lerp(1.0, progress));
                panel.set_if_neq(pose);
                break;
            }
        }
        if done {
            commands.entity(entity).remove::<Tween>();
        }
    }
}

fn paint_text(
    root: Entity,
    ink: Color,
    children: &Query<&Children>,
    inks: &mut Query<&mut TextColor>,
) {
    for entity in children.iter_descendants(root) {
        if let Ok(mut color) = inks.get_mut(entity) {
            color.set_if_neq(TextColor(ink));
        }
    }
}

/// The panel is a covering box, not a backdrop: the settings screen's own panel
/// would leave a dialog's title, rows and hint showing at the edges. The panel
/// goes under the screen and comes back as it was, its row still lit, once the
/// screen closes; the root, and with it the backdrop, stays. Read in
/// `PostUpdate`, before visibility propagates (see its registration), it also
/// catches a dialog built while the screen is up, so such a dialog never shows
/// for a frame.
pub(super) fn hide_dialogs(
    settings: Option<Res<SettingsOpen>>,
    mut panels: Query<&mut Visibility, With<DialogPanel>>,
) {
    let wanted = if settings.is_some() {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut visibility in &mut panels {
        visibility.set_if_neq(wanted);
    }
}

#[cfg(test)]
mod tests {
    use bevy::text::{FontSize, LineBreak};

    use super::super::tests::{cursor, dialog_app, question, rows, tap};
    use super::super::{DialogDefaults, DialogSystems};
    use super::*;
    use crate::plugin::SettingsOpen;

    use crate::plugin::raised::tests::{
        RaisedNodes, cancel, drag_end, lit_fixture, look_of, press, raised_fixture, raised_of,
        release,
    };
    use bevy::ui::Pressed;

    #[test]
    fn raised_default_keeps_stock_nodes() {
        let mut app = dialog_app();
        spawn_with(&mut app, style_dialog(), DialogStyle::default());
        tap(&mut app, KeyCode::Enter);
        let mut nodes = rows_drawn(&mut app);
        nodes.push(panel(&mut app));
        nodes.push(answer(&mut app, true));
        nodes.push(answer(&mut app, false));
        for entity in nodes {
            assert_eq!(raised_of(&app, entity), RaisedNodes::default());
        }
    }

    #[test]
    fn dialog_style_raised_reaches_panel_and_buttons() {
        let style = DialogStyle {
            raised: raised_fixture(9.),
            button_raised: raised_fixture(6.),
            button_lit: lit_fixture(),
            ..themed_style()
        };
        let mut app = dialog_app();
        spawn_with(&mut app, style_dialog(), style.clone());
        tap(&mut app, KeyCode::Enter);
        let panel = panel(&mut app);
        assert_eq!(raised_of(&app, panel), look_of(&style.raised));
        let yes = answer(&mut app, true);
        let no = answer(&mut app, false);
        assert_eq!(raised_of(&app, yes), look_of(&style.button_lit));
        assert_eq!(raised_of(&app, no), look_of(&style.button_raised));
        tap(&mut app, KeyCode::ArrowRight);
        assert_eq!(raised_of(&app, yes), look_of(&style.button_raised));
        assert_eq!(raised_of(&app, no), look_of(&style.button_lit));
    }

    #[test]
    fn dialog_style_raised_explicit_beats_resource() {
        let mut app = dialog_app();
        let style = DialogStyle {
            raised: raised_fixture(9.),
            ..default()
        };
        app.insert_resource(DialogDefaults(style.clone()));
        let root = spawn_with(&mut app, style_dialog(), DialogStyle::default());
        let stock = panel(&mut app);
        assert_eq!(raised_of(&app, stock), RaisedNodes::default());
        app.world_mut().entity_mut(root).insert(style.clone());
        app.update();
        let restyled = panel(&mut app);
        assert_eq!(raised_of(&app, restyled), look_of(&style.raised));
    }

    #[test]
    fn pressed_button_wears_the_pressed_look() {
        let mut app = dialog_app();
        let style = DialogStyle {
            button_raised: raised_fixture(6.),
            button_lit: lit_fixture(),
            button_pressed: raised_fixture(3.),
            ..default()
        };
        let root = spawn_with(&mut app, style_dialog(), style.clone());
        let delete = all::<DialogDelete>(&mut app)[0];
        press(&mut app, delete, PointerButton::Primary);
        assert_eq!(raised_of(&app, delete), look_of(&style.button_pressed));
        release(&mut app, delete);
        tap(&mut app, KeyCode::Enter);
        for (yes, rest) in [(true, &style.button_lit), (false, &style.button_raised)] {
            let entity = answer(&mut app, yes);
            press(&mut app, entity, PointerButton::Secondary);
            assert!(app.world().get::<Pressed>(entity).is_none());
            for clear in [release, cancel, drag_end] {
                press(&mut app, entity, PointerButton::Primary);
                assert!(app.world().get::<Pressed>(entity).is_some());
                assert_eq!(raised_of(&app, entity), look_of(&style.button_pressed));
                clear(&mut app, entity);
                assert!(app.world().get::<Pressed>(entity).is_none());
                assert_eq!(raised_of(&app, entity), look_of(rest));
            }
        }
        let yes = answer(&mut app, true);
        let cover = spawn_with(
            &mut app,
            Dialog::default(),
            DialogStyle {
                z: style.z + 1,
                ..default()
            },
        );
        press(&mut app, yes, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(yes).is_none());
        app.world_mut().despawn(cover);
        app.world_mut()
            .entity_mut(root)
            .insert(DialogStyle::default());
        app.update();
        let yes = answer(&mut app, true);
        press(&mut app, yes, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(yes).is_none());
        super::super::tests::click(&mut app, yes);
        app.update();
        assert_eq!(super::super::tests::chosen(&app).len(), 1);
    }

    fn step(app: &mut App, times: usize) {
        use bevy::time::TimeUpdateStrategy;
        let delta = std::time::Duration::from_millis(30);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(delta));
        for _ in 0..times {
            app.update();
            assert_eq!(app.world().resource::<Time<Real>>().delta(), delta);
        }
    }

    fn entrance() -> DialogStyle {
        DialogStyle {
            backdrop: Color::BLACK.with_alpha(0.55),
            motion: crate::Motion {
                standard: std::time::Duration::from_millis(180),
                rise_px: 12.,
                scale_from: 0.96,
                ease: [Vec2::new(0.2, 0.7), Vec2::new(0.3, 1.)],
                ..default()
            },
            ..default()
        }
    }

    fn arm(app: &mut App, style: DialogStyle) -> (Entity, Entity) {
        let root = app.world_mut().spawn((style_dialog(), style)).id();
        step(app, 1);
        (root, children(app, root)[0])
    }

    fn transform(app: &App, entity: Entity) -> UiTransform {
        *app.world().get::<UiTransform>(entity).unwrap()
    }

    #[test]
    fn motion_default_is_instant_and_still() {
        let mut app = dialog_app();
        let style = DialogStyle {
            backdrop: Color::BLACK.with_alpha(0.55),
            ..default()
        };
        let (root, panel) = arm(&mut app, style);
        assert_eq!(background(&app, root).alpha(), 0.55);
        assert_eq!(transform(&app, panel), UiTransform::IDENTITY);
        step(&mut app, 10);
        assert_eq!(transform(&app, panel), UiTransform::IDENTITY);
        assert!(
            app.world()
                .get::<crate::plugin::motion::Tween>(root)
                .is_none()
        );
    }

    #[test]
    fn dialog_motion_rises_and_scales_to_rest() {
        let mut app = dialog_app();
        let (root, panel) = arm(&mut app, entrance());
        assert_eq!(background(&app, root).alpha(), 0.);
        assert_eq!(transform(&app, root), UiTransform::IDENTITY);
        assert_eq!(transform(&app, panel).translation.y, px(12));
        assert_eq!(transform(&app, panel).scale, Vec2::splat(0.96));
        step(&mut app, 3);
        assert!((0.275..0.55).contains(&background(&app, root).alpha()));
        let Val::Px(y) = transform(&app, panel).translation.y else {
            panic!("expected pixels")
        };
        assert!(y > 0. && y < 12.);
        assert!((0.96..1.).contains(&transform(&app, panel).scale.x));
        step(&mut app, 3);
        assert_eq!(background(&app, root).alpha(), 0.55);
        assert_eq!(transform(&app, panel), UiTransform::IDENTITY);
        assert!(
            app.world()
                .get::<crate::plugin::motion::Tween>(root)
                .is_none()
        );
        app.world_mut().get_mut::<Dialog>(root).unwrap().title = "New title".into();
        step(&mut app, 1);
        assert_eq!(
            transform(&app, children(&app, root)[0]),
            UiTransform::IDENTITY
        );
        assert_eq!(background(&app, root).alpha(), 0.55);
    }

    #[test]
    fn reduce_motion_makes_the_dialog_instant() {
        let mut app = dialog_app();
        for (setting, forced) in [(true, false), (false, true)] {
            app.insert_resource(crate::ReduceMotion { setting, forced });
            let (root, panel) = arm(&mut app, entrance());
            assert_eq!(background(&app, root).alpha(), 0.55);
            assert_eq!(transform(&app, panel), UiTransform::IDENTITY);
        }
    }

    #[test]
    fn reduce_motion_finishes_a_tween_in_progress() {
        let mut app = dialog_app();
        let (root, panel) = arm(&mut app, entrance());
        step(&mut app, 3);
        app.world_mut()
            .resource_mut::<crate::ReduceMotion>()
            .setting = true;
        step(&mut app, 1);
        assert_eq!(background(&app, root).alpha(), 0.55);
        assert_eq!(transform(&app, panel), UiTransform::IDENTITY);
        assert!(
            app.world()
                .get::<crate::plugin::motion::Tween>(root)
                .is_none()
        );
    }

    #[test]
    fn button_lift_ignores_covered_and_disabled_dialog_widgets() {
        use bevy::picking::{hover::HoverMap, pointer::PointerId};
        let mut app = dialog_app();
        let mut style = entrance();
        style.motion.quick = std::time::Duration::from_millis(120);
        style.motion.lift_px = 2.;
        spawn_with(&mut app, style_dialog(), style.clone());
        tap(&mut app, KeyCode::Enter);
        let entity = answer(&mut app, true);
        app.world_mut()
            .resource_mut::<HoverMap>()
            .entry(PointerId::Mouse)
            .or_default()
            .insert(entity, crate::plugin::raised::tests::hit());
        let cover = spawn_with(
            &mut app,
            Dialog::default(),
            DialogStyle {
                z: style.z + 1,
                ..default()
            },
        );
        step(&mut app, 4);
        assert_eq!(transform(&app, entity), UiTransform::IDENTITY);
        app.world_mut().despawn(cover);
        step(&mut app, 1);
        step(&mut app, 4);
        assert_eq!(transform(&app, entity).translation.y, px(-2));
        app.world_mut()
            .entity_mut(entity)
            .insert(InteractionDisabled);
        step(&mut app, 1);
        assert_eq!(transform(&app, entity), UiTransform::IDENTITY);
    }

    /// A style with a delete button, the names in a column and the hint under
    /// the list.
    fn list_style() -> DialogStyle {
        DialogStyle {
            name: Some(Node {
                width: px(120),
                ..default()
            }),
            ..default()
        }
    }

    /// A style of one label a row, the hint under the title.
    fn buttons_style() -> DialogStyle {
        DialogStyle {
            hint_under_title: true,
            ..default()
        }
    }

    /// Rows `a` and `b`, the first with a question for Enter and one for Delete.
    fn asking_rows() -> Vec<DialogRow> {
        let mut rows = rows(2);
        rows[0].confirm = Some(question());
        rows[0].delete = Some(question());
        rows
    }

    fn spawn_with(app: &mut App, dialog: Dialog, style: DialogStyle) -> Entity {
        let dialog = app.world_mut().spawn((dialog, style)).id();
        app.update();
        dialog
    }

    /// A dialog of a titled list with a delete button.
    fn list_dialog(rows: Vec<DialogRow>) -> Dialog {
        Dialog {
            title: "title".into(),
            hint: "hint".into(),
            rows,
            delete_button: Some("delete".into()),
            ..default()
        }
    }

    fn children(app: &App, entity: Entity) -> Vec<Entity> {
        let children = app.world().get::<Children>(entity);
        children.map_or_else(Vec::new, |children| children.to_vec())
    }

    fn panel(app: &mut App) -> Entity {
        let world = app.world_mut();
        let mut panels = world.query_filtered::<Entity, With<DialogPanel>>();
        panels.single(world).expect("one panel")
    }

    fn all<T: Component>(app: &mut App) -> Vec<Entity> {
        let world = app.world_mut();
        let mut found = world.query_filtered::<Entity, With<T>>();
        found.iter(world).collect()
    }

    /// What each child of the panel is.
    fn kinds(app: &mut App) -> Vec<&'static str> {
        let panel = panel(app);
        let children = children(app, panel);
        let world = app.world();
        let kind = |child: Entity| {
            if world.get::<DialogTitle>(child).is_some() {
                "title"
            } else if world.get::<DialogHint>(child).is_some() {
                "hint"
            } else if children_of(world, child).any(|row| world.get::<DialogRowNode>(row).is_some())
            {
                "list"
            } else {
                "buttons"
            }
        };
        children.into_iter().map(kind).collect()
    }

    fn children_of(world: &World, entity: Entity) -> impl Iterator<Item = Entity> {
        let children = world.get::<Children>(entity);
        children.into_iter().flat_map(|children| children.to_vec())
    }

    /// The words of a title or a hint.
    fn words(app: &App, entity: Entity) -> String {
        app.world().get::<Text>(entity).expect("a text").0.clone()
    }

    /// The words of every label of a node's children, in order.
    fn labels(app: &App, node: Entity) -> Vec<String> {
        let text = |entity: Entity| {
            let direct = app.world().get::<Text>(entity);
            let child = children(app, entity)
                .into_iter()
                .find_map(|child| app.world().get::<Text>(child));
            direct.or(child).map(|text| text.0.clone())
        };
        children(app, node).into_iter().filter_map(text).collect()
    }

    fn background(app: &App, entity: Entity) -> Color {
        app.world()
            .get::<BackgroundColor>(entity)
            .expect("a background")
            .0
    }

    fn rows_drawn(app: &mut App) -> Vec<Entity> {
        let mut nodes: Vec<_> = {
            let world = app.world_mut();
            let mut query = world.query::<(Entity, &DialogRowNode)>();
            query
                .iter(world)
                .map(|(entity, row)| (row.row, entity))
                .collect()
        };
        nodes.sort_unstable();
        nodes.into_iter().map(|(_, entity)| entity).collect()
    }

    fn style_dialog() -> Dialog {
        let mut rows = asking_rows();
        rows[0].detail = "400 water · 600 grain".into();
        let mut disabled = rows[1].clone();
        disabled.enabled = false;
        rows.push(disabled);
        list_dialog(rows)
    }

    fn themed_style() -> DialogStyle {
        let mut style = DialogStyle {
            panel_background: Color::srgb(0.1, 0.3, 0.2),
            panel_border: Color::srgb(0.3, 0.8, 0.4),
            font: Some(bevy::asset::uuid_handle!(
                "00000000-0000-0000-0000-000000000001"
            )),
            heading_font: Some(bevy::asset::uuid_handle!(
                "00000000-0000-0000-0000-000000000002"
            )),
            button_font: Some(bevy::asset::uuid_handle!(
                "00000000-0000-0000-0000-000000000003"
            )),
            mono_font: Some(bevy::asset::uuid_handle!(
                "00000000-0000-0000-0000-000000000004"
            )),
            lit_background: Color::srgb(0.8, 0.5, 0.2),
            lit_text: Some(Color::BLACK),
            name: Some(Node::default()),
            ..default()
        };
        style.title.color = Color::srgb(0.9, 0.7, 0.3);
        style
    }

    fn text_look(app: &App, entity: Entity) -> (&TextFont, Color) {
        let world = app.world();
        (
            world.get::<TextFont>(entity).unwrap(),
            world.get::<TextColor>(entity).unwrap().0,
        )
    }

    fn answer(app: &mut App, yes: bool) -> Entity {
        let world = app.world_mut();
        let mut answers = world.query::<(Entity, &DialogAnswer)>();
        answers
            .iter(world)
            .find(|(_, answer)| answer.yes == yes)
            .unwrap()
            .0
    }

    #[test]
    fn dialog_style_implicit_keeps_stock_nodes() {
        let mut app = dialog_app();
        let root = app.world_mut().spawn(style_dialog()).id();
        app.update();
        let panel = panel(&mut app);
        let title = all::<DialogTitle>(&mut app)[0];
        let hint = all::<DialogHint>(&mut app)[0];
        let rows = rows_drawn(&mut app);
        let row_label = children(&app, rows[0])[0];
        let node = app.world().get::<Node>(panel).unwrap();
        assert_eq!((node.min_width, node.border), (px(320), UiRect::all(px(1))));
        assert_eq!(background(&app, panel), Color::srgba(0.08, 0.08, 0.1, 0.99));
        assert_eq!(background(&app, rows[0]).alpha(), 0.06);
        assert_eq!(background(&app, root), Color::NONE);
        assert_eq!(background(&app, rows[1]), Color::NONE);
        assert_eq!(children(&app, rows[0]), [row_label]);
        let stock = Color::srgb(0.88, 0.88, 0.88);
        let dim = Color::srgb(0.55, 0.55, 0.6);
        for (entity, size, color) in [
            (title, 26.0, stock),
            (hint, 16.0, dim),
            (row_label, 20.0, stock),
        ] {
            let (font, ink) = text_look(&app, entity);
            assert_eq!(font.font, TextFont::default().font);
            assert_eq!(font.font_size, FontSize::Px(size));
            assert_eq!(ink, color);
        }
        tap(&mut app, KeyCode::Enter);
        let no = answer(&mut app, false);
        assert_eq!(background(&app, no), Color::NONE);
        let (font, ink) = text_look(&app, children(&app, no)[0]);
        assert_eq!(font.font, TextFont::default().font);
        assert_eq!(font.font_size, FontSize::Px(20.0));
        assert_eq!(ink, stock);
    }

    #[test]
    fn dialog_style_resource_reaches_implicit_nodes() {
        let mut app = dialog_app();
        let style = themed_style();
        app.insert_resource(DialogDefaults(style.clone()));
        app.world_mut().spawn(style_dialog());
        app.update();
        let panel = panel(&mut app);
        assert_eq!(background(&app, panel), style.panel_background);
        assert_eq!(
            app.world().get::<BorderColor>(panel),
            Some(&BorderColor::all(style.panel_border))
        );
        let title = all::<DialogTitle>(&mut app)[0];
        let rows = rows_drawn(&mut app);
        let first = children(&app, rows[0]);
        let body = TextFont::default()
            .with_font(style.font.clone().unwrap())
            .font;
        let mono = TextFont::default()
            .with_font(style.mono_font.clone().unwrap())
            .font;
        let heading = TextFont::default()
            .with_font(style.heading_font.clone().unwrap())
            .font;
        assert_eq!(text_look(&app, title).0.font, heading);
        assert_eq!(text_look(&app, first[0]).0.font, body);
        let spans = children(&app, first[1]);
        for (entity, (word, font)) in spans.iter().zip([
            ("400", &mono),
            (" water · ", &body),
            ("600", &mono),
            (" grain", &body),
        ]) {
            assert_eq!(app.world().get::<TextSpan>(*entity).unwrap().0, word);
            let (actual, ink) = text_look(&app, *entity);
            assert_eq!(&actual.font, font);
            assert_eq!(ink, style.lit_text.unwrap());
        }
        assert_eq!(spans.len(), 4);
        tap(&mut app, KeyCode::Enter);
        let yes = answer(&mut app, true);
        assert_eq!(background(&app, yes), style.lit_background);
        let (font, ink) = text_look(&app, children(&app, yes)[0]);
        assert_eq!(
            font.font,
            TextFont::default()
                .with_font(style.button_font.unwrap())
                .font
        );
        assert_eq!(ink, style.lit_text.unwrap());
        tap(&mut app, KeyCode::Escape);
        tap(&mut app, KeyCode::ArrowDown);
        let rows = rows_drawn(&mut app);
        let first = children(&app, rows[0]);
        for entity in children(&app, first[1]) {
            assert_eq!(text_look(&app, entity).1, style.row_text.color);
        }
        assert_eq!(text_look(&app, children(&app, rows[2])[0]).1, style.dim);
    }

    #[test]
    fn dialog_style_explicit_beats_resource() {
        let mut app = dialog_app();
        let defaults = themed_style();
        let explicit = DialogStyle::default();
        app.insert_resource(DialogDefaults(defaults.clone()));
        let root = spawn_with(&mut app, style_dialog(), explicit.clone());
        let stock_panel = panel(&mut app);
        let stock_title = all::<DialogTitle>(&mut app)[0];
        assert_eq!(background(&app, stock_panel), explicit.panel_background);
        assert_eq!(text_look(&app, stock_title).1, explicit.title.color);

        app.world_mut().entity_mut(root).insert(defaults.clone());
        app.update();
        let new_panel = panel(&mut app);
        let new_title = all::<DialogTitle>(&mut app)[0];
        assert_eq!(background(&app, new_panel), defaults.panel_background);
        assert_eq!(text_look(&app, new_title).1, defaults.title.color);
    }

    #[test]
    fn dialog_style_is_resolved_for_spawn_observers() {
        #[derive(Resource, Default)]
        struct SeenStyles {
            dialog_added: Vec<(Entity, Color)>,
            dialog_inserted: Vec<(Entity, Color)>,
            style_added: Vec<(Entity, Color)>,
            style_inserted: Vec<(Entity, Color)>,
        }

        let mut app = dialog_app();
        let themed = themed_style();
        let explicit = DialogStyle::default();
        let themed_fill = themed.panel_background;
        let explicit_fill = explicit.panel_background;
        app.insert_resource(DialogDefaults(themed))
            .init_resource::<SeenStyles>()
            .add_observer(
                |event: On<Add<Dialog>>,
                 styles: Query<&DialogStyle>,
                 mut seen: ResMut<SeenStyles>| {
                    let style = styles.get(event.entity).expect("style in Add observer");
                    seen.dialog_added
                        .push((event.entity, style.panel_background));
                },
            )
            .add_observer(
                |event: On<Insert<Dialog>>,
                 styles: Query<&DialogStyle>,
                 mut seen: ResMut<SeenStyles>| {
                    let style = styles.get(event.entity).expect("style in Insert observer");
                    seen.dialog_inserted
                        .push((event.entity, style.panel_background));
                },
            )
            .add_observer(
                |event: On<Add<DialogStyle>>,
                 styles: Query<&DialogStyle>,
                 mut seen: ResMut<SeenStyles>| {
                    let style = styles.get(event.entity).expect("style in Add observer");
                    seen.style_added
                        .push((event.entity, style.panel_background));
                },
            )
            .add_observer(
                |event: On<Insert<DialogStyle>>,
                 styles: Query<&DialogStyle>,
                 mut seen: ResMut<SeenStyles>| {
                    let style = styles.get(event.entity).expect("style in Insert observer");
                    seen.style_inserted
                        .push((event.entity, style.panel_background));
                },
            );
        let implicit = app.world_mut().spawn(style_dialog()).id();
        let explicit = app.world_mut().spawn((style_dialog(), explicit)).id();
        let expected = [(implicit, themed_fill), (explicit, explicit_fill)];
        let seen = app.world().resource::<SeenStyles>();
        assert_eq!(seen.dialog_added, expected);
        assert_eq!(seen.dialog_inserted, expected);
        assert_eq!(seen.style_added, expected);
        assert_eq!(seen.style_inserted, expected);
    }

    #[test]
    fn downstream_dialog_style_add_hook_runs() {
        #[derive(Resource, Default)]
        struct AddedStyles(Vec<(Entity, Color)>);

        let mut app = dialog_app();
        let themed = themed_style();
        let stock = DialogStyle::default();
        let themed_fill = themed.panel_background;
        let stock_fill = stock.panel_background;
        app.insert_resource(DialogDefaults(themed))
            .init_resource::<AddedStyles>();
        app.world_mut()
            .register_component_hooks::<DialogStyle>()
            .on_add(|mut world, context| {
                let entity = context.entity;
                let fill = world.get::<DialogStyle>(entity).unwrap().panel_background;
                world.resource_mut::<AddedStyles>().0.push((entity, fill));
            });

        let implicit = app.world_mut().spawn(style_dialog()).id();
        let explicit = app.world_mut().spawn((style_dialog(), stock)).id();
        assert_eq!(
            app.world().resource::<AddedStyles>().0,
            [(implicit, themed_fill), (explicit, stock_fill)]
        );
    }

    #[test]
    fn dialog_style_spawn_after_input_draws_themed_first_frame() {
        let mut app = dialog_app();
        let style = themed_style();
        app.insert_resource(DialogDefaults(style.clone()))
            .add_systems(
                Update,
                (|mut commands: Commands| {
                    commands.spawn(style_dialog());
                })
                .after(DialogSystems::Input)
                .before(DialogSystems::Draw),
            );
        app.update();
        let panel = panel(&mut app);
        let title = all::<DialogTitle>(&mut app)[0];
        assert_eq!(background(&app, panel), style.panel_background);
        assert_eq!(
            text_look(&app, title).0.font,
            TextFont::default()
                .with_font(style.heading_font.unwrap())
                .font
        );
    }

    #[test]
    fn the_action_buttons_are_centred_and_counted() {
        let mut app = dialog_app();
        spawn_with(&mut app, list_dialog(asking_rows()), list_style());
        assert_eq!(all::<DialogDelete>(&mut app).len(), 1);
        assert!(all::<DialogAnswer>(&mut app).is_empty());
        let centred = |app: &mut App| {
            let panel = panel(app);
            let buttons = *children(app, panel).last().expect("the buttons");
            app.world()
                .get::<Node>(buttons)
                .map(|node| node.justify_content)
        };
        assert_eq!(centred(&mut app), Some(JustifyContent::Center));

        tap(&mut app, KeyCode::Delete);
        assert!(all::<DialogDelete>(&mut app).is_empty());
        assert_eq!(all::<DialogAnswer>(&mut app).len(), 2);
        assert_eq!(centred(&mut app), Some(JustifyContent::Center));
    }

    #[test]
    fn the_panel_hides_under_the_settings_screen_in_the_same_frame() {
        let mut app = dialog_app();
        let backdrop = Color::srgb(0.3, 0.2, 0.1);
        let style = DialogStyle {
            backdrop,
            ..default()
        };
        let dialog = spawn_with(&mut app, list_dialog(rows(2)), style);
        let panel = panel(&mut app);
        let visibility = |app: &App| app.world().get::<Visibility>(panel).copied();
        assert_eq!(visibility(&app), Some(Visibility::Inherited));

        app.insert_resource(SettingsOpen);
        app.update();
        assert_eq!(visibility(&app), Some(Visibility::Hidden));
        assert_eq!(background(&app, dialog), backdrop, "the backdrop stays");

        app.world_mut().remove_resource::<SettingsOpen>();
        app.update();
        assert_eq!(visibility(&app), Some(Visibility::Inherited));
    }

    #[test]
    fn a_dialog_rebuilt_under_the_settings_screen_never_shows() {
        let mut app = dialog_app();
        let dialog = spawn_with(&mut app, list_dialog(rows(2)), list_style());
        app.insert_resource(SettingsOpen);
        app.update();

        let mut content = app.world_mut().get_mut::<Dialog>(dialog).expect("a dialog");
        content.rows.push(DialogRow::new("new"));
        app.update();
        let panels = all::<DialogPanel>(&mut app);
        assert_eq!(panels.len(), 1);
        let shown = app.world().get::<Visibility>(panels[0]);
        assert_eq!(shown, Some(&Visibility::Hidden));
    }

    #[test]
    fn the_list_style_draws_title_list_hint_and_buttons_in_order() {
        let mut app = dialog_app();
        let style = list_style();
        let name_width = style.name.as_ref().map(|node| node.width);
        let mut content = list_dialog(asking_rows());
        content.rows[0].detail = "detail".into();
        spawn_with(&mut app, content, style);
        assert_eq!(kinds(&mut app), ["title", "list", "hint", "buttons"]);

        let rows = rows_drawn(&mut app);
        assert_eq!(rows.len(), 2);
        let parts = children(&app, rows[0]);
        assert_eq!(parts.len(), 2, "the name and the detail");
        let name = app.world().get::<Node>(parts[0]).expect("a node");
        assert_eq!(Some(name.width), name_width);
        let detail = app.world().get::<TextLayout>(parts[1]).expect("a layout");
        assert_eq!(detail.linebreak, LineBreak::NoWrap);
        assert_eq!(labels(&app, rows[0]), ["row 0", "detail"]);
    }

    #[test]
    fn the_buttons_style_draws_title_hint_and_list_and_no_button_row() {
        let mut app = dialog_app();
        let content = Dialog {
            title: "title".into(),
            hint: "hint".into(),
            rows: rows(3),
            ..default()
        };
        spawn_with(&mut app, content, buttons_style());
        assert_eq!(kinds(&mut app), ["title", "hint", "list"]);
        for row in rows_drawn(&mut app) {
            assert_eq!(children(&app, row).len(), 1, "one label a row");
        }
    }

    #[test]
    fn an_empty_hint_draws_no_node() {
        let mut app = dialog_app();
        let mut content = list_dialog(rows(2));
        content.hint.clear();
        spawn_with(&mut app, content, list_style());
        assert!(all::<DialogHint>(&mut app).is_empty());
        assert_eq!(kinds(&mut app), ["title", "list", "buttons"]);
    }

    #[test]
    fn a_question_takes_the_title_hint_and_buttons() {
        let mut app = dialog_app();
        spawn_with(&mut app, list_dialog(asking_rows()), list_style());
        let title = all::<DialogTitle>(&mut app)[0];
        let hint = all::<DialogHint>(&mut app)[0];
        assert_eq!(
            (words(&app, title).as_str(), words(&app, hint).as_str()),
            ("title", "hint")
        );

        tap(&mut app, KeyCode::Enter);
        let title = all::<DialogTitle>(&mut app)[0];
        let hint = all::<DialogHint>(&mut app)[0];
        assert_eq!(words(&app, title), "sure?");
        assert_eq!(words(&app, hint), "yes or no");
        let asked = panel(&mut app);
        let buttons = *children(&app, asked).last().expect("the buttons");
        assert_eq!(labels(&app, buttons), ["yes", "no"]);

        // No: back to the title, the hint and the delete button.
        tap(&mut app, KeyCode::Escape);
        let title = all::<DialogTitle>(&mut app)[0];
        let hint = all::<DialogHint>(&mut app)[0];
        assert_eq!(
            (words(&app, title).as_str(), words(&app, hint).as_str()),
            ("title", "hint")
        );
        let answered = panel(&mut app);
        let buttons = *children(&app, answered).last().expect("the buttons");
        assert_eq!(labels(&app, buttons), ["delete"]);
    }

    #[test]
    fn disabled_rows_are_dim() {
        let mut app = dialog_app();
        let mut content = list_dialog(rows(2));
        content.rows[1].enabled = false;
        content.rows[0].detail = "detail".into();
        content.rows[1].detail = "detail".into();
        let style = list_style();
        let (dim, text) = (style.dim, style.row_text.color);
        spawn_with(&mut app, content, style);
        let rows = rows_drawn(&mut app);
        for (row, color) in [(rows[0], text), (rows[1], dim)] {
            for label in children(&app, row) {
                let drawn = app.world().get::<TextColor>(label).expect("a colour");
                assert_eq!(drawn.0, color);
            }
        }
    }

    #[test]
    fn the_list_runs_the_way_the_dialog_does() {
        let mut app = dialog_app();
        let mut content = list_dialog(rows(2));
        content.direction = DialogDirection::Row;
        let style = DialogStyle {
            list: Node {
                flex_direction: FlexDirection::Column,
                ..default()
            },
            ..list_style()
        };
        spawn_with(&mut app, content, style);
        let panel = panel(&mut app);
        let list = children(&app, panel)[1];
        let node = app.world().get::<Node>(list).expect("a node");
        assert_eq!(node.flex_direction, FlexDirection::Row);
    }

    #[test]
    fn moving_the_cursor_restyles_without_a_rebuild() {
        let mut app = dialog_app();
        let style = list_style();
        let (lit, plain) = (style.lit_background, style.row_background);
        spawn_with(&mut app, list_dialog(rows(3)), style);
        let before = rows_drawn(&mut app);
        let looks = |app: &App| {
            before
                .iter()
                .map(|&row| background(app, row))
                .collect::<Vec<_>>()
        };
        assert_eq!(looks(&app), [lit, plain, plain]);

        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(rows_drawn(&mut app), before, "the same row entities");
        assert_eq!(looks(&app), [plain, lit, plain]);
    }

    /// Counts the entities a frame marked changed, at its end.
    #[derive(Resource, Default)]
    struct Changes(usize);

    /// What an idle frame must leave alone.
    type Marked = Or<(
        Changed<Dialog>,
        Changed<DialogCursor>,
        Changed<Node>,
        Changed<BackgroundColor>,
        Changed<Visibility>,
    )>;

    fn count_changes(mut count: ResMut<Changes>, changed: Query<(), Marked>) {
        count.0 += changed.iter().count();
    }

    #[test]
    fn an_idle_frame_changes_nothing() {
        let mut app = dialog_app();
        app.init_resource::<Changes>()
            .add_systems(Last, count_changes);
        spawn_with(&mut app, list_dialog(asking_rows()), list_style());
        tap(&mut app, KeyCode::ArrowDown);
        app.update();
        app.update();
        app.world_mut().resource_mut::<Changes>().0 = 0;
        app.update();
        assert_eq!(app.world().resource::<Changes>().0, 0);
    }

    #[derive(Resource, Default)]
    struct Shrink(bool);

    fn shrink(mut dialogs: Query<&mut Dialog>) {
        for mut dialog in &mut dialogs {
            dialog.rows.truncate(1);
        }
    }

    #[test]
    fn rows_shrunk_by_the_game_are_fitted_in_the_same_frame() {
        let mut app = dialog_app();
        app.init_resource::<Shrink>().add_systems(
            Update,
            shrink
                .after(DialogSystems::Input)
                .before(DialogSystems::Draw)
                .run_if(|flag: Res<Shrink>| flag.0),
        );
        let style = list_style();
        let lit = style.lit_background;
        let dialog = app
            .world_mut()
            .spawn((list_dialog(rows(3)), style, DialogCursor::at(2)))
            .id();
        app.update();
        assert_eq!(cursor(&app, dialog), 2);

        app.world_mut().resource_mut::<Shrink>().0 = true;
        app.update();
        assert_eq!(cursor(&app, dialog), 0);
        let rows = rows_drawn(&mut app);
        assert_eq!(rows.len(), 1);
        assert_eq!(background(&app, rows[0]), lit);
    }

    fn drop_questions(mut dialogs: Query<&mut Dialog>) {
        for mut dialog in &mut dialogs {
            for row in &mut dialog.rows {
                row.confirm = None;
            }
        }
    }

    #[test]
    fn a_question_the_game_took_back_is_dropped_with_its_answers() {
        let mut app = dialog_app();
        let dialog = spawn_with(&mut app, list_dialog(asking_rows()), list_style());
        tap(&mut app, KeyCode::Enter);
        assert_eq!(all::<DialogAnswer>(&mut app).len(), 2);

        // The row stays; its question for Enter goes.
        app.add_systems(
            Update,
            drop_questions
                .after(DialogSystems::Input)
                .before(DialogSystems::Draw),
        );
        app.update();
        let state = *app.world().get::<DialogCursor>(dialog).expect("a cursor");
        assert_eq!(state.asking(), None, "nothing is asked, so nothing answers");
        assert!(all::<DialogAnswer>(&mut app).is_empty());
        let title = all::<DialogTitle>(&mut app)[0];
        assert_eq!(words(&app, title), "title");
        // The keys move the cursor again.
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(cursor(&app, dialog), 1);
    }

    #[test]
    fn the_lit_answer_wears_the_lit_background() {
        let mut app = dialog_app();
        let style = list_style();
        let (lit, plain) = (style.lit_background, style.button_background);
        spawn_with(&mut app, list_dialog(asking_rows()), style);
        tap(&mut app, KeyCode::Enter);
        let answers = |app: &mut App| {
            let world = app.world_mut();
            let mut query = world.query::<(&DialogAnswer, &BackgroundColor)>();
            let mut found: Vec<_> = query.iter(world).map(|(a, b)| (a.yes, b.0)).collect();
            found.sort_by_key(|&(yes, _)| !yes);
            found
        };
        assert_eq!(answers(&mut app), [(true, lit), (false, plain)]);

        tap(&mut app, KeyCode::ArrowRight);
        assert_eq!(answers(&mut app), [(true, plain), (false, lit)]);
    }

    #[test]
    fn labels_let_the_pointer_through() {
        let mut app = dialog_app();
        spawn_with(&mut app, list_dialog(asking_rows()), list_style());
        let mut nodes = rows_drawn(&mut app);
        nodes.extend(all::<DialogDelete>(&mut app));
        assert_eq!(nodes.len(), 3);
        for node in nodes {
            assert!(
                app.world().get::<Pickable>(node).is_none(),
                "the node blocks"
            );
            for label in children(&app, node) {
                assert!(app.world().get::<Text>(label).is_some());
                assert_eq!(app.world().get::<Pickable>(label), Some(&Pickable::IGNORE));
            }
        }
    }
}
