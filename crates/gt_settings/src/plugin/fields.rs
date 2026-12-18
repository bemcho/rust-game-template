//! Settings controls for game-owned tab content.
use bevy::input_focus::{InputFocus, tab_navigation::TabIndex};
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextSystems, TextCursorStyle};
use bevy::ui_widgets::TextInput;

use super::ScreenStyle;
use super::raised::RaisedNode;
use super::screen::{label, row_layout, text_font};

const HEIGHT: f32 = 44.;
const GAP: f32 = 12.;

pub(super) fn add(app: &mut App) {
    app.add_systems(Update, paint_buttons).add_systems(
        PostUpdate,
        (show_placeholders, submit).after(EditableTextSystems),
    );
}

pub struct TextFieldSpec {
    pub placeholder: String,
    pub max_chars: usize,
}

/// Enter submits the current value without clearing it.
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
                height: px(HEIGHT),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                margin: UiRect::vertical(px(GAP)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(style.dim.with_alpha(0.12)),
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
    commands.entity(field).insert(TextField { placeholder });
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

fn submit(
    focus: Option<Res<InputFocus>>,
    keys: Res<ButtonInput<KeyCode>>,
    fields: Query<&EditableText, With<TextField>>,
    mut submissions: MessageWriter<TextFieldSubmitted>,
) {
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter])
        && let Some(field) = focus.and_then(|focus| focus.get())
        && let Ok(editable) = fields.get(field)
        && !editable.is_composing()
    {
        submissions.write(TextFieldSubmitted {
            field,
            text: text_field_value(editable),
        });
    }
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
struct RowButton;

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
                ..row_layout(style, false)
            },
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
        .with_child(label(spec.label, style.text, style, None))
        .id();
    let detail = commands
        .spawn((label(spec.detail, style.dim, style, None), ChildOf(text)))
        .id();
    let switch = spec.switch.map(|mut on| {
        let (switch, caption) = row_button(commands, root, switch_text(style, on), style);
        commands.entity(switch).observe(
            move |click: On<PointerClick>,
                  style: Res<ScreenStyle>,
                  mut labels: Query<&mut Text>,
                  mut toggles: MessageWriter<ListRowToggled>| {
                if click.button == PointerButton::Primary {
                    on = !on;
                    labels
                        .get_mut(caption)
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
        let (button, _) = row_button(commands, root, &caption, style);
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
    style: &ScreenStyle,
) -> (Entity, Entity) {
    let button = commands
        .spawn((
            RowButton,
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
    (button, text)
}

fn paint_buttons(
    mut commands: Commands,
    style: Res<ScreenStyle>,
    mut buttons: Query<RaisedNode, Added<RowButton>>,
) {
    for mut button in &mut buttons {
        button.paint(&mut commands, &style.button);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SettingsOpen;
    use crate::plugin::screen::tests::{
        bounds, menu_focus, open_news, press_and_release, primary_window, show_news,
    };
    use crate::plugin::tests::Scratch;
    use bevy::input::ButtonState;
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input_focus::{
        InputDispatchPlugin, InputFocusPlugin, pointer_focus::PointerFocusPlugin,
    };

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

    fn focused_field(scratch: &Scratch, max_chars: usize) -> (App, Entity) {
        let (mut app, area) = open_news(scratch);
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
        app.update();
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

    fn list(scratch: &Scratch) -> (App, ListRow) {
        let (mut app, area) = open_news(scratch);
        let style = app.world().resource::<ScreenStyle>().clone();
        let row = spawn_list_row(
            &mut app.world_mut().commands(),
            area,
            ListRowSpec {
                label: "Source".into(),
                detail: "Last checked".into(),
                switch: Some(false),
                button: Some("Remove".into()),
            },
            &style,
        );
        show_news(&mut app);
        (app, row)
    }

    #[test]
    fn list_row_switch_sends_toggled() {
        let scratch = Scratch::new("list-switch");
        let (mut app, row) = list(&scratch);
        let switch = row.switch.unwrap();
        click(&mut app, switch);
        let toggled = only_message::<ListRowToggled>(&app);
        assert_eq!(toggled.switch, switch);
        assert!(toggled.on);
        click(&mut app, switch);
        assert!(!only_message::<ListRowToggled>(&app).on);
    }

    #[test]
    fn list_row_button_sends_pressed() {
        let scratch = Scratch::new("list-button");
        let (mut app, row) = list(&scratch);
        let button = row.button.unwrap();
        click(&mut app, button);
        assert_eq!(only_message::<ListRowPressed>(&app).button, button);
    }

    #[test]
    fn list_row_clickables_have_44px_and_12px() {
        let scratch = Scratch::new("list-layout");
        let (app, row) = list(&scratch);
        let text = app.world().get::<ChildOf>(row.detail).unwrap().parent();
        let switch = bounds(&app, row.switch.unwrap());
        let button = bounds(&app, row.button.unwrap());
        assert!(switch.height() >= 44. && button.height() >= 44.);
        assert!(switch.min.x - bounds(&app, text).max.x >= 12.);
        assert!(button.min.x - switch.max.x >= 12.);
    }
}
