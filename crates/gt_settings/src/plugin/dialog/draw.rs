//! What a dialog shows: its tree, the lit row and answer, and the hiding under
//! the settings screen.

use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed};

use super::super::hover::CursorHover;
use super::super::motion::{MotionClock, Tween};
use super::super::raised::{
    HeldBy, LiftVisual, OutlineBase, RaisedNode, lift_content, paint_outline, surface,
};
use super::top_dialog;
use super::{
    DeletePlace, Dialog, DialogAnswer, DialogBack, DialogCursor, DialogDelete, DialogHint,
    DialogPanel, DialogRowNode, DialogStyle, DialogTitle, DialogViewport, RevealedAt, TextLook,
};
use crate::Raised;
use crate::dialog::{Asked, DialogDirection, DialogRow, Question};
use crate::plugin::{HoverItem, Hoverable, SettingsOpen, TooltipKeepsClear};

/// What a dialog's children show of its question: put on the root when they
/// were built, so that a question opening or closing builds them again.
#[derive(Component)]
pub(super) struct Drawn {
    asking: Option<(usize, Asked)>,
    style: DialogStyle,
}

/// Builds a dialog's children afresh when the dialog, its style or its question
/// changed.
pub(super) fn draw_dialogs(
    mut commands: Commands,
    mut dialogs: Query<(Entity, Ref<Dialog>, Ref<DialogStyle>, &mut DialogCursor)>,
    drawn: Query<&Drawn>,
    viewports: Query<(&DialogViewport, &ScrollPosition)>,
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
        let previous = drawn.get(root).ok();
        if !dialog.is_changed()
            && previous.is_some_and(|drawn| {
                drawn.asking == asking && (!style.is_changed() || same_tree(&drawn.style, &style))
            })
        {
            continue;
        }
        let scrolled = viewports
            .iter()
            .find_map(|(viewport, offset)| (viewport.dialog == root).then(|| offset.clone()))
            .unwrap_or_default();
        commands
            .entity(root)
            .despawn_children()
            .with_children(|root_node| {
                spawn_panel(root_node, root, &dialog, &style, question, scrolled);
            })
            .insert(Drawn {
                asking,
                style: (*style).clone(),
            });
    }
}

/// A material or motion-token swap can repaint the live tree. Rebuild when
/// widgets gain or lose their separate visual child.
fn same_tree(old: &DialogStyle, new: &DialogStyle) -> bool {
    if separates_surfaces(old) != separates_surfaces(new) {
        return false;
    }
    let mut old = old.clone();
    old.raised.clone_from(&new.raised);
    old.button_raised.clone_from(&new.button_raised);
    old.button_lit.clone_from(&new.button_lit);
    old.button_pressed.clone_from(&new.button_pressed);
    old.selection.clone_from(&new.selection);
    old.focus_outline = new.focus_outline;
    old.motion = new.motion;
    old == *new
}

fn separates_surfaces(style: &DialogStyle) -> bool {
    style.motion.moves_widgets() || style.selection.is_some()
}

fn spawn_panel(
    root_node: &mut ChildSpawnerCommands,
    root: Entity,
    dialog: &Dialog,
    style: &DialogStyle,
    question: Option<&Question>,
    scrolled: ScrollPosition,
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
        spawn_list(panel, root, dialog, style, scrolled);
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

/// The list, in the style's viewport if it has one and the rows form a column.
fn spawn_list(
    panel: &mut ChildSpawnerCommands,
    root: Entity,
    dialog: &Dialog,
    style: &DialogStyle,
    scrolled: ScrollPosition,
) {
    let flex_direction = match dialog.direction {
        DialogDirection::Column => FlexDirection::Column,
        DialogDirection::Row => FlexDirection::Row,
    };
    let list = Node {
        flex_direction,
        ..style.list.clone()
    };
    let viewport = match dialog.direction {
        DialogDirection::Column => style.viewport.as_ref(),
        DialogDirection::Row => None,
    };
    let Some(viewport) = viewport else {
        spawn_rows(panel, list, root, dialog, style);
        return;
    };
    let viewport = Node {
        flex_direction: FlexDirection::Column,
        overflow: Overflow::scroll_y(),
        ..viewport.clone()
    };
    // A column of its natural height from the viewport's upper edge, or there
    // is nothing to scroll.
    let list = Node {
        margin: UiRect::ZERO,
        flex_shrink: 0.0,
        flex_wrap: FlexWrap::NoWrap,
        ..list
    };
    let marker = (DialogViewport { dialog: root }, RevealedAt::default());
    panel
        .spawn((marker, viewport, scrolled))
        .with_children(|viewport| spawn_rows(viewport, list, root, dialog, style));
}

fn spawn_rows(
    parent: &mut ChildSpawnerCommands,
    list: Node,
    root: Entity,
    dialog: &Dialog,
    style: &DialogStyle,
) {
    let mut row_list = parent.spawn(list);
    if dialog.direction == DialogDirection::Row {
        row_list.insert(TooltipKeepsClear);
    }
    row_list.with_children(|list| {
        for (row, content) in dialog.rows.iter().enumerate() {
            let marker = (
                DialogRowNode { dialog: root, row },
                CursorHover(Hoverable {
                    live: content.enabled,
                    ..Hoverable::new(root, row as u32 + 3)
                }),
            );
            let chrome = (
                BorderColor::all(style.row_border),
                BackgroundColor(style.row_background),
            );
            let mut hit = list.spawn(marker);
            if separates_surfaces(style) {
                lift_content(&mut hit, style.row.clone(), chrome, |face| {
                    if row_delete_word(dialog, content, style).is_some() {
                        let_face_shrink(face);
                    }
                    spawn_row_content(face, root, row, dialog, style)
                });
            } else {
                hit.insert((style.row.clone(), chrome))
                    .with_children(|line| spawn_row_content(line, root, row, dialog, style));
            }
        }
    });
}

/// Lets a lifted row's face be narrower than its words, as a flat row is: the
/// face is a flex item whose automatic minimum would hold a whole detail that
/// does not wrap, and push the row's Delete out of the row.
fn let_face_shrink(face: &mut ChildSpawnerCommands) {
    let id = face.target_entity();
    face.commands_mut()
        .entity(id)
        .entry::<Node>()
        .and_modify(|mut node| node.min_width = px(0));
}

/// The widget that a text takes its color from. A row's Delete stands inside the
/// row and keeps the buttons' color.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum DialogInk {
    Row,
    Button,
}

/// A row's words and, at its right end, its Delete if it has one.
fn spawn_row_content(
    line: &mut ChildSpawnerCommands,
    root: Entity,
    row: usize,
    dialog: &Dialog,
    style: &DialogStyle,
) {
    let content = &dialog.rows[row];
    spawn_name(line, content, style);
    let Some(word) = row_delete_word(dialog, content, style) else {
        spawn_detail(line, content, style);
        return;
    };
    if style.name.is_some() {
        line.spawn((detail_room(), Pickable::IGNORE))
            .with_children(|room| spawn_detail(room, content, style));
    }
    spawn_row_delete(line, DialogRowNode { dialog: root, row }, word, style);
}

/// The word of the Delete that stands on `row`, if one does.
fn row_delete_word<'a>(
    dialog: &'a Dialog,
    row: &DialogRow,
    style: &DialogStyle,
) -> Option<&'a str> {
    let has_button = style.delete_place == DeletePlace::OnLitRow && row.delete.is_some();
    dialog.delete_button.as_deref().filter(|_| has_button)
}

/// Gives way to the Delete beside it and cuts off a detail that does not wrap.
fn detail_room() -> Node {
    Node {
        min_width: px(0),
        overflow: Overflow::clip_x(),
        ..default()
    }
}

fn row_look(row: &DialogRow, style: &DialogStyle) -> TextLook {
    let color = if row.enabled {
        style.row_text.color
    } else {
        style.dim
    };
    TextLook {
        color,
        ..style.row_text.clone()
    }
}

fn spawn_name(line: &mut ChildSpawnerCommands, row: &DialogRow, style: &DialogStyle) {
    let look = row_look(row, style);
    let label = text(&row.name, &look, style.font.as_ref());
    let mut name = line.spawn((DialogInk::Row, label, Pickable::IGNORE));
    if let Some(column) = &style.name {
        name.insert(column.clone());
    }
}

/// A row's detail, when the style lines the names up.
fn spawn_detail(line: &mut ChildSpawnerCommands, row: &DialogRow, style: &DialogStyle) {
    if style.name.is_none() {
        return;
    }
    let body = style.font.as_ref();
    let detail = TextLook {
        layout: TextLayout::linebreak(style.detail_linebreak),
        ..row_look(row, style)
    };
    let Some(mono) = style.mono_font.as_ref() else {
        line.spawn((
            DialogInk::Row,
            text(&row.detail, &detail, body),
            Pickable::IGNORE,
        ));
        return;
    };
    line.spawn((DialogInk::Row, text("", &detail, body), Pickable::IGNORE))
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
                    DialogInk::Row,
                    TextSpan::new(content),
                    text_font(&detail, font),
                    TextColor(detail.color),
                    Pickable::IGNORE,
                ));
            }
        });
}

/// Rows count their hover slots up from 3, their Deletes down from Back's.
const BACK_SLOT: u32 = u32::MAX;

fn row_delete_item(row: DialogRowNode) -> Hoverable {
    Hoverable::new(row.dialog, BACK_SLOT - 1 - row.row as u32)
}

/// The Delete on `row`, hidden or not by [`show_row_deletes`].
fn spawn_row_delete(
    line: &mut ChildSpawnerCommands,
    row: DialogRowNode,
    word: &str,
    style: &DialogStyle,
) {
    let layout = Node {
        margin: UiRect {
            left: Val::Auto,
            ..style.row_button.margin
        },
        flex_shrink: 0.0,
        ..style.row_button.clone()
    };
    let look = TextLook {
        size: style.row_button_size,
        ..style.button_text.clone()
    };
    let delete = DialogDelete {
        dialog: row.dialog,
        row: Some(row.row),
    };
    spawn_button_in(
        line,
        (delete, row_delete_item(row)),
        word,
        style,
        &layout,
        &look,
    );
}

/// Shows the Delete of the lit row alone, and none under a question. A hidden one
/// keeps its room, and the pointer goes through it to the row.
pub(super) fn show_row_deletes(
    dialogs: Query<(&Dialog, &DialogCursor)>,
    mut buttons: Query<(&DialogDelete, &mut Visibility)>,
) {
    for (button, mut visibility) in &mut buttons {
        if button.row.is_none() {
            continue;
        }
        let Ok((dialog, cursor)) = dialogs.get(button.dialog) else {
            continue;
        };
        let wanted = if button.can_ask(dialog, cursor) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        visibility.set_if_neq(wanted);
    }
}

/// Whether the row of buttons under the list is drawn. With Delete in it, it keeps
/// its place also while it is empty.
fn has_buttons(dialog: &Dialog, style: &DialogStyle, question: Option<&Question>) -> bool {
    let asks = |row: &DialogRow| row.confirm.is_some() || row.delete.is_some();
    style.back_button.is_some()
        || match style.delete_place {
            DeletePlace::BelowRows => {
                dialog.delete_button.is_some() || dialog.rows.iter().any(asks)
            }
            DeletePlace::OnLitRow => question.is_some(),
        }
}

/// The buttons under the list: the question's two answers while one is asked,
/// else the style's back button, and the delete button while a row may be
/// deleted and it does not stand on the rows.
fn spawn_buttons(
    panel: &mut ChildSpawnerCommands,
    root: Entity,
    dialog: &Dialog,
    style: &DialogStyle,
    question: Option<&Question>,
) {
    if !has_buttons(dialog, style, question) {
        return;
    }
    let button_row = (style.buttons.clone(), TooltipKeepsClear);
    panel.spawn(button_row).with_children(|buttons| {
        if let Some(question) = question {
            for yes in style.answers.left_to_right() {
                let (slot, word) = if yes {
                    (1, &question.yes)
                } else {
                    (2, &question.no)
                };
                let answer = DialogAnswer { dialog: root, yes };
                let item = CursorHover(Hoverable::new(root, slot));
                spawn_button(buttons, (answer, item), word, style);
            }
            return;
        }
        if let Some(word) = &style.back_button {
            let back = (DialogBack { dialog: root }, Hoverable::new(root, BACK_SLOT));
            spawn_button(buttons, back, word, style);
        }
        if style.delete_place == DeletePlace::BelowRows
            && let Some(word) = &dialog.delete_button
            && dialog.rows.iter().any(|row| row.delete.is_some())
        {
            // Hovering lights it: it has no cursor of its own, and the row it
            // deletes stays lit.
            let delete = DialogDelete {
                dialog: root,
                row: None,
            };
            spawn_button(buttons, (delete, Hoverable::new(root, 0)), word, style);
        }
    });
}

fn spawn_button(
    buttons: &mut ChildSpawnerCommands,
    marker: impl Bundle,
    word: &str,
    style: &DialogStyle,
) {
    spawn_button_in(
        buttons,
        marker,
        word,
        style,
        &style.button,
        &style.button_text,
    );
}

/// A button in the style's material, in a `layout` and with a `look` of its own.
fn spawn_button_in(
    parent: &mut ChildSpawnerCommands,
    marker: impl Bundle,
    word: &str,
    style: &DialogStyle,
    layout: &Node,
    look: &TextLook,
) {
    let chrome = (
        BorderColor::all(style.button_border),
        BackgroundColor(style.button_background),
    );
    let font = style.button_font.as_ref().or(style.font.as_ref());
    let label = (DialogInk::Button, text(word, look, font), Pickable::IGNORE);
    let mut hit = parent.spawn(marker);
    if separates_surfaces(style) {
        lift_content(&mut hit, layout.clone(), chrome, |face| {
            face.spawn(label);
        });
    } else {
        hit.insert((layout.clone(), chrome)).with_child(label);
    }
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

#[derive(bevy::ecs::query::QueryData)]
#[query_data(mutable)]
pub(super) struct DialogWidget {
    entity: Entity,
    row: Option<&'static DialogRowNode>,
    answer: Option<&'static DialogAnswer>,
    back: Option<&'static DialogBack>,
    delete: Option<&'static DialogDelete>,
    cursor_item: Option<&'static CursorHover>,
    item: Option<&'static Hoverable>,
    pressed: Has<Pressed>,
    disabled: Has<InteractionDisabled>,
    painted: Option<&'static mut PaintedWidget>,
}

impl DialogWidgetItem<'_, '_> {
    fn owner(&self) -> Option<Entity> {
        self.row
            .map(|row| row.dialog)
            .or_else(|| self.answer.map(|answer| answer.dialog))
            .or_else(|| self.back.map(|back| back.dialog))
            .or_else(|| self.delete.map(|delete| delete.dialog))
    }

    fn state(
        &self,
        dialog: &Dialog,
        cursor: &DialogCursor,
        style: &DialogStyle,
        hover: &HoverItem,
        coverage: Coverage,
    ) -> PaintedWidget {
        let item = self
            .item
            .copied()
            .or_else(|| self.cursor_item.map(|item| item.0));
        let active = !coverage.settings_open && coverage.top == self.owner() && !self.disabled;
        let live = active
            && item.is_some_and(|item| item.live)
            && self
                .delete
                .is_none_or(|delete| delete.can_ask(dialog, cursor));
        let (lit, focused) = if let Some(row) = self.row {
            let selected = row.row == cursor.lit();
            let focused = active
                && selected
                && cursor.asking().is_none()
                && (live || cursor.0.can_delete(&dialog.rows));
            (selected, focused)
        } else if let Some(answer) = self.answer {
            let selected = answer.yes == cursor.yes_lit();
            (selected, live && selected)
        } else {
            // Stock Back and Delete retain their hover look even when input is blocked.
            let over = item.is_some_and(|item| hover.is_over(item));
            (over && (!style.paints_widgets() || live), false)
        };
        PaintedWidget {
            live,
            lit,
            selected_look: lit
                && style.selection.is_some()
                && (self.answer.is_some() || self.row.is_some_and(|row| row_enabled(dialog, row))),
            focused,
            hovered: live && item.is_some_and(|item| self.is_under_pointer(item, hover)),
            pressed: live && self.pressed,
        }
    }

    /// A row also while the pointer is on its Delete. The button lifts with the row:
    /// if the row sank then, the button would slip from under the pointer.
    fn is_under_pointer(&self, item: Hoverable, hover: &HoverItem) -> bool {
        hover.is_over_widget(item)
            || self
                .row
                .is_some_and(|&row| hover.is_over_widget(row_delete_item(row)))
    }
}

fn row_enabled(dialog: &Dialog, row: &DialogRowNode) -> bool {
    dialog.rows.get(row.row).is_some_and(|row| row.enabled)
}

type DialogWidgets = Or<(
    With<DialogRowNode>,
    With<DialogAnswer>,
    With<DialogBack>,
    With<DialogDelete>,
)>;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) struct PaintedWidget {
    live: bool,
    lit: bool,
    selected_look: bool,
    focused: bool,
    hovered: bool,
    pressed: bool,
}

#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct WidgetLooks<'w, 's> {
    added_panels: Query<'w, 's, (), Added<DialogPanel>>,
    raised: Query<'w, 's, RaisedNode>,
    children: Query<'w, 's, &'static Children>,
    visuals: Query<'w, 's, (), With<LiftVisual>>,
    outlines: Query<'w, 's, (Option<&'static Outline>, Option<&'static OutlineBase>)>,
    transforms: Query<'w, 's, (&'static mut UiTransform, Option<&'static Tween>), With<LiftVisual>>,
    bands: Query<'w, 's, &'static mut BackgroundColor>,
    inks: Query<'w, 's, (&'static DialogInk, &'static mut TextColor)>,
}

type WidgetChanges = Or<(
    Added<DialogRowNode>,
    Added<DialogAnswer>,
    Added<DialogBack>,
    Added<DialogDelete>,
    Changed<Pressed>,
    Changed<InteractionDisabled>,
    Changed<Hoverable>,
    Changed<CursorHover>,
)>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Coverage {
    top: Option<Entity>,
    settings_open: bool,
}

pub(super) fn paint_raised(
    dialogs: Query<(Entity, &Dialog, Ref<DialogCursor>, Ref<DialogStyle>)>,
    panels: Query<(Entity, &ChildOf, Ref<DialogPanel>)>,
    (mut widgets, dirty): (
        Query<DialogWidget, DialogWidgets>,
        Query<(), (DialogWidgets, WidgetChanges)>,
    ),
    mut looks: WidgetLooks,
    (clock, hover, settings): (MotionClock, Res<HoverItem>, Option<Res<SettingsOpen>>),
    (mut releases, mut enabled): (
        RemovedComponents<Pressed>,
        RemovedComponents<InteractionDisabled>,
    ),
    (mut previous, mut commands): (Local<Option<Coverage>>, Commands),
) {
    let top = top_dialog(
        dialogs
            .iter()
            .map(|(entity, _, _, style)| (entity, style.z)),
    );
    let coverage = Coverage {
        top,
        settings_open: settings.is_some(),
    };
    let coverage_changed = previous.replace(coverage) != Some(coverage);
    let removed = releases.read().count() + enabled.read().count();
    let preference_changed = clock.preference_changed();
    let style_changed = dialogs.iter().any(|(_, _, _, style)| style.is_changed());
    if style_changed || !looks.added_panels.is_empty() {
        for (entity, parent, panel) in &panels {
            if let Ok((_, _, _, style)) = dialogs.get(parent.parent())
                && (panel.is_added() || style.is_changed())
                && let Ok(mut node) = looks.raised.get_mut(entity)
            {
                node.paint(&mut commands, &style.raised);
            }
        }
    }
    if !coverage_changed
        && !style_changed
        && !preference_changed
        && !hover.is_changed()
        && removed == 0
        && dirty.is_empty()
        && !dialogs.iter().any(|(_, _, cursor, _)| cursor.is_changed())
    {
        return;
    }

    for widget in &mut widgets {
        let Some(owner) = widget.owner() else {
            continue;
        };
        let Ok((_, dialog, cursor, style)) = dialogs.get(owner) else {
            continue;
        };
        let opted_in = style.paints_widgets();
        let state = widget.state(dialog, &cursor, &style, &hover, coverage);
        let entity = widget.entity;
        if opted_in && !state.live && widget.pressed {
            commands.entity(entity).remove::<(Pressed, HeldBy)>();
        }
        let face = surface(entity, &looks.children, &looks.visuals);
        let old = widget.painted.as_deref();
        if !opted_in || old.is_none_or(|old| old.lit != state.lit) || style.is_changed() {
            let restore_ink = old.is_some_and(|old| old.selected_look);
            looks.paint_colors(face, widget.row, dialog, &style, state, restore_ink);
        }
        if !opted_in && old.is_none() {
            continue;
        }
        if old == Some(&state) && !style.is_changed() && !preference_changed {
            continue;
        }
        if !opted_in {
            commands.entity(entity).remove::<PaintedWidget>();
        } else if let Some(mut painted) = widget.painted {
            painted.set_if_neq(state);
        } else {
            commands.entity(entity).insert(state);
        }
        if let Ok((outline, base)) = looks.outlines.get(face) {
            paint_outline(commands.entity(face), outline, base, state.focus(&style));
        }
        if let Ok((transform, tween)) = looks.transforms.get_mut(face) {
            clock.offset(
                commands.entity(face),
                transform,
                tween,
                style.motion,
                state.offset(&style),
                state.live,
            );
        }
        if let Ok(mut node) = looks.raised.get_mut(face) {
            let material = style
                .selection
                .as_ref()
                .filter(|_| state.selected_look)
                .map(|look| &look.raised)
                .or_else(|| widget.row.is_none().then(|| state.material(&style)));
            node.paint(&mut commands, material.unwrap_or(&Raised::default()));
        }
    }
}

impl WidgetLooks<'_, '_> {
    fn paint_colors(
        &mut self,
        face: Entity,
        row: Option<&DialogRowNode>,
        dialog: &Dialog,
        style: &DialogStyle,
        state: PaintedWidget,
        restore_ink: bool,
    ) {
        let (background, ink, widget) = if row.is_some() {
            (style.row_background, style.row_text.color, DialogInk::Row)
        } else {
            let color = style.button_text.color;
            (style.button_background, color, DialogInk::Button)
        };
        let flat = state.lit && style.focus_outline.is_none();
        let selection = style.selection.as_ref().filter(|_| state.selected_look);
        if let Ok(mut band) = self.bands.get_mut(face) {
            let color = selection.map_or(
                if flat {
                    style.lit_background
                } else {
                    background
                },
                |look| look.background,
            );
            band.set_if_neq(BackgroundColor(color));
        }
        let lit_ink = selection
            .map(|look| look.text)
            .or(style.lit_text.filter(|_| flat));
        if (lit_ink.is_some() || style.lit_text.is_some() || restore_ink)
            && row.is_none_or(|row| row_enabled(dialog, row))
        {
            let color = lit_ink.unwrap_or(ink);
            paint_text(face, widget, color, &self.children, &mut self.inks);
        }
    }
}

impl PaintedWidget {
    fn focus(self, style: &DialogStyle) -> Option<&Outline> {
        style.focus_outline.as_ref().filter(|_| self.focused)
    }

    fn offset(self, style: &DialogStyle) -> f32 {
        if self.pressed {
            style.motion.press_px
        } else if self.hovered || self.focus(style).is_some() {
            -style.motion.lift_px
        } else {
            0.0
        }
    }

    fn material(self, style: &DialogStyle) -> &crate::Raised {
        if self.pressed && style.button_pressed != Default::default() {
            &style.button_pressed
        } else if self.lit && style.button_lit != Default::default() {
            &style.button_lit
        } else {
            &style.button_raised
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
    widget: DialogInk,
    color: Color,
    children: &Query<&Children>,
    inks: &mut Query<(&DialogInk, &mut TextColor)>,
) {
    for entity in children.iter_descendants(root) {
        if let Ok((ink, mut current)) = inks.get_mut(entity)
            && *ink == widget
        {
            current.set_if_neq(TextColor(color));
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
    use crate::AnswerOrder;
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
    fn elevation_review_stock_dialog_preserves_caller_chrome_and_pose() {
        let mut app = dialog_app();
        spawn_with(&mut app, style_dialog(), DialogStyle::default());
        tap(&mut app, KeyCode::Enter);
        let hit = answer(&mut app, true);
        let panel = panel(&mut app);
        let labels = children(&app, hit);
        let gradient = raised_fixture(8.).fill.unwrap();
        let shadow = BoxShadow(raised_fixture(8.).shadows);
        let pose = UiTransform::from_translation(Val2::px(4., 7.));
        for entity in [panel, hit] {
            app.world_mut().entity_mut(entity).insert((
                shadow.clone(),
                BackgroundGradient(vec![gradient.clone()]),
                pose,
            ));
        }
        tap(&mut app, KeyCode::ArrowRight);
        assert_eq!(children(&app, hit), labels);
        assert_eq!(labels.len(), 1);
        assert!(app.world().get::<Text>(labels[0]).is_some());
        for entity in [panel, hit] {
            assert_eq!(app.world().get::<BoxShadow>(entity), Some(&shadow));
            assert_eq!(raised_of(&app, entity).fill.as_ref(), Some(&gradient));
            assert_eq!(transform(&app, entity), pose);
        }
    }

    #[test]
    fn elevation_review_style_removal_restores_live_dialog_chrome() {
        let mut app = dialog_app();
        let stock = DialogStyle {
            focus_outline: Some(Outline::new(px(1), px(2), Color::WHITE)),
            ..default()
        };
        let root = spawn_with(&mut app, style_dialog(), stock.clone());
        tap(&mut app, KeyCode::Enter);
        let hit = answer(&mut app, true);
        let panel_node = panel(&mut app);
        let caller = BoxShadow(vec![bevy::ui::ShadowStyle::default()]);
        for entity in [panel_node, hit] {
            app.world_mut().entity_mut(entity).insert(caller.clone());
        }
        let raised = raised_fixture(8.);
        app.world_mut().entity_mut(root).insert(DialogStyle {
            raised: raised.clone(),
            button_raised: raised.clone(),
            ..stock.clone()
        });
        app.update();
        for entity in [panel_node, hit] {
            assert_eq!(raised_of(&app, entity), look_of(&raised));
        }
        app.world_mut().entity_mut(root).insert(stock);
        app.update();
        assert_eq!(panel(&mut app), panel_node);
        assert_eq!(answer(&mut app, true), hit);
        for entity in [panel_node, hit] {
            assert_eq!(app.world().get::<BoxShadow>(entity), Some(&caller));
            assert_eq!(raised_of(&app, entity).fill, None);
        }
    }

    fn assert_only_ring(app: &mut App, ring: Outline, focused: Entity) {
        let rings: Vec<_> = all::<Outline>(app)
            .into_iter()
            .filter(|&entity| app.world().get::<Outline>(entity) == Some(&ring))
            .collect();
        assert_eq!(rings, [focused]);
    }

    fn focus_style(ring: Outline) -> DialogStyle {
        DialogStyle {
            focus_outline: Some(ring),
            motion: crate::Motion {
                quick: std::time::Duration::from_millis(120),
                lift_px: 2.,
                press_px: 1.,
                ..default()
            },
            ..default()
        }
    }

    #[test]
    fn disabled_deletable_row_shares_one_ring_with_the_delete_question() {
        let mut app = dialog_app();
        let ring = Outline::new(px(2), px(3), Color::WHITE);
        let style = focus_style(ring);
        let dim = style.dim;
        let mut dialog = list_dialog(rows(2));
        dialog.rows[1].enabled = false;
        dialog.rows[1].delete = Some(question());
        spawn_with(&mut app, dialog, style);
        let first = rows_drawn(&mut app)[0];
        let first_face = lift_face(&app, first);
        assert_only_ring(&mut app, ring, first_face);

        let assert_disabled = |app: &mut App, choice: Option<bool>| {
            let row = rows_drawn(app)[1];
            let face = lift_face(app, row);
            let hit = choice.map_or(row, |yes| answer(app, yes));
            assert_only_ring(app, ring, lift_face(app, hit));
            assert_eq!(transform(app, face), UiTransform::IDENTITY);
            assert!(app.world().get::<Tween>(face).is_none());
            assert!(app.world().get::<Pressed>(row).is_none());
            assert_eq!(
                app.world()
                    .get::<TextColor>(children(app, face)[0])
                    .unwrap()
                    .0,
                dim
            );
        };
        tap(&mut app, KeyCode::ArrowDown);
        assert_disabled(&mut app, None);
        let row = rows_drawn(&mut app)[1];
        super::super::tests::rest_on(&mut app, Some(row));
        assert_disabled(&mut app, None);
        press(&mut app, row, PointerButton::Primary);
        assert_disabled(&mut app, None);
        release(&mut app, row);
        tap(&mut app, KeyCode::Delete);
        assert_disabled(&mut app, Some(true));
        tap(&mut app, KeyCode::ArrowRight);
        assert_disabled(&mut app, Some(false));
        tap(&mut app, KeyCode::Enter);
        assert_disabled(&mut app, None);
    }

    #[test]
    fn elevation_review_confirmation_moves_one_focus_ring_between_row_and_answers() {
        let mut app = dialog_app();
        let ring = Outline::new(px(2), px(3), Color::WHITE);
        spawn_with(&mut app, style_dialog(), focus_style(ring));
        let assert_focus = |app: &mut App, choice: Option<bool>| {
            let row = rows_drawn(app)[0];
            let hit = choice.map_or(row, |yes| answer(app, yes));
            let focused = lift_face(app, hit);
            assert_only_ring(app, ring, focused);
            step(app, 5);
            assert_eq!(transform(app, focused).translation.y, px(-2));
            if choice.is_some() {
                assert_eq!(transform(app, lift_face(app, row)), UiTransform::IDENTITY);
            }
        };
        assert_focus(&mut app, None);
        tap(&mut app, KeyCode::Enter);
        assert_focus(&mut app, Some(true));
        tap(&mut app, KeyCode::ArrowRight);
        assert_focus(&mut app, Some(false));
        tap(&mut app, KeyCode::Enter);
        assert_focus(&mut app, None);
    }

    #[test]
    fn elevation_review_delete_unlights_when_selection_loses_delete() {
        let mut app = dialog_app();
        let style = DialogStyle {
            button_raised: raised_fixture(6.),
            button_lit: lit_fixture(),
            button_pressed: raised_fixture(3.),
            motion: crate::Motion {
                quick: std::time::Duration::from_millis(120),
                lift_px: 2.,
                press_px: 1.,
                ..default()
            },
            ..default()
        };
        let root = spawn_with(&mut app, style_dialog(), style.clone());
        let hit = all::<DialogDelete>(&mut app)[0];
        let face = visual_child(&app, hit).unwrap_or(hit);
        step(&mut app, 1);
        super::super::tests::rest_on(&mut app, Some(hit));
        step(&mut app, 4);
        assert_eq!(raised_of(&app, face), look_of(&style.button_lit));
        assert_eq!(transform(&app, face).translation.y, px(-2));
        press(&mut app, hit, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(hit).is_some());
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(raised_of(&app, face), look_of(&style.button_raised));
        assert_eq!(transform(&app, face), UiTransform::IDENTITY);
        assert!(app.world().get::<Pressed>(hit).is_none());
        super::super::tests::click(&mut app, hit);
        app.update();
        assert!(
            app.world()
                .get::<DialogCursor>(root)
                .unwrap()
                .asking()
                .is_none()
        );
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
    fn dialog_defaults_keep_selected_rows_and_answers_raised() {
        let mut app = dialog_app();
        let selection = crate::SelectionLook {
            raised: raised_fixture(8.),
            background: Color::srgb(0.7, 0.9, 0.9),
            text: Color::BLACK,
        };
        let outline = Outline::new(px(1), px(2), Color::WHITE);
        let mut style = DialogStyle {
            raised: raised_fixture(9.),
            button_raised: raised_fixture(6.),
            button_lit: lit_fixture(),
            button_pressed: raised_fixture(3.),
            lit_text: None,
            focus_outline: Some(outline),
            selection: Some(selection.clone()),
            ..themed_style()
        };
        style.row.border = UiRect::all(px(1));
        style.button.border = UiRect::all(px(1));
        app.insert_resource(DialogDefaults(style.clone()));
        let root = app
            .world_mut()
            .spawn(Dialog {
                direction: DialogDirection::Row,
                ..style_dialog()
            })
            .id();
        app.update();
        let panel = panel(&mut app);
        assert_eq!(raised_of(&app, panel), look_of(&style.raised));

        let rows = rows_drawn(&mut app);
        let first = lift_face(&app, rows[0]);
        let second = lift_face(&app, rows[1]);
        let first_texts = children(&app, first);
        let name = first_texts[0];
        let digit_span = children(&app, first_texts[1])[0];
        let ink = |app: &App, entity| app.world().get::<TextColor>(entity).unwrap().0;
        let assert_selected = |app: &App, face| {
            assert_eq!(background(app, face), selection.background);
            assert_eq!(raised_of(app, face), look_of(&selection.raised));
        };
        assert_selected(&app, first);
        assert_eq!(
            app.world().get::<Node>(rows[0]).unwrap().border_radius,
            BorderRadius::ZERO
        );
        assert_eq!(
            app.world().get::<Node>(first).unwrap().border,
            UiRect::all(px(1))
        );
        assert!(app.world().get::<BorderGradient>(first).is_some());
        assert_eq!(app.world().get::<Outline>(first), Some(&outline));
        assert_eq!(ink(&app, name), selection.text);
        assert_eq!(ink(&app, digit_span), selection.text);
        assert_eq!(
            app.world().get::<Node>(first).unwrap().padding,
            style.row.padding
        );
        let caller_ink = Color::srgb(0.6, 0.3, 0.2);
        let caller_label = app
            .world_mut()
            .spawn((Text::new("caller"), TextColor(caller_ink), ChildOf(first)))
            .id();

        tap(&mut app, KeyCode::ArrowRight);
        assert_eq!(rows_drawn(&mut app), rows);
        assert_selected(&app, second);
        assert_eq!(raised_of(&app, first), RaisedNodes::default());
        assert_eq!(ink(&app, name), style.row_text.color);
        assert_eq!(ink(&app, digit_span), style.row_text.color);
        assert_eq!(ink(&app, caller_label), caller_ink);
        tap(&mut app, KeyCode::ArrowLeft);
        assert_eq!(ink(&app, caller_label), caller_ink);
        tap(&mut app, KeyCode::Enter);

        let yes = answer(&mut app, true);
        let yes_face = lift_face(&app, yes);
        let yes_label = children(&app, yes_face)[0];
        assert_selected(&app, yes_face);
        assert_eq!(
            app.world().get::<Node>(yes).unwrap().border_radius,
            BorderRadius::ZERO
        );
        assert_eq!(
            app.world().get::<Node>(yes_face).unwrap().border_radius,
            BorderRadius::all(px(8))
        );
        assert_eq!(app.world().get::<Node>(yes).unwrap().border, UiRect::ZERO);
        assert_eq!(
            app.world().get::<Node>(yes_face).unwrap().border,
            style.button.border
        );
        assert_eq!(
            app.world().get::<Pickable>(yes_face),
            Some(&Pickable::IGNORE)
        );
        assert_eq!(app.world().get::<Outline>(yes_face), Some(&outline));
        assert_eq!(
            app.world().get::<Node>(yes_face).unwrap().padding,
            style.button.padding
        );
        super::super::tests::rest_on(&mut app, Some(yes));
        press(&mut app, yes, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(yes).is_some());
        assert!(app.world().get::<Pressed>(yes_face).is_none());
        assert_selected(&app, yes_face);
        assert_eq!(ink(&app, yes_label), selection.text);
        release(&mut app, yes);
        tap(&mut app, KeyCode::ArrowRight);
        let no = answer(&mut app, false);
        let no_face = lift_face(&app, no);
        assert_selected(&app, no_face);
        assert_eq!(raised_of(&app, yes_face), look_of(&style.button_raised));
        assert_eq!(ink(&app, yes_label), style.button_text.color);

        app.world_mut()
            .get_mut::<DialogStyle>(root)
            .unwrap()
            .selection = None;
        app.update();
        assert!(app.world().get::<Node>(no).is_none());
        assert!(app.world().get::<Node>(no_face).is_none());
        let no = answer(&mut app, false);
        assert!(visual_child(&app, no).is_none());
        assert_eq!(app.world().get::<Outline>(no), Some(&outline));
        assert_eq!(raised_of(&app, no), look_of(&style.button_lit));
        assert_eq!(ink(&app, children(&app, no)[0]), style.button_text.color);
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
        let face = lift_face(&app, entity);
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
        assert_eq!(transform(&app, face), UiTransform::IDENTITY);
        app.world_mut().despawn(cover);
        step(&mut app, 1);
        step(&mut app, 4);
        assert_eq!(transform(&app, face).translation.y, px(-2));
        assert_eq!(transform(&app, entity), UiTransform::IDENTITY);
        app.world_mut()
            .entity_mut(entity)
            .insert(InteractionDisabled);
        step(&mut app, 1);
        assert_eq!(transform(&app, face), UiTransform::IDENTITY);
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

    fn visual_child(app: &App, hit: Entity) -> Option<Entity> {
        children(app, hit)
            .into_iter()
            .find(|&child| app.world().get::<LiftVisual>(child).is_some())
    }

    fn lift_face(app: &App, hit: Entity) -> Entity {
        visual_child(app, hit).expect("styled widget has a visual child")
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
    fn a_dialog_without_the_option_and_a_row_of_buttons_have_no_viewport() {
        for (direction, viewport) in [
            (DialogDirection::Column, None),
            (DialogDirection::Row, Some(Node::default())),
        ] {
            let mut app = dialog_app();
            let content = Dialog {
                direction,
                ..list_dialog(asking_rows())
            };
            let style = DialogStyle {
                viewport,
                ..list_style()
            };
            spawn_with(&mut app, content, style);
            assert_eq!(kinds(&mut app), ["title", "list", "hint", "buttons"]);
            assert!(all::<DialogViewport>(&mut app).is_empty());
        }
    }

    #[test]
    fn the_viewport_holds_the_list_in_its_place() {
        let mut app = dialog_app();
        let margin = UiRect::top(px(8));
        let mut style = list_style();
        style.list.margin = UiRect::top(px(20));
        style.viewport = Some(Node {
            margin,
            max_height: px(244),
            ..default()
        });
        let dialog = spawn_with(&mut app, list_dialog(rows(3)), style);

        let panel = panel(&mut app);
        let viewport = children(&app, panel)[1];
        let marker = app.world().get::<DialogViewport>(viewport);
        assert_eq!(marker, Some(&DialogViewport { dialog }));
        let node = app.world().get::<Node>(viewport).expect("a node");
        assert_eq!((node.margin, node.max_height), (margin, px(244)));
        assert_eq!(node.overflow, Overflow::scroll_y());

        let [list] = children(&app, viewport)[..] else {
            panic!("one list in the viewport");
        };
        assert_eq!(children(&app, list), rows_drawn(&mut app));
        let node = app.world().get::<Node>(list).expect("a node");
        assert_eq!(node.margin, UiRect::ZERO);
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

    fn button_words(app: &mut App) -> Vec<String> {
        let panel = panel(app);
        let buttons = *children(app, panel).last().expect("the buttons");
        labels(app, buttons)
    }

    #[test]
    fn the_back_button_stands_left_of_delete_or_alone_and_not_beside_a_question() {
        let mut app = dialog_app();
        let style = DialogStyle {
            back_button: Some("back".into()),
            ..list_style()
        };
        let dialog = spawn_with(&mut app, list_dialog(asking_rows()), style);
        assert_eq!(button_words(&mut app), ["back", "delete"]);
        tap(&mut app, KeyCode::Delete);
        assert_eq!(button_words(&mut app), ["yes", "no"]);
        tap(&mut app, KeyCode::Escape);
        assert_eq!(button_words(&mut app), ["back", "delete"]);

        let mut content = app.world_mut().get_mut::<Dialog>(dialog).unwrap();
        content.rows = rows(2);
        app.update();
        assert_eq!(button_words(&mut app), ["back"], "nothing to delete");
        let mut content = app.world_mut().get_mut::<Dialog>(dialog).unwrap();
        content.rows.clear();
        content.delete_button = None;
        app.update();
        assert_eq!(button_words(&mut app), ["back"], "an empty list");
    }

    #[test]
    fn the_back_button_wears_the_buttons_materials_and_never_the_selection() {
        let mut app = dialog_app();
        let style = DialogStyle {
            back_button: Some("back".into()),
            button_raised: raised_fixture(6.),
            button_lit: lit_fixture(),
            button_pressed: raised_fixture(3.),
            selection: Some(crate::SelectionLook {
                raised: raised_fixture(8.),
                background: Color::srgb(0.7, 0.9, 0.9),
                text: Color::BLACK,
            }),
            ..default()
        };
        // The lit row cannot be deleted: that stops Delete, not Back.
        spawn_with(&mut app, list_dialog(rows(2)), style.clone());
        let back = all::<DialogBack>(&mut app)[0];
        let face = lift_face(&app, back);
        assert_eq!(raised_of(&app, face), look_of(&style.button_raised));
        super::super::tests::rest_on(&mut app, Some(back));
        assert_eq!(raised_of(&app, face), look_of(&style.button_lit));
        press(&mut app, back, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(back).is_some());
        assert_eq!(raised_of(&app, face), look_of(&style.button_pressed));
        release(&mut app, back);
        assert!(app.world().get::<Pressed>(back).is_none());
        super::super::tests::rest_on(&mut app, None);
        assert_eq!(raised_of(&app, face), look_of(&style.button_raised));
    }

    fn on_row_style() -> DialogStyle {
        DialogStyle {
            delete_place: DeletePlace::OnLitRow,
            ..list_style()
        }
    }

    /// The rows whose Delete is shown.
    fn rows_showing_delete(app: &mut App) -> Vec<Option<usize>> {
        let world = app.world_mut();
        let mut buttons = world.query::<(&DialogDelete, &Visibility)>();
        buttons
            .iter(world)
            .filter(|(_, shown)| **shown != Visibility::Hidden)
            .map(|(button, _)| button.row)
            .collect()
    }

    #[test]
    fn with_delete_on_the_rows_only_back_and_a_question_draw_buttons_below() {
        let mut app = dialog_app();
        let dialog = spawn_with(&mut app, list_dialog(asking_rows()), on_row_style());
        assert_eq!(kinds(&mut app), ["title", "list", "hint"]);
        tap(&mut app, KeyCode::Delete);
        assert_eq!(button_words(&mut app), ["yes", "no"]);
        tap(&mut app, KeyCode::Escape);
        assert_eq!(kinds(&mut app), ["title", "list", "hint"]);

        app.world_mut().entity_mut(dialog).insert(DialogStyle {
            back_button: Some("back".into()),
            ..on_row_style()
        });
        app.update();
        assert_eq!(button_words(&mut app), ["back"]);

        // The other place, on the same dialog: one button below the rows.
        app.world_mut().entity_mut(dialog).insert(list_style());
        app.update();
        assert_eq!(button_words(&mut app), ["delete"]);
        assert_eq!(rows_showing_delete(&mut app), [None]);
    }

    #[test]
    fn a_row_that_can_be_deleted_shows_its_delete_while_it_is_lit_and_nothing_is_asked() {
        let mut app = dialog_app();
        let mut content = list_dialog(rows(3));
        for row in [0, 2] {
            content.rows[row].delete = Some(question());
        }
        content.rows[2].enabled = false;
        let dialog = spawn_with(&mut app, content, on_row_style());
        assert_eq!(all::<DialogDelete>(&mut app).len(), 2, "row 1 has none");
        assert_eq!(rows_showing_delete(&mut app), [Some(0)]);
        tap(&mut app, KeyCode::ArrowDown);
        assert!(rows_showing_delete(&mut app).is_empty());
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(rows_showing_delete(&mut app), [Some(2)]);

        tap(&mut app, KeyCode::Delete);
        let asking = app.world().get::<DialogCursor>(dialog).unwrap().asking();
        assert_eq!(asking, Some((2, Asked::Delete)), "the Delete key asks too");
        assert!(rows_showing_delete(&mut app).is_empty());
        tap(&mut app, KeyCode::Escape);
        assert_eq!(rows_showing_delete(&mut app), [Some(2)]);

        let mut content = app.world_mut().get_mut::<Dialog>(dialog).unwrap();
        content.delete_button = None;
        app.update();
        assert!(all::<DialogDelete>(&mut app).is_empty(), "no word for it");
    }

    #[test]
    fn a_rows_delete_wears_the_buttons_look_inside_a_selected_row() {
        let mut app = dialog_app();
        let selection = crate::SelectionLook {
            raised: raised_fixture(8.),
            background: Color::srgb(0.7, 0.9, 0.9),
            text: Color::BLACK,
        };
        let mut style = DialogStyle {
            button_raised: raised_fixture(6.),
            button_lit: lit_fixture(),
            button_pressed: raised_fixture(3.),
            selection: Some(selection.clone()),
            ..on_row_style()
        };
        // A bevel is drawn only on a node with a border.
        style.row.border = UiRect::all(px(1));
        spawn_with(&mut app, list_dialog(asking_rows()), style.clone());
        let row = rows_drawn(&mut app)[0];
        let row_face = lift_face(&app, row);
        let name = children(&app, row_face)[0];
        let delete = all::<DialogDelete>(&mut app)[0];
        let face = lift_face(&app, delete);
        let word = children(&app, face)[0];
        assert_eq!(words(&app, word), "delete");
        let (font, ink) = text_look(&app, word);
        assert_eq!(font.font_size, style.row_button_size);
        assert_eq!(ink, style.button_text.color);
        assert_eq!(text_look(&app, name).1, selection.text);
        assert_eq!(raised_of(&app, row_face), look_of(&selection.raised));

        assert_eq!(raised_of(&app, face), look_of(&style.button_raised));
        super::super::tests::rest_on(&mut app, Some(delete));
        assert_eq!(raised_of(&app, face), look_of(&style.button_lit));
        press(&mut app, delete, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(delete).is_some());
        assert_eq!(raised_of(&app, face), look_of(&style.button_pressed));

        // The keys light another row: the button does not act any more.
        tap(&mut app, KeyCode::ArrowDown);
        assert!(app.world().get::<Pressed>(delete).is_none());
        assert_eq!(text_look(&app, name).1, style.row_text.color);
        assert_eq!(text_look(&app, word).1, style.button_text.color);
        press(&mut app, delete, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(delete).is_none());
    }

    #[test]
    fn a_row_stays_lifted_while_the_pointer_is_on_its_delete() {
        let mut app = dialog_app();
        let style = DialogStyle {
            motion: crate::Motion {
                quick: std::time::Duration::from_millis(120),
                lift_px: 2.,
                ..default()
            },
            ..on_row_style()
        };
        spawn_with(&mut app, list_dialog(asking_rows()), style);
        let row = rows_drawn(&mut app)[0];
        let face = lift_face(&app, row);
        let delete = all::<DialogDelete>(&mut app)[0];
        step(&mut app, 1);
        for under_the_pointer in [row, delete] {
            super::super::tests::rest_on(&mut app, Some(under_the_pointer));
            step(&mut app, 5);
            assert_eq!(transform(&app, face).translation.y, px(-2));
        }
    }

    #[test]
    fn with_no_first_no_is_drawn_left_and_lit() {
        let mut app = dialog_app();
        let style = DialogStyle {
            answers: AnswerOrder::NoFirst,
            ..list_style()
        };
        let (lit, plain) = (style.lit_background, style.button_background);
        spawn_with(&mut app, list_dialog(asking_rows()), style);
        tap(&mut app, KeyCode::Delete);
        assert_eq!(button_words(&mut app), ["no", "yes"]);
        let looks = |app: &mut App| {
            [false, true].map(|yes| {
                let button = answer(app, yes);
                background(app, button)
            })
        };
        assert_eq!(looks(&mut app), [lit, plain]);
        tap(&mut app, KeyCode::ArrowRight);
        assert_eq!(looks(&mut app), [plain, lit]);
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
