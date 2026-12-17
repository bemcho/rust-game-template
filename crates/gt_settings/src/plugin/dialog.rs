//! Dialogs: a list and a yes/no question over the window, in the game's look.
//! They read the menu keys and the pointer and say what was chosen; the game
//! acts on it.

mod clicks;
mod draw;

use std::sync::{Arc, LazyLock};

use bevy::asset::StrongHandle;
use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::schedule::common_conditions::any_with_component;
use bevy::ecs::world::DeferredWorld;
use bevy::input::mouse::MouseScrollPixelsPerLine;
use bevy::picking::PickingSettings;
use bevy::prelude::*;
use bevy::text::{FontSize, LineBreak, TextLayout};
use bevy::ui::{InteractionDisabled, Pressed, UiGlobalTransform, UiSystems};

use clicks::{DialogClicks, LastClick, RefusedPresses};
use draw::{Drawn, draw_dialogs, hide_dialogs, paint_raised, sample_entrances, show_row_deletes};

use super::hover::{self, CursorHover, HoverSystems, WidgetHover};
use super::keys::menu_keys;
use super::motion::{Motion, MotionClock};
use super::raised::HeldBy;
use super::row_scroll::{RowScroll, scroll_limit};
use super::screen::stop_pointer_events;
use super::{HoverItem, MenuMoved, SettingsOpen, WidgetMoved, WidgetSystems};
use crate::dialog::{
    AnswerOrder, DialogChoice, DialogDirection, DialogInput, DialogRow, DialogState, MenuKey,
    MenuMove,
};
use crate::{Raised, SelectionLook};

/// What a game has of the dialogs: add it beside the settings plugin. No dialog
/// exists until the game spawns a [`Dialog`].
pub struct DialogPlugin;

impl Plugin for DialogPlugin {
    fn build(&self, app: &mut App) {
        hover::ensure(app);
        app.add_message::<DialogChosen>()
            .add_message::<MenuMoved>()
            .add_message::<WidgetMoved>()
            .init_resource::<DialogDefaults>()
            .init_resource::<super::ReduceMotion>()
            .init_resource::<DialogInputs>()
            .init_resource::<LastClick>()
            .init_resource::<RefusedPresses>()
            .init_resource::<PickingSettings>()
            .configure_sets(
                Update,
                (
                    DialogSystems::Keys.run_if(any_with_component::<Dialog>),
                    DialogSystems::Input,
                    DialogSystems::Draw.run_if(any_with_component::<Dialog>),
                )
                    .chain(),
            )
            .configure_sets(Update, HoverSystems::Track.before(DialogSystems::Draw))
            .add_systems(
                Update,
                (
                    read_dialog_keys.in_set(DialogSystems::Keys),
                    // Every frame, also with no dialog: an input queued for one
                    // that is gone must never act on a dialog opened later.
                    run_dialogs
                        .in_set(DialogSystems::Input)
                        .in_set(WidgetSystems::Moved),
                    (
                        open_dialogs,
                        draw_dialogs,
                        show_row_deletes,
                        paint_raised,
                        sample_entrances,
                    )
                        .chain()
                        .in_set(DialogSystems::Draw),
                ),
            )
            // Before visibility propagates, so a panel is hidden in the frame the
            // settings screen opens, and one built under it never shows.
            .add_systems(
                PostUpdate,
                (
                    hide_dialogs.before(VisibilitySystems::VisibilityPropagate),
                    reveal_lit_rows.after(UiSystems::Layout),
                ),
            )
            .add_observer(hover_row)
            .add_observer(hover_answer)
            .add_observer(hover_delete)
            .add_observer(hover_back)
            .add_observer(click_row)
            .add_observer(click_answer)
            .add_observer(click_delete)
            .add_observer(click_back)
            .add_observer(scroll_rows)
            .add_observer(note_press);
    }
}

/// The dialogs' systems, in `Update`, in this order.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogSystems {
    /// Reads the top dialog's keys. **Gate it** with a condition taken before
    /// `Update`, such as `gt_hud::keys_on_world()`, never with [`SettingsOpen`]:
    /// that changes inside `Update`, so the Esc that closes the settings screen
    /// would reach the dialog under it too.
    ///
    /// [`SettingsOpen`]: super::SettingsOpen
    Keys,
    /// Runs the queued inputs, in order, and writes [`DialogChosen`]. Act on it
    /// `.after(Input).before(Draw)`, so the rows you change are drawn and the
    /// cursor fitted in the same frame.
    Input,
    /// Covers the window, and draws what the dialogs hold.
    Draw,
}

/// A dialog: a list of rows and the questions they ask. Spawn it to open the
/// dialog, despawn it to close it; put your own markers on the same entity.
/// Its required [`DialogStyle`] picks up [`DialogDefaults`] before spawn
/// observers run (unless an earlier `Dialog` add hook of your own changes its
/// `mono_font` first: see `todo-issues.md`). A style supplied with the dialog
/// takes precedence.
/// The root's `Node`, `GlobalZIndex` and `BackgroundColor` are the crate's, and
/// so are its children: they are built again whenever the dialog changes, and
/// any child of your own is despawned with them.
///
/// A key pressed in the frame a dialog appears is read by it, and the Enter that
/// opened it would pick its first row: spawn it from a system that runs after
/// [`DialogSystems::Keys`], or a frame after the press.
#[derive(Component, Clone, Debug, Default, PartialEq)]
#[require(
    ImplicitDialogStyle,
    Node,
    DialogCursor,
    RowScroll,
    DialogStyle = DialogStyle::required()
)]
pub struct Dialog {
    pub title: String,
    /// Shown under the title or under the list, as [`DialogStyle::hint_under_title`]
    /// says; none when empty.
    pub hint: String,
    pub rows: Vec<DialogRow>,
    pub direction: DialogDirection,
    /// The word of the button that deletes a row, drawn where
    /// [`DialogStyle::delete_place`] says while a row may be deleted. `None`: no
    /// such button (the Delete key still asks).
    pub delete_button: Option<String>,
}

/// Style copied when a dialog opens without its own style component.
#[derive(Resource, Default)]
pub struct DialogDefaults(pub DialogStyle);

/// A dialog's cursor and the question it waits on. Insert one to open a dialog
/// on another row than the first.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Deref)]
pub struct DialogCursor(DialogState);

impl DialogCursor {
    /// The cursor on `row`, nothing asked.
    pub fn at(row: usize) -> Self {
        Self(DialogState::at(row))
    }
}

/// A text's size, colour and layout.
#[derive(Clone, Debug)]
pub struct TextLook {
    pub size: FontSize,
    pub color: Color,
    pub layout: TextLayout,
}

impl PartialEq for TextLook {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
            && self.color == other.color
            && self.layout.justify == other.layout.justify
            && self.layout.linebreak == other.layout.linebreak
    }
}

/// Where the pointer finds Delete. The Delete key asks for the lit row either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeletePlace {
    /// One button below the rows, for the lit row. A mouse on its way there
    /// crosses the rows in between and lights them, so it suits a short list.
    #[default]
    BelowRows,
    /// A small button at the right end of every row that can be deleted, also of
    /// a disabled one, seen while its row is lit and no question is asked. Its
    /// room is always kept, so no text moves with the light.
    OnLitRow,
}

/// How a dialog looks. The defaults are neutral, as the settings screen's.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct DialogStyle {
    /// The dialog with the highest `z` has the keys and the pointer: give
    /// dialogs that may be open together different values.
    pub z: i32,
    /// The root, which covers the window.
    pub backdrop: Color,
    /// The box in the middle, holding everything else.
    pub panel: Node,
    pub panel_border: Color,
    pub panel_background: Color,
    pub raised: Raised,
    pub motion: Motion,
    /// `None` is Bevy's default font.
    pub font: Option<Handle<Font>>,
    /// The title font. Falls back to the body font when absent.
    pub heading_font: Option<Handle<Font>>,
    /// The answer, back and delete button font. Falls back to the body font when absent.
    pub button_font: Option<Handle<Font>>,
    /// The font for ASCII digits in row details. Falls back to the body font when absent.
    pub mono_font: Option<Handle<Font>>,
    pub title: TextLook,
    pub hint: TextLook,
    /// The hint goes under the title; else under the list.
    pub hint_under_title: bool,
    /// The list of rows; its `flex_direction` is the dialog's `direction`.
    pub list: Node,
    /// `Some`: the list of a [`DialogDirection::Column`] dialog scrolls in this
    /// node by whole rows, with the lit row in view. The node, which the
    /// [`DialogViewport`] wears, needs a height or a panel that bounds it, and
    /// takes the place of the list's `margin`. Give the list, not this node, a
    /// `padding` as room for a focus outline, and size both and the rows so that
    /// whole rows fit. The list follows inputs, redraws and size changes: a
    /// [`DialogCursor`] that a game inserts on an open dialog without changing
    /// the [`Dialog`] is not scrolled into view. `None`: every row shows.
    pub viewport: Option<Node>,
    pub row: Node,
    pub row_border: Color,
    pub row_background: Color,
    /// The lit row, and the lit answer.
    pub lit_background: Color,
    /// Text color on lit rows and buttons. Falls back to their usual text colors.
    pub lit_text: Option<Color>,
    pub row_text: TextLook,
    /// The text of a row that picks nothing.
    pub dim: Color,
    /// `Some`: a row shows its name in this node (to line the names up; with a
    /// `flex_shrink` of 0 a long detail cannot narrow it), then its detail.
    /// `None`: its name alone.
    pub name: Option<Node>,
    /// How a detail wraps that is longer than its row has room for.
    pub detail_linebreak: LineBreak,
    /// Which answer of a question stands left and is lit first.
    pub answers: AnswerOrder,
    /// The word of a button that goes back, as Escape does. It stands left of
    /// Delete while no question is asked. `None`: no such button.
    pub back_button: Option<String>,
    /// Where the button for [`Dialog::delete_button`] stands.
    pub delete_place: DeletePlace,
    /// Layout of the Delete on a row ([`DeletePlace::OnLitRow`]). It keeps to the
    /// row's right end and never shrinks; the row's `column_gap` parts it from the
    /// text. The rest of its look is the other buttons'.
    pub row_button: Node,
    /// The size of its word, whose color and layout are `button_text`'s.
    pub row_button_size: FontSize,
    /// The row of buttons under the list.
    pub buttons: Node,
    /// Layout of the answers, Back and the Delete below the rows. Their idle
    /// material is `button_raised`.
    pub button: Node,
    pub button_border: Color,
    pub button_background: Color,
    pub button_text: TextLook,
    pub button_raised: Raised,
    pub button_lit: Raised,
    /// Held material for either answer, Back and Delete. Empty keeps the unpressed look.
    pub button_pressed: Raised,
    /// Persistent material and ink for enabled selected rows and selected
    /// answers. Takes precedence over lit and pressed materials on those controls.
    pub selection: Option<SelectionLook>,
    /// Keyboard focus outline. Replaces the stock highlight when `selection`
    /// is absent, and accompanies the selected material otherwise.
    pub focus_outline: Option<Outline>,
}

#[derive(Component, Default)]
#[component(on_add = resolve_dialog_defaults)]
struct ImplicitDialogStyle;

// Bevy skips the style constructor if a style was supplied or already exists.
// Use a private handle's allocation to identify the constructed value. Other
// font handles can share its asset ID, so compare allocation identity instead.
static IMPLICIT_STYLE_TAG: LazyLock<Arc<StrongHandle>> = LazyLock::new(|| {
    let Handle::Strong(tag) = Assets::<Font>::default().reserve_handle() else {
        unreachable!("reserving a handle returns a strong handle");
    };
    tag
});

impl DialogStyle {
    fn required() -> Self {
        Self {
            mono_font: Some(Handle::Strong(Arc::clone(&IMPLICIT_STYLE_TAG))),
            ..default()
        }
    }
}

fn resolve_dialog_defaults(mut world: DeferredWorld, HookContext { entity, .. }: HookContext) {
    // Drop the marker so a later dialog insertion can resolve a new style.
    world
        .commands()
        .entity(entity)
        .try_remove::<ImplicitDialogStyle>();
    let style = world.get::<DialogStyle>(entity).unwrap();
    let Some(Handle::Strong(font)) = &style.mono_font else {
        return;
    };
    if !Arc::ptr_eq(font, &IMPLICIT_STYLE_TAG) {
        return;
    }
    let defaults = world
        .get_resource::<DialogDefaults>()
        .map(|defaults| defaults.0.clone());
    // The style is already present, and Add/Insert observers run after add hooks.
    let mut style = world.get_mut::<DialogStyle>(entity).unwrap();
    if let Some(defaults) = defaults {
        *style = defaults;
    } else {
        style.mono_font = None;
    }
}

impl DialogStyle {
    fn paints_widgets(&self) -> bool {
        self.motion.moves_widgets()
            || self.button_raised != Raised::default()
            || self.button_lit != Raised::default()
            || self.button_pressed != Raised::default()
            || self.selection.is_some()
            || self.focus_outline.is_some()
    }
}

impl Default for DialogStyle {
    fn default() -> Self {
        let text = Color::srgb(0.88, 0.88, 0.88);
        let dim = Color::srgb(0.55, 0.55, 0.6);
        let look = |size: f32, color: Color| TextLook {
            size: FontSize::Px(size),
            color,
            layout: TextLayout::default(),
        };
        Self {
            z: 950,
            backdrop: Color::NONE,
            panel: Node {
                min_width: px(320),
                flex_direction: FlexDirection::Column,
                row_gap: px(10),
                padding: UiRect::all(px(20)),
                border: UiRect::all(px(1)),
                ..default()
            },
            panel_border: dim,
            panel_background: Color::srgba(0.08, 0.08, 0.1, 0.99),
            raised: Raised::default(),
            motion: Motion::default(),
            font: None,
            heading_font: None,
            button_font: None,
            mono_font: None,
            title: look(26.0, text),
            hint: look(16.0, dim),
            hint_under_title: false,
            list: Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(4),
                ..default()
            },
            viewport: None,
            row: Node {
                column_gap: px(16),
                padding: UiRect::axes(px(10), px(4)),
                ..default()
            },
            row_border: Color::NONE,
            row_background: Color::NONE,
            // The settings screen's selected colour, faint, as its row band.
            lit_background: Color::srgba(1.0, 0.8, 0.35, 0.06),
            lit_text: None,
            row_text: look(20.0, text),
            dim,
            name: None,
            detail_linebreak: LineBreak::NoWrap,
            answers: AnswerOrder::default(),
            back_button: None,
            delete_place: DeletePlace::default(),
            row_button: Node {
                align_self: AlignSelf::Center,
                padding: UiRect::axes(px(8), px(2)),
                border: UiRect::all(px(1)),
                ..default()
            },
            row_button_size: FontSize::Px(14.0),
            buttons: Node {
                justify_content: JustifyContent::Center,
                column_gap: px(12),
                ..default()
            },
            button: Node {
                padding: UiRect::axes(px(12), px(4)),
                border: UiRect::all(px(1)),
                ..default()
            },
            button_border: dim,
            button_background: Color::NONE,
            button_text: look(20.0, text),
            button_raised: Raised::default(),
            button_lit: Raised::default(),
            button_pressed: Raised::default(),
            selection: None,
            focus_outline: None,
        }
    }
}

/// What a dialog's player chose. The game acts on it between
/// [`DialogSystems::Input`] and [`DialogSystems::Draw`].
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogChosen {
    pub dialog: Entity,
    pub choice: DialogChoice,
}

/// The box in a dialog's middle.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogPanel;

/// A dialog's title line (the question's text while one is asked).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogTitle;

/// A dialog's hint line.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogHint;

/// The node that a dialog's list scrolls in, when [`DialogStyle::viewport`] is
/// set. Its `ComputedNode` says after layout whether rows lie below: compare
/// `content_size` with `size` and `scroll_position`. It is a new entity whenever
/// the dialog is drawn again.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogViewport {
    pub dialog: Entity,
}

/// The size a viewport had when its lit row was last brought into view: none yet
/// for a new one.
#[derive(Component, Default)]
struct RevealedAt(Vec2);

/// A row of a dialog.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogRowNode {
    pub dialog: Entity,
    pub row: usize,
}

/// One of the two answer buttons of a question.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogAnswer {
    pub dialog: Entity,
    pub yes: bool,
}

/// The button that goes back.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogBack {
    pub dialog: Entity,
}

/// A button that deletes a row.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogDelete {
    pub dialog: Entity,
    /// The row it stands on and deletes. `None`: it stands below the rows and
    /// deletes the lit one.
    pub row: Option<usize>,
}

impl DialogDelete {
    /// Whether a click on it would ask its question now.
    fn can_ask(&self, dialog: &Dialog, cursor: &DialogCursor) -> bool {
        cursor.0.can_delete(&dialog.rows) && self.row.is_none_or(|row| row == cursor.lit())
    }

    fn input(&self) -> DialogInput {
        self.row.map_or(DialogInput::Delete, DialogInput::DeleteRow)
    }
}

/// The inputs of the frame, for the dialogs they are for: the pointer's first
/// (it is queued in `PreUpdate`), then the keys'.
#[derive(Resource, Default)]
pub(super) struct DialogInputs(Vec<(Entity, QueuedInput)>);

impl DialogInputs {
    pub(super) fn discard(&mut self, dialog: Entity) {
        self.0.retain(|(owner, _)| *owner != dialog);
    }
}

enum QueuedInput {
    Menu(DialogInput, Option<Entity>),
    HoverDelete(Entity, DialogDelete),
    HoverBack(Entity),
}

/// The dialog that has the input: the highest `z`.
pub(super) fn top_dialog(dialogs: impl Iterator<Item = (Entity, i32)>) -> Option<Entity> {
    dialogs.max_by_key(|&(_, z)| z).map(|(dialog, _)| dialog)
}

/// On moving, not on entering: a row drawn under a resting pointer must not
/// take the cursor from the keys.
fn hover_row(
    event: On<PointerMove>,
    rows: Query<&DialogRowNode>,
    mut inputs: ResMut<DialogInputs>,
    widgets: WidgetHover,
    mut hover: ResMut<HoverItem>,
) {
    if let Ok(row) = rows.get(event.entity) {
        let entry = widgets.entered(&event, &mut hover).then_some(event.entity);
        inputs.0.push((
            row.dialog,
            QueuedInput::Menu(DialogInput::Hover(row.row), entry),
        ));
    }
}

/// The pointer moving over an answer button lights it, as Left and Right do:
/// the question's two answers are a row of two, and the lit one is the cursor.
fn hover_answer(
    event: On<PointerMove>,
    answers: Query<&DialogAnswer>,
    mut inputs: ResMut<DialogInputs>,
    widgets: WidgetHover,
    mut hover: ResMut<HoverItem>,
) {
    if let Ok(answer) = answers.get(event.entity) {
        let entry = widgets.entered(&event, &mut hover).then_some(event.entity);
        inputs.0.push((
            answer.dialog,
            QueuedInput::Menu(DialogInput::HoverAnswer(answer.yes), entry),
        ));
    }
}

fn hover_delete(
    event: On<PointerMove>,
    buttons: Query<&DialogDelete>,
    mut inputs: ResMut<DialogInputs>,
    widgets: WidgetHover,
    mut hover: ResMut<HoverItem>,
) {
    if let Ok(button) = buttons.get(event.entity)
        && widgets.entered(&event, &mut hover)
    {
        inputs.0.push((
            button.dialog,
            QueuedInput::HoverDelete(event.entity, *button),
        ));
    }
}

fn hover_back(
    event: On<PointerMove>,
    buttons: Query<&DialogBack>,
    mut inputs: ResMut<DialogInputs>,
    widgets: WidgetHover,
    mut hover: ResMut<HoverItem>,
) {
    if let Ok(button) = buttons.get(event.entity)
        && widgets.entered(&event, &mut hover)
    {
        inputs
            .0
            .push((button.dialog, QueuedInput::HoverBack(event.entity)));
    }
}

/// A primary click on a row. It bubbles up from the row and stops there, as the
/// settings screen's clicks do.
fn click_row(mut click: On<PointerClick>, rows: Query<&DialogRowNode>, mut clicks: DialogClicks) {
    if let Ok(row) = rows.get(click.entity) {
        clicks.queue(&mut click, row.dialog, DialogInput::Click(row.row));
    }
}

fn click_answer(
    mut click: On<PointerClick>,
    answers: Query<&DialogAnswer>,
    mut clicks: DialogClicks,
) {
    if let Ok(answer) = answers.get(click.entity) {
        clicks.queue(&mut click, answer.dialog, DialogInput::Answer(answer.yes));
    }
}

fn click_delete(
    mut click: On<PointerClick>,
    buttons: Query<&DialogDelete>,
    mut clicks: DialogClicks,
) {
    if let Ok(button) = buttons.get(click.entity) {
        clicks.queue(&mut click, button.dialog, button.input());
    }
}

/// Back is Escape for the pointer.
fn click_back(mut click: On<PointerClick>, buttons: Query<&DialogBack>, mut clicks: DialogClicks) {
    if let Ok(button) = buttons.get(click.entity) {
        let escape = DialogInput::Key(MenuKey::Back);
        clicks.queue(&mut click, button.dialog, escape);
    }
}

/// Wheel and trackpad events bubble from the row under the pointer to the
/// viewport. The rows move after the next layout.
fn scroll_rows(
    mut event: On<PointerScroll>,
    viewports: Query<(&DialogViewport, &ComputedNode)>,
    mut scrolls: Query<&mut RowScroll>,
    conversion: Res<MouseScrollPixelsPerLine>,
) {
    let Ok((viewport, node)) = viewports.get(event.entity) else {
        return;
    };
    event.propagate(false);
    if let Ok(mut scroll) = scrolls.get_mut(viewport.dialog) {
        scroll.wheel(event.to_pixels(&conversion).y, scroll_limit(node));
    }
}

type ListViewport = (
    &'static DialogViewport,
    &'static mut RevealedAt,
    &'static ComputedNode,
    &'static Children,
    &'static mut ScrollPosition,
);

/// After layout, so that new rows have their real height and position. A list
/// that was drawn again or resized shows its lit row, also if the player had
/// scrolled away from it. Bevy applies the offset at the next layout.
fn reveal_lit_rows(
    mut viewports: Query<ListViewport>,
    mut dialogs: Query<(&DialogCursor, &mut RowScroll)>,
    children: Query<&Children>,
    layout: Query<(&ComputedNode, &UiGlobalTransform)>,
) {
    for (viewport, mut revealed_at, view, content, mut shown) in &mut viewports {
        let list = content[0];
        let (Ok((cursor, mut scroll)), Ok(rows), Ok(column)) = (
            dialogs.get_mut(viewport.dialog),
            children.get(list),
            layout.get(list),
        ) else {
            continue;
        };
        scroll.reveal_selected |= revealed_at.0 != view.size();
        let Some(offset) = scroll.offset(cursor.lit(), view, column, rows, &layout, shown.y) else {
            continue;
        };
        revealed_at.0 = view.size();
        scroll.settle();
        if shown.y != offset {
            shown.y = offset;
        }
    }
}

type PressTargets = (
    Option<&'static DialogAnswer>,
    Option<&'static DialogBack>,
    Option<&'static DialogDelete>,
    Option<&'static CursorHover>,
    Option<&'static super::Hoverable>,
);

type DialogInputNode = Or<(
    With<DialogRowNode>,
    With<DialogAnswer>,
    With<DialogBack>,
    With<DialogDelete>,
)>;

/// Judges every primary press on an input of a dialog, before anything else can
/// turn it away, and makes a button that takes it look held. The press stops at
/// the first input it reaches, the one the player pressed: a row's Delete stands
/// inside its row, and a second verdict there would replace the button's.
fn note_press(
    mut press: On<PointerPress>,
    inputs: Query<(), DialogInputNode>,
    buttons: Query<PressTargets, Without<InteractionDisabled>>,
    dialogs: Query<(Entity, &Dialog, &DialogCursor, &DialogStyle)>,
    settings: Option<Res<SettingsOpen>>,
    mut clicks: DialogClicks,
    mut commands: Commands,
) {
    if press.button != PointerButton::Primary || !inputs.contains(press.entity) {
        return;
    }
    press.propagate(false);
    let refused = clicks.judge(&press);
    if refused || settings.is_some() {
        return;
    }
    let Ok((answer, back, delete, cursor_hover, hoverable)) = buttons.get(press.entity) else {
        return;
    };
    let Some(owner) = answer
        .map(|a| a.dialog)
        .or_else(|| back.map(|b| b.dialog))
        .or_else(|| delete.map(|d| d.dialog))
    else {
        return;
    };
    let item = hoverable
        .copied()
        .or_else(|| cursor_hover.map(|item| item.0));
    let Ok((_, dialog, cursor, style)) = dialogs.get(owner) else {
        return;
    };
    let acts = delete.is_none_or(|delete| delete.can_ask(dialog, cursor));
    if ((style.motion.moves_widgets() && style.motion.press_px != 0.0)
        || style.button_pressed != Raised::default())
        && acts
        && item.is_some_and(|item| item.live)
        && top_dialog(
            dialogs
                .iter()
                .map(|(entity, _, _, style)| (entity, style.z)),
        ) == Some(owner)
    {
        commands
            .entity(press.entity)
            .insert((Pressed, HeldBy(press.pointer.id)));
    }
}

/// Queues the menu keys of the frame for the top dialog.
fn read_dialog_keys(
    keys: Res<ButtonInput<KeyCode>>,
    dialogs: Query<(Entity, &DialogStyle), With<Dialog>>,
    mut inputs: ResMut<DialogInputs>,
) {
    let Some(top) = top_dialog(dialogs.iter().map(|(dialog, style)| (dialog, style.z))) else {
        return;
    };
    let keys = menu_keys(&keys)
        .into_iter()
        .map(|key| (top, QueuedInput::Menu(DialogInput::Key(key), None)));
    inputs.0.extend(keys);
}

type InputDialog = (
    &'static Dialog,
    &'static DialogStyle,
    &'static mut DialogCursor,
    &'static mut RowScroll,
    Has<Drawn>,
    Has<super::PauseMenu>,
);

/// Runs the queued inputs, in order, on the top dialog's cursor, and says what
/// each moved. An input for another dialog, or for one that is gone, is dropped.
fn run_dialogs(
    mut inputs: ResMut<DialogInputs>,
    mut dialogs: Query<InputDialog>,
    styles: Query<(Entity, &DialogStyle), With<Dialog>>,
    (settings_open, handoff): (
        Option<Res<SettingsOpen>>,
        Option<Res<super::pause::SettingsHandoff>>,
    ),
    mut chosen: MessageWriter<DialogChosen>,
    mut moves: MessageWriter<MenuMoved>,
    mut widgets: MessageWriter<WidgetMoved>,
) {
    let top = top_dialog(styles.iter().map(|(dialog, style)| (dialog, style.z)));
    for (dialog, input) in inputs.0.drain(..) {
        if Some(dialog) != top {
            continue;
        }
        let Ok((content, style, mut cursor, mut scroll, drawn, pause)) = dialogs.get_mut(dialog)
        else {
            continue;
        };
        if pause && handoff.as_ref().is_some_and(|handoff| handoff.covered) {
            continue;
        }
        let widget_active = (drawn || pause) && settings_open.is_none();
        let (input, entry) = match input {
            QueuedInput::Menu(input, entry) => (input, entry),
            QueuedInput::HoverDelete(widget, button) => {
                if widget_active
                    && cursor.asking().is_none()
                    && (!style.paints_widgets() || button.can_ask(content, &cursor))
                {
                    widgets.write(WidgetMoved {
                        widget,
                        kind: MenuMove::Hover,
                    });
                }
                continue;
            }
            QueuedInput::HoverBack(widget) => {
                if widget_active && cursor.asking().is_none() {
                    widgets.write(WidgetMoved {
                        widget,
                        kind: MenuMove::Hover,
                    });
                }
                continue;
            }
        };
        let before = cursor.0.with_answers(style.answers);
        let mut state = before;
        let choice = state.input(&content.rows, content.direction, input);
        cursor.set_if_neq(DialogCursor(state));
        scroll.reveal_selected |= !input.is_hover();
        let moved = state.moved(&before, input, choice);
        if let Some(kind) = moved {
            moves.write(MenuMoved { kind });
        }
        if widget_active {
            let widget_move = match input {
                DialogInput::Hover(row)
                    if before.asking().is_none()
                        && content.rows.get(row).is_some_and(|row| row.enabled) =>
                {
                    entry.map(|widget| WidgetMoved {
                        widget,
                        kind: MenuMove::Hover,
                    })
                }
                DialogInput::HoverAnswer(_) if before.asking().is_some() => {
                    entry.map(|widget| WidgetMoved {
                        widget,
                        kind: MenuMove::Hover,
                    })
                }
                // A disabled click can still change legacy focus.
                DialogInput::Click(row) if content.rows.get(row).is_none_or(|row| !row.enabled) => {
                    None
                }
                DialogInput::Hover(_) | DialogInput::HoverAnswer(_) => None,
                _ => moved.map(|kind| WidgetMoved {
                    widget: dialog,
                    kind,
                }),
            };
            if let Some(message) = widget_move {
                widgets.write(message);
            }
        }
        if let Some(choice) = choice {
            chosen.write(DialogChosen { dialog, choice });
            if pause {
                // Only the top dialog can act. Drop the rest of the batch
                // before it changes the old page's cursor or emits cues.
                break;
            }
        }
    }
}

/// Makes a new dialog cover the window, and a restyled one wear its style. The
/// game's own components on the entity stay.
fn open_dialogs(
    mut commands: Commands,
    dialogs: Query<(Entity, Ref<DialogStyle>), With<Dialog>>,
    added: Query<(), Added<Dialog>>,
    clock: MotionClock,
) {
    for (dialog, style) in &dialogs {
        if !style.is_changed() {
            continue;
        }
        let mut root = commands.entity(dialog);
        root.insert((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            GlobalZIndex(style.z),
            BackgroundColor(style.backdrop),
        ));
        if added.contains(dialog) {
            if let Some(tween) = clock.entrance(style.motion) {
                root.insert(tween);
            }
            stop_pointer_events(&mut root);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    mod window;

    use std::time::Duration;

    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::Pointer;
    use bevy::picking::hover::HoverMap;
    use bevy::picking::pointer::{Location, PointerId};

    use super::super::tests::{watch_widgets, widget_moves};
    use super::*;
    use crate::dialog::{Asked, MenuMove, Question};
    use crate::plugin::Hoverable;

    /// What the dialogs said was chosen, collected every frame.
    #[derive(Resource, Default)]
    pub(super) struct Chosen(Vec<DialogChoice>);

    fn collect(mut chosen: ResMut<Chosen>, mut messages: MessageReader<DialogChosen>) {
        chosen
            .0
            .extend(messages.read().map(|message| message.choice));
    }

    /// What the dialogs said moved, collected every frame.
    #[derive(Resource, Default)]
    struct Moves(Vec<MenuMove>);

    fn collect_moves(mut moves: ResMut<Moves>, mut messages: MessageReader<MenuMoved>) {
        moves.0.extend(messages.read().map(|message| message.kind));
    }

    /// The game's own marker on a dialog's entity.
    #[derive(Component)]
    struct Mine;

    /// Clicks that reached the entity standing for the window.
    #[derive(Resource, Default)]
    struct Heard(usize);

    /// The app after its first frame: the plugin, a keyboard nobody clears, and
    /// a collector of what is chosen.
    pub(super) fn dialog_app() -> App {
        let mut app = dialog_app_before_its_first_frame();
        app.update();
        app
    }

    /// The same, as a game has it while it is still building: the schedule
    /// takes a set's conditions from here, before it first runs.
    fn dialog_app_before_its_first_frame() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, DialogPlugin))
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Chosen>()
            .init_resource::<Moves>()
            .init_resource::<Heard>()
            .add_systems(Update, (collect, collect_moves).after(DialogSystems::Input));
        app
    }

    pub(super) fn question() -> Question {
        Question {
            text: "sure?".into(),
            hint: "yes or no".into(),
            yes: "yes".into(),
            no: "no".into(),
        }
    }

    pub(super) fn rows(count: usize) -> Vec<DialogRow> {
        (0..count)
            .map(|row| DialogRow::new(format!("row {row}")))
            .collect()
    }

    pub(in crate::plugin) fn spawn_dialog(app: &mut App, z: i32, rows: Vec<DialogRow>) -> Entity {
        let dialog = Dialog { rows, ..default() };
        let style = DialogStyle { z, ..default() };
        app.world_mut().spawn((dialog, style)).id()
    }

    /// A row's node, as the drawing will make it (a loose entity, which the
    /// pointer's observers read all the same).
    fn row_node(app: &mut App, dialog: Entity, row: usize) -> Entity {
        app.world_mut().spawn(DialogRowNode { dialog, row }).id()
    }

    pub(super) fn cursor(app: &App, dialog: Entity) -> usize {
        app.world()
            .get::<DialogCursor>(dialog)
            .expect("a dialog")
            .lit()
    }

    pub(super) fn chosen(app: &App) -> Vec<DialogChoice> {
        app.world().resource::<Chosen>().0.clone()
    }

    /// What the dialogs said moved, and forgets it.
    fn moves(app: &mut App) -> Vec<MenuMove> {
        std::mem::take(&mut app.world_mut().resource_mut::<Moves>().0)
    }

    /// Presses `key` for a frame, then lets it go and ages it.
    pub(super) fn tap(app: &mut App, key: KeyCode) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
        app.update();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(key);
        keys.clear();
    }

    fn pointer() -> Pointer {
        let nowhere = NormalizedRenderTarget::None {
            width: 0,
            height: 0,
        };
        let location = Location {
            target: nowhere,
            position: Vec2::ZERO,
        };
        Pointer::new(PointerId::Mouse, location)
    }

    fn hit() -> HitData {
        HitData::new(Entity::PLACEHOLDER, 0.0, None, None)
    }

    /// Moves the clock on; no frame runs.
    pub(super) fn wait(app: &mut App, time: Duration) {
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(time);
    }

    /// Waits until the next click is no half of a double click.
    pub(in crate::plugin) fn wait_out_a_double_click(app: &mut App) {
        wait(app, 2 * PickingSettings::default().multi_click_interval);
    }

    /// A short click on `entity`, as picking reports it.
    fn click_event(entity: Entity, button: PointerButton) -> PointerClick {
        PointerClick {
            entity,
            pointer: pointer(),
            button,
            hit: hit(),
            duration: Duration::ZERO,
            count: 1,
        }
    }

    /// A click on `entity` without a press, which always acts; no frame runs.
    fn click_with(app: &mut App, entity: Entity, button: PointerButton) {
        app.world_mut().trigger(click_event(entity, button));
    }

    pub(in crate::plugin) fn click(app: &mut App, entity: Entity) {
        click_with(app, entity, PointerButton::Primary);
    }

    /// The pointer moving over `entity`; no frame runs.
    fn hover(app: &mut App, entity: Entity) {
        app.world_mut().trigger(PointerMove {
            entity,
            pointer: pointer(),
            hit: hit(),
            delta: Vec2::ONE,
        });
    }

    #[test]
    fn a_dialog_spawned_covers_the_window_at_its_z() {
        let mut app = dialog_app();
        let backdrop = Color::srgb(0.1, 0.2, 0.3);
        let style = DialogStyle {
            z: 700,
            backdrop,
            ..default()
        };
        let dialog = app.world_mut().spawn((Dialog::default(), style, Mine)).id();
        app.update();

        let root = app.world().entity(dialog);
        let node = root.get::<Node>().expect("a node");
        assert_eq!(node.position_type, PositionType::Absolute);
        assert_eq!((node.width, node.height), (percent(100), percent(100)));
        assert_eq!(node.justify_content, JustifyContent::Center);
        assert_eq!(node.align_items, AlignItems::Center);
        assert_eq!(root.get::<GlobalZIndex>(), Some(&GlobalZIndex(700)));
        assert_eq!(
            root.get::<BackgroundColor>(),
            Some(&BackgroundColor(backdrop))
        );
        assert!(root.contains::<Mine>(), "the game's marker stays");
        assert!(root.contains::<Dialog>());

        // A restyled dialog wears its new `z`.
        app.world_mut()
            .get_mut::<DialogStyle>(dialog)
            .expect("a style")
            .z = 800;
        app.update();
        let z = app.world().get::<GlobalZIndex>(dialog);
        assert_eq!(z, Some(&GlobalZIndex(800)));
    }

    #[test]
    fn keys_reach_only_the_top_dialog() {
        let mut app = dialog_app();
        let low = spawn_dialog(&mut app, 16, rows(3));
        let high = spawn_dialog(&mut app, 20, rows(3));
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(cursor(&app, high), 1);
        assert_eq!(cursor(&app, low), 0);
    }

    #[test]
    fn a_pointer_input_for_a_dialog_under_another_is_dropped() {
        let mut app = dialog_app();
        let low = spawn_dialog(&mut app, 16, rows(3));
        let high = spawn_dialog(&mut app, 20, rows(3));
        let under = row_node(&mut app, low, 1);
        click(&mut app, under);
        app.update();
        assert!(chosen(&app).is_empty());
        assert_eq!(cursor(&app, low), 0);
        assert_eq!(cursor(&app, high), 0);
    }

    #[test]
    fn pointer_inputs_come_before_keys_in_a_frame() {
        let mut app = dialog_app();
        let dialog = spawn_dialog(&mut app, 20, rows(3));
        let row = row_node(&mut app, dialog, 2);
        // The pointer's observers run in `PreUpdate`, the keys in `Update`:
        // Enter picks the row the pointer lit, not the first.
        hover(&mut app, row);
        tap(&mut app, KeyCode::Enter);
        assert_eq!(chosen(&app), [DialogChoice::Row(2)]);
    }

    #[test]
    fn only_the_primary_button_clicks() {
        let mut app = dialog_app();
        let mut asks = rows(2);
        asks[0].delete = Some(question());
        let dialog = spawn_dialog(&mut app, 20, asks);
        let row = row_node(&mut app, dialog, 1);
        let delete = app
            .world_mut()
            .spawn(DialogDelete { dialog, row: None })
            .id();
        let yes = app
            .world_mut()
            .spawn(DialogAnswer { dialog, yes: true })
            .id();
        let others = [PointerButton::Secondary, PointerButton::Middle];

        // A button that is not the primary one does nothing anywhere.
        for button in others {
            for entity in [row, delete, yes] {
                click_with(&mut app, entity, button);
            }
        }
        app.update();
        assert!(chosen(&app).is_empty());
        let state = *app.world().get::<DialogCursor>(dialog).expect("a cursor");
        assert_eq!((state.lit(), state.asking()), (0, None));

        // The primary one: the delete button asks, the answer answers, the row picks.
        click(&mut app, delete);
        app.update();
        let state = *app.world().get::<DialogCursor>(dialog).expect("a cursor");
        assert_eq!(state.asking(), Some((0, Asked::Delete)));
        click(&mut app, yes);
        click(&mut app, row);
        app.update();
        let answer = DialogChoice::Answer {
            row: 0,
            asked: Asked::Delete,
            yes: true,
        };
        assert_eq!(chosen(&app), [answer, DialogChoice::Row(1)]);
    }

    #[test]
    fn the_game_can_hold_the_keys_set() {
        // A game holds the set while it builds, as `gt_hud::keys_on_world()` does.
        let mut app = dialog_app_before_its_first_frame();
        app.configure_sets(Update, DialogSystems::Keys.run_if(|| false));
        app.update();
        let dialog = spawn_dialog(&mut app, 20, rows(3));
        let row = row_node(&mut app, dialog, 1);
        tap(&mut app, KeyCode::ArrowDown);
        tap(&mut app, KeyCode::Enter);
        assert_eq!(cursor(&app, dialog), 0, "the keys were read");
        assert!(chosen(&app).is_empty());
        // The pointer is not held.
        click(&mut app, row);
        app.update();
        assert_eq!(chosen(&app), [DialogChoice::Row(1)]);
    }

    #[test]
    fn an_input_for_a_despawned_dialog_is_dropped() {
        let mut app = dialog_app();
        let gone = spawn_dialog(&mut app, 20, rows(3));
        let row = row_node(&mut app, gone, 1);
        click(&mut app, row);
        app.world_mut().despawn(gone);
        // No dialog at all: the queue is drained all the same.
        app.update();
        assert!(chosen(&app).is_empty());
        let next = spawn_dialog(&mut app, 20, rows(3));
        app.update();
        assert!(chosen(&app).is_empty());
        assert_eq!(cursor(&app, next), 0);
    }

    #[test]
    fn a_second_enter_says_no_in_a_game_whose_dialogs_start_on_no() {
        let mut app = dialog_app();
        app.insert_resource(DialogDefaults(DialogStyle {
            answers: AnswerOrder::NoFirst,
            ..default()
        }));
        let mut asks = rows(1);
        asks[0].confirm = Some(question());
        asks[0].delete = Some(question());
        app.world_mut().spawn(Dialog {
            rows: asks,
            ..default()
        });
        for (opener, asked) in [
            (KeyCode::Enter, Asked::Pick),
            (KeyCode::Delete, Asked::Delete),
        ] {
            for (keys, yes) in [
                (&[KeyCode::Enter][..], false),
                (&[KeyCode::ArrowLeft, KeyCode::Enter][..], false),
                (&[KeyCode::ArrowRight, KeyCode::Enter][..], true),
                (&[KeyCode::ArrowRight, KeyCode::Escape][..], false),
            ] {
                tap(&mut app, opener);
                for &key in keys {
                    tap(&mut app, key);
                }
                let answer = DialogChoice::Answer { row: 0, asked, yes };
                assert_eq!(chosen(&app).last(), Some(&answer), "{opener:?}, {keys:?}");
            }
        }
        assert_eq!(chosen(&app).len(), 8, "one answer a question");
    }

    #[test]
    fn chosen_messages_come_in_input_order() {
        let mut app = dialog_app();
        let dialog = spawn_dialog(&mut app, 20, rows(3));
        let row = row_node(&mut app, dialog, 1);
        click(&mut app, row);
        tap(&mut app, KeyCode::Escape);
        assert_eq!(chosen(&app), [DialogChoice::Row(1), DialogChoice::Back]);
    }

    #[test]
    fn dialogs_read_the_keys_and_clear_nothing() {
        let mut app = dialog_app();
        let dialog = spawn_dialog(&mut app, 20, rows(3));
        app.update();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::Enter);
        keys.press(KeyCode::ArrowDown);
        let before = app
            .world()
            .resource_ref::<ButtonInput<KeyCode>>()
            .last_changed();
        app.update();
        let keys = app.world().resource_ref::<ButtonInput<KeyCode>>();
        // Read, though: Down moved the cursor and Enter picked the row it moved to.
        assert_eq!(chosen(&app), [DialogChoice::Row(1)]);
        assert_eq!(cursor(&app, dialog), 1);
        assert!(keys.just_pressed(KeyCode::Enter));
        assert!(keys.just_pressed(KeyCode::ArrowDown));
        assert_eq!(keys.last_changed(), before, "the keyboard was written to");
    }

    #[test]
    fn a_click_in_a_dialog_does_not_reach_the_window() {
        let mut app = dialog_app();
        // Picking's traversal reads `Window`, and a click bubbles only if the
        // world knows the component: a game has it from `WindowPlugin`.
        app.world_mut().register_component::<Window>();
        let window = app.world_mut().spawn_empty().id();
        app.world_mut()
            .entity_mut(window)
            .observe(|_: On<PointerClick>, mut heard: ResMut<Heard>| heard.0 += 1);
        // The window hears a click on itself, and one on a node of the game's own
        // under it (a control).
        click(&mut app, window);
        assert_eq!(
            app.world().resource::<Heard>().0,
            1,
            "a click on the window"
        );
        let bare = app.world_mut().spawn(ChildOf(window)).id();
        click(&mut app, bare);
        assert_eq!(
            app.world().resource::<Heard>().0,
            2,
            "a click on a bare child"
        );

        // One row, so that the update draws the panel, a title and a row: the
        // clicks below hit what the crate drew, not nodes of the test's own.
        let content = Dialog {
            title: "title".into(),
            rows: rows(1),
            ..default()
        };
        app.world_mut().spawn((content, ChildOf(window)));
        app.update();
        let world = app.world_mut();
        let mut drawn = world.query_filtered::<Entity, Or<(
            With<DialogPanel>,
            With<DialogTitle>,
            With<DialogRowNode>,
        )>>();
        let drawn: Vec<Entity> = drawn.iter(world).collect();
        assert_eq!(drawn.len(), 3, "the panel, the title and the row");
        for node in drawn {
            click(&mut app, node);
        }
        assert_eq!(
            app.world().resource::<Heard>().0,
            2,
            "a click inside a dialog"
        );
    }

    #[test]
    fn a_dialog_says_nothing_when_it_opens() {
        // Opening, drawing and fitting move nothing; a key in the frame it is
        // spawned in is the game's to keep away (see `Dialog`).
        let mut app = dialog_app();
        spawn_dialog(&mut app, 20, rows(3));
        app.update();
        app.update();
        assert!(moves(&mut app).is_empty());
    }

    #[test]
    fn a_dialog_spawned_after_input_cues_on_the_next_frame() {
        use bevy::ecs::schedule::common_conditions::run_once;

        let mut app = dialog_app();
        watch_widgets(&mut app);
        app.add_systems(
            Update,
            (|mut commands: Commands| {
                commands.spawn((
                    Dialog {
                        rows: rows(1),
                        ..default()
                    },
                    Mine,
                ));
            })
            .after(DialogSystems::Input)
            .before(DialogSystems::Draw)
            .run_if(run_once),
        );
        app.update();
        let world = app.world_mut();
        let dialog = world
            .query_filtered::<Entity, With<Mine>>()
            .single(world)
            .unwrap();
        drawn_row(&mut app, dialog, 0);
        assert!(widget_moves(&mut app).is_empty());

        tap(&mut app, KeyCode::Enter);
        assert_eq!(chosen(&app), [DialogChoice::Row(0)]);
        assert_eq!(moves(&mut app), [MenuMove::Confirm]);
        assert_eq!(
            widget_moves(&mut app),
            [WidgetMoved {
                widget: dialog,
                kind: MenuMove::Confirm,
            }]
        );
    }

    #[test]
    fn a_key_that_lit_another_row_says_step_and_one_at_the_end_says_nothing() {
        let mut app = dialog_app();
        let dialog = Dialog {
            rows: rows(2),
            direction: DialogDirection::Row,
            ..default()
        };
        let dialog = app.world_mut().spawn(dialog).id();
        tap(&mut app, KeyCode::ArrowLeft);
        assert!(moves(&mut app).is_empty(), "no row before the first");
        tap(&mut app, KeyCode::ArrowRight);
        assert_eq!(moves(&mut app), [MenuMove::Step]);
        assert_eq!(cursor(&app, dialog), 1);
        tap(&mut app, KeyCode::ArrowRight);
        assert!(moves(&mut app).is_empty(), "the row stops at its end");
    }

    #[test]
    fn the_pointer_moving_onto_another_row_says_hover_once() {
        let mut app = dialog_app();
        let dialog = spawn_dialog(&mut app, 20, rows(3));
        let first = row_node(&mut app, dialog, 0);
        let second = row_node(&mut app, dialog, 1);
        // Row 0 is lit already.
        hover(&mut app, first);
        app.update();
        assert!(moves(&mut app).is_empty());
        hover(&mut app, second);
        hover(&mut app, second);
        app.update();
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
    }

    #[test]
    fn the_pointer_over_an_answer_lights_it_and_says_hover_once() {
        let mut app = dialog_app();
        let asked = DialogRow {
            confirm: Some(question()),
            ..DialogRow::new("row")
        };
        let dialog = spawn_dialog(&mut app, 20, vec![asked]);
        tap(&mut app, KeyCode::Enter);
        moves(&mut app);
        let answers: Vec<_> = {
            let world = app.world_mut();
            let mut query = world.query::<(Entity, &DialogAnswer)>();
            query
                .iter(world)
                .map(|(entity, answer)| (answer.yes, entity))
                .collect()
        };
        let no = answers.iter().find(|(yes, _)| !yes).expect("a no").1;
        let yes = answers.iter().find(|(yes, _)| *yes).expect("a yes").1;
        hover(&mut app, yes);
        app.update();
        assert!(moves(&mut app).is_empty(), "yes is lit already");
        hover(&mut app, no);
        hover(&mut app, no);
        app.update();
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
        let cursor = app.world().get::<DialogCursor>(dialog).expect("a cursor");
        assert!(!cursor.yes_lit());
        assert!(chosen(&app).is_empty(), "hovering answers nothing");
    }

    #[test]
    fn the_delete_button_is_lit_while_the_pointer_is_over_it_and_ticks_once() {
        let mut app = dialog_app();
        let dialog = Dialog {
            rows: vec![DialogRow {
                delete: Some(question()),
                ..DialogRow::new("row")
            }],
            delete_button: Some("Delete".into()),
            ..default()
        };
        let dialog = app.world_mut().spawn(dialog).id();
        app.update();
        let delete = {
            let world = app.world_mut();
            let mut query = world.query_filtered::<(Entity, &Hoverable), With<DialogDelete>>();
            let (entity, item) = query.single(world).expect("the delete button");
            assert_eq!(*item, Hoverable::new(dialog, 0));
            entity
        };
        let style = DialogStyle::default();
        let colour = |app: &App| {
            app.world()
                .get::<BackgroundColor>(delete)
                .expect("a colour")
                .0
        };
        assert_eq!(colour(&app), style.button_background);
        // Resting on it lights it and says nothing; moving on it ticks, once.
        rest_on(&mut app, Some(delete));
        assert_eq!(colour(&app), style.lit_background);
        assert!(moves(&mut app).is_empty());
        rest_on(&mut app, None);
        assert_eq!(colour(&app), style.button_background);
        hover(&mut app, delete);
        hover(&mut app, delete);
        app.update();
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
    }

    fn drawn_back(app: &mut App) -> Entity {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<DialogBack>>()
            .single(world)
            .expect("the back button")
    }

    fn back_style(z: i32) -> DialogStyle {
        DialogStyle {
            z,
            back_button: Some("Back".into()),
            ..default()
        }
    }

    #[test]
    fn a_click_on_the_back_button_goes_back_as_escape_does() {
        let mut app = dialog_app();
        watch_widgets(&mut app);
        let content = Dialog {
            rows: rows(2),
            ..default()
        };
        let dialog = app.world_mut().spawn((content, back_style(20))).id();
        app.update();
        let back = drawn_back(&mut app);
        for button in [PointerButton::Secondary, PointerButton::Middle] {
            click_with(&mut app, back, button);
        }
        app.update();
        assert!(chosen(&app).is_empty(), "only the primary button clicks");

        let heard = |app: &mut App| {
            let chosen = std::mem::take(&mut app.world_mut().resource_mut::<Chosen>().0);
            (chosen, moves(app), widget_moves(app))
        };
        tap(&mut app, KeyCode::Escape);
        let escape = heard(&mut app);
        click(&mut app, back);
        app.update();
        assert_eq!(heard(&mut app), escape);
        let gone_back = WidgetMoved {
            widget: dialog,
            kind: MenuMove::Back,
        };
        let expected = (
            vec![DialogChoice::Back],
            vec![MenuMove::Back],
            vec![gone_back],
        );
        assert_eq!(escape, expected);
    }

    #[test]
    fn the_back_button_lights_and_ticks_once_under_the_pointer() {
        let mut app = dialog_app();
        watch_widgets(&mut app);
        let style = back_style(20);
        let content = Dialog {
            rows: rows(2),
            ..default()
        };
        app.world_mut().spawn((content, style.clone()));
        app.update();
        let back = drawn_back(&mut app);
        let colour = |app: &App| app.world().get::<BackgroundColor>(back).unwrap().0;
        assert_eq!(colour(&app), style.button_background);

        hover(&mut app, back);
        rest_on(&mut app, Some(back));
        assert_eq!(colour(&app), style.lit_background);
        let entry = WidgetMoved {
            widget: back,
            kind: MenuMove::Hover,
        };
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
        assert_eq!(widget_moves(&mut app), [entry]);
        hover(&mut app, back);
        app.update();
        assert!(moves(&mut app).is_empty());
        assert!(widget_moves(&mut app).is_empty());
        rest_on(&mut app, None);
        assert_eq!(colour(&app), style.button_background);

        // Under a higher dialog it sends no widget cue and takes no click.
        spawn_dialog(&mut app, 21, rows(1));
        app.update();
        hover(&mut app, back);
        click(&mut app, back);
        app.update();
        assert!(widget_moves(&mut app).is_empty());
        assert!(chosen(&app).is_empty());
    }

    /// The hover map says the pointer rests on `entity` (or on nothing).
    pub(super) fn rest_on(app: &mut App, entity: Option<Entity>) {
        let mut map = app.world_mut().resource_mut::<HoverMap>();
        map.clear();
        if let Some(entity) = entity {
            map.entry(PointerId::Mouse)
                .or_default()
                .insert(entity, hit());
        }
        app.update();
    }

    #[test]
    fn enter_says_confirm_and_escape_says_back() {
        let mut app = dialog_app();
        spawn_dialog(&mut app, 20, rows(2));
        tap(&mut app, KeyCode::Enter);
        tap(&mut app, KeyCode::Escape);
        assert_eq!(moves(&mut app), [MenuMove::Confirm, MenuMove::Back]);
    }

    #[test]
    fn only_the_top_dialog_says_anything() {
        let mut app = dialog_app();
        let low = spawn_dialog(&mut app, 16, rows(3));
        spawn_dialog(&mut app, 20, rows(3));
        let under = row_node(&mut app, low, 2);
        hover(&mut app, under);
        app.update();
        assert!(moves(&mut app).is_empty());
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(moves(&mut app), [MenuMove::Step]);
    }

    pub(in crate::plugin) fn drawn_row(app: &mut App, dialog: Entity, index: usize) -> Entity {
        let world = app.world_mut();
        world
            .query::<(Entity, &DialogRowNode)>()
            .iter(world)
            .find_map(|(entity, row)| (row.dialog == dialog && row.row == index).then_some(entity))
            .expect("a drawn row")
    }

    pub(in crate::plugin) fn dialog_with_delete(
        app: &mut App,
        selected: usize,
    ) -> (Entity, Entity) {
        let mut rows = rows(2);
        rows[0].delete = Some(question());
        let dialog = app
            .world_mut()
            .spawn((
                Dialog {
                    rows,
                    delete_button: Some("Delete".into()),
                    ..default()
                },
                DialogCursor::at(selected),
            ))
            .id();
        app.update();
        let world = app.world_mut();
        let delete = world
            .query_filtered::<Entity, With<DialogDelete>>()
            .single(world)
            .unwrap();
        (dialog, delete)
    }

    #[test]
    fn live_delete_button_cues_on_entry_with_a_non_deletable_selection() {
        let mut app = dialog_app();
        watch_widgets(&mut app);
        let (dialog, delete) = dialog_with_delete(&mut app, 1);
        let entry = [WidgetMoved {
            widget: delete,
            kind: MenuMove::Hover,
        }];

        hover(&mut app, delete);
        rest_on(&mut app, Some(delete));
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
        assert_eq!(widget_moves(&mut app), entry);

        hover(&mut app, delete);
        app.update();
        assert!(moves(&mut app).is_empty());
        assert!(widget_moves(&mut app).is_empty());

        rest_on(&mut app, None);
        hover(&mut app, delete);
        rest_on(&mut app, Some(delete));
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
        assert_eq!(widget_moves(&mut app), entry);

        click(&mut app, delete);
        app.update();
        assert!(moves(&mut app).is_empty());
        assert!(widget_moves(&mut app).is_empty());
        assert!(chosen(&app).is_empty());
        assert_eq!(cursor(&app, dialog), 1);
        assert!(
            app.world()
                .get::<DialogCursor>(dialog)
                .unwrap()
                .asking()
                .is_none()
        );
    }

    #[test]
    fn dialog_hover_ticks_once_per_entry() {
        let mut app = dialog_app();
        watch_widgets(&mut app);
        let dialog = app
            .world_mut()
            .spawn(Dialog {
                rows: vec![
                    DialogRow {
                        delete: Some(question()),
                        confirm: Some(question()),
                        ..DialogRow::new("One")
                    },
                    DialogRow::new("Two"),
                ],
                delete_button: Some("Delete".into()),
                ..default()
            })
            .id();
        app.update();
        let first = drawn_row(&mut app, dialog, 0);
        let second = drawn_row(&mut app, dialog, 1);
        let delete = {
            let world = app.world_mut();
            world
                .query_filtered::<Entity, With<DialogDelete>>()
                .single(world)
                .unwrap()
        };
        let check_entry = |app: &mut App, widget| {
            hover(app, widget);
            rest_on(app, Some(widget));
            assert_eq!(
                widget_moves(app),
                [WidgetMoved {
                    widget,
                    kind: MenuMove::Hover
                }]
            );
            for _ in 0..10 {
                hover(app, widget);
                app.update();
            }
            assert!(widget_moves(app).is_empty());
        };
        check_entry(&mut app, first);
        check_entry(&mut app, second);
        rest_on(&mut app, None);
        check_entry(&mut app, first);
        check_entry(&mut app, delete);
        tap(&mut app, KeyCode::Enter);
        assert_eq!(
            widget_moves(&mut app),
            [WidgetMoved {
                widget: dialog,
                kind: MenuMove::Confirm
            }]
        );
        let (yes, no) = {
            let world = app.world_mut();
            let mut query = world.query::<(Entity, &DialogAnswer)>();
            let mut answers = query.iter(world);
            let (first, answer) = answers.next().unwrap();
            let (second, _) = answers.next().unwrap();
            if answer.yes {
                (first, second)
            } else {
                (second, first)
            }
        };
        check_entry(&mut app, yes);
        check_entry(&mut app, no);
        check_entry(&mut app, yes);
    }

    #[test]
    fn inactive_and_disabled_items_send_neither_message() {
        let mut app = dialog_app();
        watch_widgets(&mut app);
        let disabled = DialogRow {
            enabled: false,
            ..DialogRow::new("Disabled")
        };
        let dialog = spawn_dialog(&mut app, 20, vec![disabled, DialogRow::new("Enabled")]);
        app.update();
        assert!(widget_moves(&mut app).is_empty());
        assert!(moves(&mut app).is_empty());
        let disabled = drawn_row(&mut app, dialog, 0);
        hover(&mut app, disabled);
        click(&mut app, disabled);
        tap(&mut app, KeyCode::Enter);
        assert!(widget_moves(&mut app).is_empty());
        assert!(moves(&mut app).is_empty());
        let covered = drawn_row(&mut app, dialog, 1);
        hover(&mut app, covered);
        app.update();
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
        assert_eq!(
            widget_moves(&mut app),
            [WidgetMoved {
                widget: covered,
                kind: MenuMove::Hover
            }]
        );
        hover(&mut app, disabled);
        app.update();
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
        assert!(widget_moves(&mut app).is_empty());
        spawn_dialog(&mut app, 21, rows(2));
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(moves(&mut app), [MenuMove::Step]);
        assert!(widget_moves(&mut app).is_empty());
        hover(&mut app, covered);
        click(&mut app, covered);
        app.update();
        assert!(widget_moves(&mut app).is_empty());
        assert!(moves(&mut app).is_empty());
    }

    #[test]
    fn keyboard_moves_and_activation_send_their_kinds() {
        let mut app = dialog_app();
        watch_widgets(&mut app);
        let dialog = spawn_dialog(&mut app, 20, rows(2));
        app.update();
        for (key, kind) in [
            (KeyCode::ArrowDown, MenuMove::Step),
            (KeyCode::Enter, MenuMove::Confirm),
            (KeyCode::Escape, MenuMove::Back),
        ] {
            tap(&mut app, key);
            assert_eq!(moves(&mut app), [kind]);
            assert_eq!(
                widget_moves(&mut app),
                [WidgetMoved {
                    widget: dialog,
                    kind
                }]
            );
        }
    }
}
