//! Settings controls for game-owned tab content.
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::{FocusedInput, InputFocus, tab_navigation::TabIndex};
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextSystems, LineBreak, TextCursorStyle};
use bevy::ui_widgets::TextInput;

use super::ScreenStyle;
use super::raised::{OutlineBase, RaisedNode, paint_outline};
use super::screen::{label, row_layout, text_font};

const HEIGHT: f32 = 44.;
const GAP: f32 = 12.;

pub(super) fn add(app: &mut App) {
    app.add_message::<SubmitRequest>()
        .add_systems(Update, (paint_buttons, paint_surfaces, focus_outline))
        .add_systems(
            PostUpdate,
            (show_placeholders, submit).after(EditableTextSystems),
        );
}

pub struct TextFieldSpec {
    pub placeholder: String,
    pub max_chars: usize,
}

/// Each Enter submits the value after pending edits finish, without clearing it.
#[derive(Message)]
pub struct TextFieldSubmitted {
    pub field: Entity,
    pub text: String,
}

#[derive(Component)]
struct TextField {
    placeholder: Entity,
}

/// Returns the focusable entity holding Bevy's editable buffer.
pub fn spawn_text_field(
    commands: &mut Commands,
    parent: Entity,
    spec: TextFieldSpec,
    style: &ScreenStyle,
) -> Entity {
    let well = commands
        .spawn((
            Node {
                border: UiRect::all(px(style.panel_border_width)),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                margin: UiRect::vertical(px(GAP)),
                overflow: Overflow::clip(),
                ..default()
            },
            surface(style),
            ChildOf(parent),
        ))
        .id();
    let field = commands
        .spawn((
            TextInput,
            EditableText {
                max_characters: Some(spec.max_chars),
                ..default()
            },
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            text_font(style, None),
            TextColor(style.text),
            Node {
                width: percent(100),
                height: px(HEIGHT),
                padding: UiRect::horizontal(px(GAP)),
                ..default()
            },
            Pickable::default(),
            TabIndex(-1),
            ChildOf(well),
        ))
        .id();
    let placeholder = commands
        .spawn((
            label(spec.placeholder, style.dim, style, None),
            TextLayout::no_wrap(),
            Node {
                position_type: PositionType::Absolute,
                left: px(GAP),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(well),
        ))
        .id();
    commands
        .entity(field)
        .insert(TextField { placeholder })
        .observe(request_submit);
    field
}

pub fn text_field_value(field: &EditableText) -> String {
    field.value().to_string()
}

pub fn clear_text_field(field: &mut EditableText) {
    field.clear();
}

fn show_placeholders(
    fields: Query<(&TextField, &EditableText), Changed<EditableText>>,
    mut hints: Query<&mut Visibility>,
) {
    for (widget, field) in &fields {
        if let Ok(mut visibility) = hints.get_mut(widget.placeholder) {
            visibility.set_if_neq(if field.value() == "" && !field.is_composing() {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }
    }
}

// Keep each press and its target through Bevy's deferred text edits.
#[derive(Message)]
struct SubmitRequest(Entity);

fn request_submit(
    event: On<FocusedInput<KeyboardInput>>,
    fields: Query<&EditableText, With<TextField>>,
    mut requests: MessageWriter<SubmitRequest>,
) {
    let field = event.original_event_target();
    if event.input.state.is_pressed()
        && event.input.logical_key == Key::Enter
        && let Ok(editable) = fields.get(field)
        && !editable.is_composing()
    {
        requests.write(SubmitRequest(field));
    }
}

fn submit(
    mut requests: MessageReader<SubmitRequest>,
    mut waiting: Local<Vec<Entity>>,
    fields: Query<&EditableText, With<TextField>>,
    mut submissions: MessageWriter<TextFieldSubmitted>,
) {
    // A clipboard read can hold up edits across frames. Keep one entry per press.
    waiting.extend(requests.read().map(|request| request.0));
    waiting.retain(|&field| {
        let Ok(editable) = fields.get(field) else {
            return false;
        };
        if editable.pending_paste.is_some()
            || !editable.pending_edits.is_empty()
            || editable.is_composing()
        {
            return true;
        }
        submissions.write(TextFieldSubmitted {
            field,
            text: text_field_value(editable),
        });
        false
    });
}

pub struct ListRowSpec {
    pub label: String,
    pub detail: String,
    pub switch: Option<bool>,
    pub button: Option<String>,
}

/// Update the detail's `Text` in place, or despawn the root to remove the row.
pub struct ListRow {
    pub root: Entity,
    pub detail: Entity,
    pub switch: Option<Entity>,
    pub button: Option<Entity>,
}

#[derive(Message)]
pub struct ListRowToggled {
    pub switch: Entity,
    pub on: bool,
}

#[derive(Message)]
pub struct ListRowPressed {
    pub button: Entity,
}

#[derive(Component)]
struct RowButton {
    selected: bool,
    caption: Entity,
}

#[derive(Component)]
struct Surface;

fn surface(style: &ScreenStyle) -> impl Bundle {
    (
        Surface,
        BackgroundColor(style.panel),
        BorderColor::all(style.panel_border),
    )
}

fn paint_surfaces(
    mut commands: Commands,
    style: Res<ScreenStyle>,
    mut surfaces: Query<(RaisedNode, Ref<Surface>)>,
) {
    for (mut node, surface) in &mut surfaces {
        if surface.is_added() || style.is_changed() {
            node.paint(&mut commands, &style.raised);
        }
    }
}

type WellOutlines<'w, 's> =
    Query<'w, 's, (Option<&'static Outline>, Option<&'static OutlineBase>), With<Surface>>;

fn focus_outline(
    mut commands: Commands,
    style: Res<ScreenStyle>,
    focus: Option<Res<InputFocus>>,
    fields: Query<(Entity, &ChildOf), With<TextField>>,
    wells: WellOutlines,
) {
    let focused = focus.and_then(|focus| focus.get());
    for (field, parent) in &fields {
        let well = parent.parent();
        if let Ok((current, base)) = wells.get(well) {
            let next = style
                .focus_outline
                .as_ref()
                .filter(|_| focused == Some(field));
            paint_outline(commands.entity(well), current, base, next);
        }
    }
}

pub fn spawn_list_row(
    commands: &mut Commands,
    parent: Entity,
    spec: ListRowSpec,
    style: &ScreenStyle,
) -> ListRow {
    let root = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: px(GAP),
                margin: UiRect::vertical(px(GAP / 2.)),
                border: UiRect::all(px(style.panel_border_width)),
                ..row_layout(style, false)
            },
            surface(style),
            ChildOf(parent),
        ))
        .id();
    let text = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.,
                min_width: px(0),
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(root),
        ))
        .with_child((
            label(spec.label, style.text, style, None),
            TextLayout::linebreak(LineBreak::WordOrCharacter),
        ))
        .id();
    let detail = commands
        .spawn((
            label(spec.detail, style.dim, style, None),
            TextLayout::linebreak(LineBreak::WordOrCharacter),
            ChildOf(text),
        ))
        .id();
    let switch = spec.switch.map(|on| {
        let switch = row_button(commands, root, switch_text(style, on), on, style);
        commands.entity(switch).observe(
            move |click: On<PointerClick>,
                  style: Res<ScreenStyle>,
                  mut buttons: Query<&mut RowButton>,
                  mut labels: Query<&mut Text>,
                  mut toggles: MessageWriter<ListRowToggled>| {
                if click.button == PointerButton::Primary {
                    let mut button = buttons.get_mut(switch).expect("switch");
                    let on = !button.selected;
                    button.selected = on;
                    labels
                        .get_mut(button.caption)
                        .expect("switch caption")
                        .0
                        .clone_from(switch_text(&style, on));
                    toggles.write(ListRowToggled { switch, on });
                }
            },
        );
        switch
    });
    let button = spec.button.map(|caption| {
        let button = row_button(commands, root, &caption, false, style);
        commands.entity(button).observe(
            move |click: On<PointerClick>, mut presses: MessageWriter<ListRowPressed>| {
                if click.button == PointerButton::Primary {
                    presses.write(ListRowPressed { button });
                }
            },
        );
        button
    });
    ListRow {
        root,
        detail,
        switch,
        button,
    }
}

fn switch_text(style: &ScreenStyle, on: bool) -> &String {
    if on {
        &style.texts.on
    } else {
        &style.texts.off
    }
}

fn row_button(
    commands: &mut Commands,
    parent: Entity,
    caption: &str,
    selected: bool,
    style: &ScreenStyle,
) -> Entity {
    let button = commands
        .spawn((
            BackgroundColor(Color::NONE),
            Node {
                min_height: px(HEIGHT),
                min_width: px(HEIGHT),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..row_layout(style, true)
            },
            Pickable::default(),
            ChildOf(parent),
        ))
        .id();
    let text = commands
        .spawn((
            label(caption, style.text, style, style.button_font.as_ref()),
            Pickable::IGNORE,
            ChildOf(button),
        ))
        .id();
    commands.entity(button).insert(RowButton {
        selected,
        caption: text,
    });
    button
}

fn paint_buttons(
    mut commands: Commands,
    style: Res<ScreenStyle>,
    mut buttons: Query<(RaisedNode, Ref<RowButton>, &mut BackgroundColor)>,
    mut inks: Query<&mut TextColor>,
) {
    for (mut node, button, mut background) in &mut buttons {
        if !button.is_changed() && !style.is_changed() {
            continue;
        }
        let selected = style.selection.as_ref().filter(|_| button.selected);
        node.paint(
            &mut commands,
            selected.map_or(&style.button, |look| &look.raised),
        );
        background.0 = selected.map_or(Color::NONE, |look| look.background);
        if let Ok(mut ink) = inks.get_mut(button.caption) {
            ink.0 = selected.map_or(style.text, |look| look.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SettingsOpen;
    use crate::plugin::SelectionLook;
    use crate::plugin::raised::tests::{lit_fixture, look_of, raised_fixture, raised_of};
    use crate::plugin::screen::tests::{
        bounds, menu_focus, panel_bounds, press_and_release, primary_window, root, show_news,
        styled_news,
    };
    use crate::plugin::tests::Scratch;
    use bevy::input::ButtonState;
    use bevy::input_focus::{
        InputDispatchPlugin, InputFocusPlugin, pointer_focus::PointerFocusPlugin,
    };
    use bevy::text::TextEdit;

    fn only_message<M: Message>(app: &App) -> &M {
        let messages = app.world().resource::<Messages<M>>();
        let mut current = messages.iter_current_update_messages();
        assert_eq!(current.len(), 1);
        current.next().unwrap()
    }

    fn click(app: &mut App, entity: Entity) {
        let center = bounds(app, entity).center();
        press_and_release(app, center);
    }

    fn theme() -> ScreenStyle {
        ScreenStyle {
            panel: Color::srgb(0.1, 0.15, 0.2),
            panel_border_width: 1.,
            raised: raised_fixture(9.),
            focus_outline: Some(Outline::new(px(2), px(1), Color::WHITE)),
            button_node: Node {
                border: UiRect::all(px(1)),
                ..default()
            },
            button: raised_fixture(6.),
            selection: Some(SelectionLook {
                raised: lit_fixture(),
                background: Color::srgb(0.8, 0.6, 0.2),
                text: Color::BLACK,
            }),
            ..default()
        }
    }

    fn assert_surface(app: &App, entity: Entity) {
        let style = app.world().resource::<ScreenStyle>();
        assert_eq!(raised_of(app, entity), look_of(&style.raised));
        assert_eq!(
            app.world().get::<BackgroundColor>(entity).unwrap().0,
            style.panel
        );
    }

    fn focused_field(scratch: &Scratch, max_chars: usize) -> (App, Entity) {
        let (mut app, area) = styled_news(scratch, &theme());
        app.add_plugins((InputFocusPlugin, InputDispatchPlugin, PointerFocusPlugin));
        let style = app.world().resource::<ScreenStyle>().clone();
        let field = spawn_text_field(
            &mut app.world_mut().commands(),
            area,
            TextFieldSpec {
                placeholder: "URL".into(),
                max_chars,
            },
            &style,
        );
        show_news(&mut app);
        assert_eq!(bounds(&app, field).height(), HEIGHT);
        click(&mut app, field);
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(field));
        (app, field)
    }

    fn key(app: &mut App, key_code: KeyCode, logical_key: Key, state: ButtonState) {
        queue_key(app, key_code, logical_key, state);
        app.update();
    }

    fn queue_key(app: &mut App, key_code: KeyCode, logical_key: Key, state: ButtonState) {
        let window = primary_window(app);
        let text = match &logical_key {
            Key::Character(c) if state.is_pressed() => Some(c.clone()),
            _ => None,
        };
        app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key,
            state,
            text,
            repeat: false,
            window,
        });
    }

    fn tap(app: &mut App, code: KeyCode, logical: Key) {
        key(app, code, logical.clone(), ButtonState::Pressed);
        key(app, code, logical, ButtonState::Released);
    }

    #[test]
    fn typing_fills_the_field_and_enter_submits() {
        let scratch = Scratch::new("field-submit");
        let (mut app, field) = focused_field(&scratch, 12);
        tap(&mut app, KeyCode::KeyH, Key::Character("h".into()));
        tap(&mut app, KeyCode::KeyT, Key::Character("t".into()));
        key(&mut app, KeyCode::Enter, Key::Enter, ButtonState::Pressed);
        let submitted = only_message::<TextFieldSubmitted>(&app);
        assert_eq!(submitted.field, field);
        assert_eq!(submitted.text, "ht");
        let hint = app.world().get::<TextField>(field).unwrap().placeholder;
        assert_eq!(
            app.world().get::<Visibility>(hint),
            Some(&Visibility::Hidden)
        );
        let mut editable = app.world_mut().get_mut::<EditableText>(field).unwrap();
        assert_eq!(text_field_value(&editable), "ht");
        clear_text_field(&mut editable);
        assert_eq!(text_field_value(&editable), "");
        app.update();
        assert_eq!(
            app.world().get::<Visibility>(hint),
            Some(&Visibility::Inherited)
        );
    }

    #[test]
    fn both_enters_see_edits_from_the_same_frame() {
        let scratch = Scratch::new("field-two-enters");
        let (mut app, field) = focused_field(&scratch, 12);
        queue_key(
            &mut app,
            KeyCode::KeyA,
            Key::Character("a".into()),
            ButtonState::Pressed,
        );
        queue_key(&mut app, KeyCode::Enter, Key::Enter, ButtonState::Pressed);
        queue_key(&mut app, KeyCode::Enter, Key::Enter, ButtonState::Released);
        key(
            &mut app,
            KeyCode::NumpadEnter,
            Key::Enter,
            ButtonState::Pressed,
        );
        let messages = app.world().resource::<Messages<TextFieldSubmitted>>();
        let current = messages.iter_current_update_messages();
        assert_eq!(current.len(), 2);
        for submission in current {
            assert_eq!(submission.field, field);
            assert_eq!(submission.text, "a");
        }
    }

    fn enter_with_pending_edit(app: &mut App, field: Entity) {
        use bevy::ecs::schedule::common_conditions::run_once;

        // Queue after Bevy's edit pass so the insert waits until the next frame.
        app.add_systems(
            PostUpdate,
            (move |mut fields: Query<&mut EditableText>| {
                fields
                    .get_mut(field)
                    .unwrap()
                    .queue_edit(TextEdit::Insert("x".into()));
            })
            .after(EditableTextSystems)
            .before(submit)
            .run_if(run_once),
        );
        key(app, KeyCode::Enter, Key::Enter, ButtonState::Pressed);
        assert!(
            app.world()
                .resource::<Messages<TextFieldSubmitted>>()
                .is_empty()
        );
    }

    #[test]
    fn enter_waits_for_the_pending_edit() {
        let scratch = Scratch::new("field-pending-edit");
        let (mut app, field) = focused_field(&scratch, 12);
        enter_with_pending_edit(&mut app, field);
        app.update();
        let submitted = only_message::<TextFieldSubmitted>(&app);
        assert_eq!(submitted.field, field);
        assert_eq!(submitted.text, "x");
    }

    #[test]
    fn pending_enter_waits_for_composition_to_end() {
        let scratch = Scratch::new("field-pending-compose");
        let (mut app, field) = focused_field(&scratch, 12);
        enter_with_pending_edit(&mut app, field);
        app.world_mut()
            .get_mut::<EditableText>(field)
            .unwrap()
            .queue_edit(TextEdit::ImeSetCompose {
                value: "a".into(),
                cursor: None,
            });
        app.update();
        assert!(
            app.world()
                .resource::<Messages<TextFieldSubmitted>>()
                .is_empty()
        );
        let mut editable = app.world_mut().get_mut::<EditableText>(field).unwrap();
        assert!(editable.pending_edits.is_empty());
        assert!(editable.is_composing());
        editable.queue_edit(TextEdit::ImeCommit {
            value: "あ".into()
        });
        app.update();
        assert!(
            !app.world()
                .get::<EditableText>(field)
                .unwrap()
                .is_composing()
        );
        let submitted = only_message::<TextFieldSubmitted>(&app);
        assert_eq!(submitted.field, field);
        assert_eq!(submitted.text, "xあ");
        app.update();
        let messages = app.world().resource::<Messages<TextFieldSubmitted>>();
        assert_eq!(messages.iter_current_update_messages().len(), 0);
    }

    #[test]
    fn despawning_a_field_drops_its_waiting_submission() {
        let scratch = Scratch::new("field-pending-despawn");
        let (mut app, field) = focused_field(&scratch, 12);
        enter_with_pending_edit(&mut app, field);
        app.world_mut().entity_mut(field).despawn();
        app.update();
        assert!(
            app.world()
                .resource::<Messages<TextFieldSubmitted>>()
                .is_empty()
        );
    }

    #[test]
    fn enter_accepting_composition_does_not_submit() {
        let scratch = Scratch::new("field-compose");
        let (mut app, field) = focused_field(&scratch, 12);
        app.world_mut()
            .get_mut::<EditableText>(field)
            .unwrap()
            .queue_edit(TextEdit::ImeSetCompose {
                value: "a".into(),
                cursor: None,
            });
        app.update();
        let mut editable = app.world_mut().get_mut::<EditableText>(field).unwrap();
        assert!(editable.is_composing());
        editable.queue_edit(TextEdit::ImeCommit {
            value: "あ".into()
        });
        key(&mut app, KeyCode::Enter, Key::Enter, ButtonState::Pressed);
        assert_eq!(
            text_field_value(app.world().get::<EditableText>(field).unwrap()),
            "あ"
        );
        assert!(
            app.world()
                .resource::<Messages<TextFieldSubmitted>>()
                .is_empty()
        );
    }

    #[test]
    fn clicking_outside_blurs_the_well_without_submitting() {
        let scratch = Scratch::new("field-blur");
        let (mut app, field) = focused_field(&scratch, 12);
        let well = app.world().get::<ChildOf>(field).unwrap().parent();
        assert_surface(&app, well);
        assert_eq!(
            app.world().get::<Outline>(well),
            theme().focus_outline.as_ref()
        );
        press_and_release(&mut app, Vec2::splat(10.));
        let screen = root(&mut app);
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(screen));
        assert!(app.world().get::<Outline>(well).is_none());
        assert!(
            app.world()
                .resource::<Messages<TextFieldSubmitted>>()
                .is_empty()
        );
    }

    #[test]
    fn max_chars_stops_typing() {
        let scratch = Scratch::new("field-limit");
        let (mut app, field) = focused_field(&scratch, 3);
        for (code, letter) in [
            (KeyCode::KeyA, "a"),
            (KeyCode::KeyB, "b"),
            (KeyCode::KeyC, "c"),
            (KeyCode::KeyD, "d"),
        ] {
            tap(&mut app, code, Key::Character(letter.into()));
        }
        assert_eq!(
            text_field_value(app.world().get::<EditableText>(field).unwrap()),
            "abc"
        );
    }

    #[test]
    fn settings_keys_wait_while_a_field_is_focused() {
        let scratch = Scratch::new("field-keys");
        let (mut app, field) = focused_field(&scratch, 12);
        let before = menu_focus(&app);
        tap(&mut app, KeyCode::ArrowDown, Key::ArrowDown);
        assert_eq!(menu_focus(&app), before);
        tap(&mut app, KeyCode::Tab, Key::Tab);
        assert_eq!(menu_focus(&app), before);
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(field));
    }

    #[test]
    fn escape_unfocuses_then_closes() {
        let scratch = Scratch::new("field-escape");
        let (mut app, _) = focused_field(&scratch, 12);
        key(&mut app, KeyCode::Escape, Key::Escape, ButtonState::Pressed);
        assert!(app.world().contains_resource::<SettingsOpen>());
        assert_eq!(app.world().resource::<InputFocus>().get(), None);
        key(
            &mut app,
            KeyCode::Escape,
            Key::Escape,
            ButtonState::Released,
        );
        tap(&mut app, KeyCode::Escape, Key::Escape);
        assert!(!app.world().contains_resource::<SettingsOpen>());
    }

    fn list(scratch: &Scratch, on: bool) -> (App, ListRow) {
        let (mut app, area) = styled_news(scratch, &theme());
        let style = app.world().resource::<ScreenStyle>().clone();
        let row = spawn_list_row(
            &mut app.world_mut().commands(),
            area,
            ListRowSpec {
                label: "L".repeat(40),
                detail: "d".repeat(200),
                switch: Some(on),
                button: Some("Remove".into()),
            },
            &style,
        );
        show_news(&mut app);
        (app, row)
    }

    fn assert_switch(app: &App, switch: Entity, on: bool) {
        let style = app.world().resource::<ScreenStyle>();
        let selected = style.selection.as_ref().unwrap();
        let (face, fill, ink) = if on {
            (&selected.raised, selected.background, selected.text)
        } else {
            (&style.button, Color::NONE, style.text)
        };
        let caption = app.world().get::<RowButton>(switch).unwrap().caption;
        assert_eq!(raised_of(app, switch), look_of(face));
        assert_eq!(app.world().get::<BackgroundColor>(switch).unwrap().0, fill);
        assert_eq!(app.world().get::<TextColor>(caption).unwrap().0, ink);
        assert_eq!(
            &app.world().get::<Text>(caption).unwrap().0,
            switch_text(style, on)
        );
    }

    #[test]
    fn list_row_switch_sends_toggled_and_repaints() {
        for initial in [false, true] {
            let scratch = Scratch::new("list-switch");
            let (mut app, row) = list(&scratch, initial);
            let switch = row.switch.unwrap();
            assert_switch(&app, switch, initial);
            click(&mut app, switch);
            let toggled = only_message::<ListRowToggled>(&app);
            assert_eq!(toggled.switch, switch);
            assert_eq!(toggled.on, !initial);
            assert_switch(&app, switch, !initial);
        }
    }

    #[test]
    fn long_text_stays_inside_the_row_and_panel() {
        let scratch = Scratch::new("list-long");
        let (app, row) = list(&scratch, false);
        assert_surface(&app, row.root);
        let panel = panel_bounds(&app);
        let line = bounds(&app, row.root);
        assert!(panel.contains(line.min) && panel.contains(line.max));
        let column = app.world().get::<ChildOf>(row.detail).unwrap().parent();
        let switch = bounds(&app, row.switch.unwrap());
        for child in app.world().get::<Children>(column).unwrap().iter() {
            let text = bounds(&app, child);
            assert!(line.contains(text.min) && line.contains(text.max));
            assert!(text.max.x <= switch.min.x - GAP);
        }
    }

    #[test]
    fn list_row_button_sends_pressed() {
        let scratch = Scratch::new("list-button");
        let (mut app, row) = list(&scratch, false);
        let button = row.button.unwrap();
        click(&mut app, button);
        assert_eq!(only_message::<ListRowPressed>(&app).button, button);
    }

    #[test]
    fn list_row_clickables_have_44px_and_12px() {
        let scratch = Scratch::new("list-layout");
        let (app, row) = list(&scratch, false);
        let text = app.world().get::<ChildOf>(row.detail).unwrap().parent();
        let switch = bounds(&app, row.switch.unwrap());
        let button = bounds(&app, row.button.unwrap());
        assert!(switch.height() >= 44. && button.height() >= 44.);
        assert!(switch.min.x - bounds(&app, text).max.x >= 12.);
        assert!(button.min.x - switch.max.x >= 12.);
    }
}
