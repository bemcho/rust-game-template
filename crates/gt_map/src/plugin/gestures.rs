//! The player's pointer on the open full map: a left press on a pin drags it,
//! on a swatch picks its colour and on the paper starts a stroke; a right click
//! rubs out the pin or the stroke under it, or opens a note. The stroke and the
//! drag follow the pointer and end in one way, [`end_stroke`]: the button's
//! release, the map closing, a note opening, the pointer leaving the sheet or
//! the window, the window losing focus (no release is synthesized for a button
//! let go outside it), a pin or stroke rubbed out and the point caps. A held
//! button never resumes a stroke once it has ended; only a fresh press starts
//! one.
//!
//! The crate reads the presses and clears none: its systems take `Res` of the
//! input, so they cannot. The game hides the map's presses from its own systems
//! after [`MapSystems::Input`](super::MapSystems::Input), and feeds the note
//! being typed through [`MapDraft::edit`].

use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::mouse::MouseButtonInput;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use bevy::window::{CursorLeft, WindowFocused};

use super::full::{FullMapFrame, FullMapOpen};
use super::marks::{MapDraft, MapPen, MapPins, MapStrokes};
use super::{FullMapView, MapConfig};
use crate::pen::Pen;
use crate::pen::{
    PenStep, STROKE_REACH, on_paper, on_sheet, pen_spacing, pin_reach, release_tolerance,
    stroke_near, swatch_at,
};
use crate::strokes::Strokes;
use crate::view::MapView;

/// The frame as the pointer reads it: where the cursor is on it, and how large
/// it is.
type FramePointer<'w, 's> =
    Query<'w, 's, (&'static RelativeCursorPosition, &'static ComputedNode), With<FullMapFrame>>;

/// What the marks' pointer writes: the pins, the note being typed, the pen and
/// its strokes.
type MarkState<'w> = (
    ResMut<'w, MapPins>,
    ResMut<'w, MapDraft>,
    ResMut<'w, MapPen>,
    ResMut<'w, MapStrokes>,
);

/// What [`follow_marks`] leaves for [`press_marks`], which runs after the
/// wheel, and the pin drag [`end_pen_stroke`] ends. [`MapPlugin`](super::MapPlugin)
/// adds it; a game need not touch it.
#[derive(Resource, Default)]
pub struct MarkHand {
    /// The pin a left drag is moving.
    drag: Option<usize>,
    /// Whether the window took the pointer away this frame.
    lost: bool,
}

/// The input messages [`follow_marks`] reads: the left button's press and
/// release (the game hides the press, so the release is only here) and the
/// window taking the pointer away - losing focus, or the cursor leaving it. No
/// release is sent when the button is let go outside the window, so those two
/// are the only sign a stroke's or a drag's button is no longer held.
///
/// Every reader is taken whole, every frame, even with the map closed: a
/// `MessageReader` hands out only what is read, and a reader that stops at its
/// first match leaves the rest of the frame's messages for the next frame,
/// where a stale release or leave ends the gesture that frame has begun.
#[derive(SystemParam)]
pub(super) struct PointerMessages<'w, 's> {
    buttons: MessageReader<'w, 's, MouseButtonInput>,
    focus: MessageReader<'w, 's, WindowFocused>,
    leaving: MessageReader<'w, 's, CursorLeft>,
}

impl PointerMessages<'_, '_> {
    /// Whether the left button was released this frame, over every release the
    /// frame carries: a hitch's backlog can hold more than one.
    fn let_go(&mut self) -> bool {
        let mut let_go = false;
        for button in self.buttons.read() {
            let_go |= button.button == MouseButton::Left && button.state == ButtonState::Released;
        }
        let_go
    }

    /// Whether the window took the pointer away this frame, both ways and both
    /// read to the end: `||` would leave the second stream unread once the
    /// first matched.
    fn lost(&mut self) -> bool {
        let mut lost = false;
        for event in self.focus.read() {
            lost |= !event.focused;
        }
        for _ in self.leaving.read() {
            lost = true;
        }
        lost
    }
}

/// A frame's size in logical pixels, when it has been laid out.
pub(super) fn laid_out(node: &ComputedNode) -> Option<Vec2> {
    let size = node.size() * node.inverse_scale_factor;
    (size.min_element() > 0.0).then_some(size)
}

/// The frame's size in logical pixels, for the pen's spacing and release and
/// for the swatches' own boxes; none before it is laid out.
fn frame_size(frames: &FramePointer) -> Option<Vec2> {
    frames.single().ok().and_then(|(_, node)| laid_out(node))
}

/// The world's metres the frame spans across at zoom 1.
fn across(config: &MapConfig, view: &MapView) -> f32 {
    view.span()[0] * config.0.area.size
}

/// The world point (x, z) under a share of the sheet.
fn world_at(config: &MapConfig, share: Vec2) -> Vec2 {
    Vec2::from_array(config.0.area.to_world(share.to_array()))
}

/// A share of the sheet held inside it, per component.
fn within_sheet(share: [f32; 2]) -> Vec2 {
    Vec2::from_array(share).clamp(Vec2::ZERO, Vec2::ONE)
}

/// A point of the frame in pixels from its outer top-left, as the hit tests
/// take it.
fn pixels(at: Vec2, size: Vec2) -> [f32; 2] {
    [at.x * size.x, at.y * size.y]
}

/// Ends the stroke in flight, if any: every path that ends a stroke calls
/// this, so the pen has one way out. `frame` is the map frame's size in logical
/// pixels, for the release's tolerance; an unmeasured frame keeps the stroke's
/// points as they are.
fn end_stroke(
    pen: &mut Pen,
    strokes: &mut Strokes,
    view: &MapView,
    across: f32,
    frame: Option<Vec2>,
) {
    if !pen.drawing() {
        return;
    }
    let tolerance = frame.map_or(0.0, |size| release_tolerance(view, across, size.x));
    pen.finish(strokes, tolerance);
}

/// Runs before the crate's wheel, on the view as the pointer last saw it: the
/// drag of a pin and the stroke in flight follow the pointer, or end. A stroke
/// or a pin drag ends on the button's release, and in the frame the window
/// loses focus or the cursor leaves it: the release of a button let go outside
/// the window never arrives.
pub(super) fn follow_marks(
    mut messages: PointerMessages,
    open: Option<Res<FullMapOpen>>,
    frames: FramePointer,
    (view, config): (Res<FullMapView>, Res<MapConfig>),
    (mut pins, mut draft, mut pen, mut strokes): MarkState,
    mut hand: ResMut<MarkHand>,
) {
    let view = view.0;
    let across = across(&config, &view);
    // The game hides the press (`reset` also clears `pressed`), so the release
    // is read from the button messages instead.
    let let_go = messages.let_go();
    // Alt-Tab while drawing, or letting go outside the window, sends the game
    // no release (Bevy does not synthesize one), so a stroke or a pin drag in
    // flight must end on the frame's own message or it would follow a pointer
    // whose button is up, on and on. Both are `bevy_window` messages, sent
    // before the frame's systems run.
    hand.lost = messages.lost();
    if open.is_none() {
        // A stroke never outlives the map it was drawn on: one still in flight
        // when the map closes is committed where it stands (see also
        // `end_pen_on_close`, which runs in the frame the map closes). Only a
        // stroke in flight is ended: an idle closed map must not report the
        // pen or the strokes changed by a no-op end.
        if pen.drawing() {
            end_stroke(&mut pen, &mut strokes, &view, across, frame_size(&frames));
        }
        hand.drag = None;
        if draft.typing() {
            draft.close();
        }
        return;
    }
    let Ok((cursor, node)) = frames.single() else {
        return;
    };
    let size = node.size() * node.inverse_scale_factor;
    let over = cursor.cursor_over;
    let at = cursor.normalized.map(|n| n + 0.5);
    // A note being typed has the pointer as it has the keys: neither a pin nor
    // the sheet follows a drag, and no stroke goes on. A stroke already in
    // flight is committed here, where the note is found open, not on a later
    // frame: a note kept with the button still down - or opened and closed in
    // the same frame - hands back no half-drawn stroke. The click is still the
    // map's (the game hides it).
    let typing = draft.typing();
    if typing || let_go || hand.lost {
        // Guarded: `end_stroke` takes both resources mutably, and taking them
        // for nothing marks them changed, which rebuilds every stroke segment
        // (`draw_strokes`) on a frame with nothing to end - the idle frames of
        // an open note would redraw all the ink.
        if pen.drawing() {
            end_stroke(&mut pen, &mut strokes, &view, across, frame_size(&frames));
        }
        hand.drag = None;
    }
    if let (Some(index), Some(at), false) = (hand.drag, at, let_go) {
        // A held but still pointer moves nothing: writing the same value would
        // mark the pin changed and redraw the map for an unchanged picture.
        let share = within_sheet(view.to_map(at.to_array()));
        let spot = world_at(&config, share).to_array();
        if pins.pins().get(index).map(|pin| pin.at) != Some(spot) {
            pins.move_to(index, spot);
        }
    }
    // The pen follows the pointer while the button is down. A pointer that
    // leaves the sheet ends the stroke where it was drawn: a stroke never
    // reaches past the sheet's edge.
    if pen.drawing() && !typing && !let_go {
        let share = over
            .then_some(at)
            .flatten()
            .map(|at| view.to_map(at.to_array()));
        match share {
            Some(share) if on_sheet(share) => {
                let spot = world_at(&config, Vec2::from_array(share)).to_array();
                let spacing = pen_spacing(&view, across, size.x);
                if pen.needs_point(spot, spacing)
                    && pen.extend(spot, strokes.points()) == PenStep::Ended
                {
                    end_stroke(&mut pen, &mut strokes, &view, across, frame_size(&frames));
                }
            }
            _ => end_stroke(&mut pen, &mut strokes, &view, across, frame_size(&frames)),
        }
    }
}

/// Runs after the crate's wheel: while the pointer is over the open map, a left
/// press on a pin takes that pin for a drag; on a swatch it picks the colour;
/// anywhere else on the sheet it starts a stroke in the pen's colour. The right
/// click drops a pin and opens its note, rubs out a pin or a stroke, and ends a
/// stroke in flight. A press in the frame the window takes the pointer away
/// starts nothing, since the pointer it would follow is gone with the window.
///
/// Reads the presses and clears none: the game hides them after
/// `MapSystems::Input`. A key action added here would act while a note is open,
/// so gate it on `!draft.typing()`; a stroke or a pin drag is gated the same
/// way.
pub(super) fn press_marks(
    mouse: Res<ButtonInput<MouseButton>>,
    open: Option<Res<FullMapOpen>>,
    frames: FramePointer,
    (view, config): (Res<FullMapView>, Res<MapConfig>),
    (mut pins, mut draft, mut pen, mut strokes): MarkState,
    mut hand: ResMut<MarkHand>,
) {
    if open.is_none() {
        return;
    }
    let Ok((cursor, node)) = frames.single() else {
        return;
    };
    let (true, Some(at)) = (cursor.cursor_over, cursor.normalized.map(|n| n + 0.5)) else {
        return;
    };
    let size = node.size() * node.inverse_scale_factor;
    let view = view.0;
    let across = across(&config, &view);
    let typing = draft.typing();
    let share = view.to_map(at.to_array());
    let spot = world_at(&config, Vec2::from_array(share)).to_array();
    let on_the_sheet = on_sheet(share);
    let pin = if on_the_sheet {
        pins.nearest(spot, pin_reach(&view, across, size.x))
    } else {
        None
    };
    if mouse.just_pressed(MouseButton::Left) {
        // A press and a release delivered in the same frame (a click shorter
        // than a frame, or a hitch's backlog) leave `just_pressed` set after
        // the release has cleared `pressed`. Such a click may pick a swatch,
        // but must start neither a stroke nor a pin drag: both would then
        // follow the pointer with the button already up. The same goes for a
        // press in the frame the window takes the pointer away: Bevy keeps the
        // pointer where it was, so a gesture begun here would run on with no
        // release and no further window message ever coming to end it.
        let held = mouse.pressed(MouseButton::Left);
        if !typing {
            let on_frame = pixels(at, size);
            if let Some(colour) = swatch_at(on_frame, size.to_array()) {
                // A swatch is the map's chrome, not its paper: it takes the
                // click and starts no stroke. A stroke already in flight (a
                // chord put it down) keeps the colour it began in.
                if pen.colour() != colour {
                    pen.choose(colour);
                }
            } else if held && !hand.lost {
                if let Some(index) = pin {
                    hand.drag = Some(index);
                } else if on_the_sheet && on_paper(on_frame, size.to_array()) {
                    pen.begin(spot, &strokes);
                }
            }
        }
    }
    if mouse.just_pressed(MouseButton::Right) {
        // The stroke under the pointer, for the right click: a pin wins when
        // both are there. Read before the stroke in flight ends, so a right
        // click while drawing rubs out a stroke already on the map, never the
        // one it is about to commit.
        let stroke = if pin.is_none() && on_the_sheet {
            let frame = size.to_array();
            let on_frame = pixels(at, size);
            stroke_near(
                &strokes,
                &view,
                &config.0.area,
                frame,
                on_frame,
                STROKE_REACH,
            )
        } else {
            None
        };
        // Any right click ends the stroke in flight: a note that may open takes
        // the pointer, and a rub-out is the map's act too. The pin goes, with
        // the drag on it (a stale index would shove whichever pin is later
        // placed at it); with no pin under the pointer, a stroke goes; with
        // neither, the click opens a note.
        if pen.drawing() {
            end_stroke(&mut pen, &mut strokes, &view, across, frame_size(&frames));
        }
        if let Some(index) = pin {
            pins.remove(index);
            hand.drag = None;
        } else if let Some(index) = stroke {
            strokes.remove(index);
        } else if !draft.typing() && !pins.is_full() && on_the_sheet {
            // The note takes the pointer from this click on, so a drag in
            // flight ends here, not when a later frame notices the note: the
            // game's key capture runs next and Enter or Escape can close the
            // note again in this same frame, after which no frame ever sees
            // `typing` and the pointer would go back to the map as if the note
            // had never opened.
            hand.drag = None;
            draft.open(spot);
        }
    }
}

/// Ends a stroke because the map was closed, in the schedule of
/// [`MapPlugin::open_schedule`](super::MapPlugin) right after the close: the
/// frame the map closes commits what was drawn, with the button still down.
pub(super) fn end_pen_on_close(
    open: Option<Res<FullMapOpen>>,
    frames: Query<&ComputedNode, With<FullMapFrame>>,
    (view, config): (Res<FullMapView>, Res<MapConfig>),
    (mut pen, mut strokes): (ResMut<MapPen>, ResMut<MapStrokes>),
) {
    if open.is_some() || !pen.drawing() {
        return;
    }
    let across = across(&config, &view.0);
    let frame = frames.single().ok().and_then(laid_out);
    end_stroke(&mut pen, &mut strokes, &view.0, across, frame);
}

/// Ends the stroke in flight where it stands, and a pin drag in flight where
/// the pin has been moved to, as the button's release would: add it to your own
/// schedules by name, `add_systems(OnEnter(..), gt_map::end_pen_stroke)`, where
/// the screen is taken from the map (a pause, a death, a cut scene), which may
/// still show underneath, so this does not ask whether it shows. It needs the
/// resources [`MapPlugin`](super::MapPlugin) adds.
pub fn end_pen_stroke(
    frames: Query<&ComputedNode, With<FullMapFrame>>,
    (view, config): (Res<FullMapView>, Res<MapConfig>),
    (mut pen, mut strokes): (ResMut<MapPen>, ResMut<MapStrokes>),
    mut hand: ResMut<MarkHand>,
) {
    hand.drag = None;
    if !pen.drawing() {
        return;
    }
    let across = across(&config, &view.0);
    let frame = frames.single().ok().and_then(laid_out);
    end_stroke(&mut pen, &mut strokes, &view.0, across, frame);
}

/// The undo key takes back the last stroke while the map is open and no note
/// is. A note owns the key (the game's capture pops a letter with it), and the
/// map's open state is read after the close (`end_pen_on_close` and the undo
/// sit right after it in the same chain), so the frame the map closes undoes
/// nothing.
pub(super) fn undo_stroke(
    keys: Res<ButtonInput<KeyCode>>,
    open: Option<Res<FullMapOpen>>,
    draft: Res<MapDraft>,
    config: Res<MapConfig>,
    mut strokes: ResMut<MapStrokes>,
) {
    let Some(undo) = config.0.marks.as_ref().and_then(|marks| marks.undo) else {
        return;
    };
    if !keys.just_pressed(undo) || draft.typing() || open.is_none() || strokes.is_empty() {
        return;
    }
    strokes.undo();
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::schedule::ScheduleLabel;
    use bevy::ecs::system::SystemState;
    use bevy::input::mouse::AccumulatedMouseScroll;
    use bevy::time::TimeUpdateStrategy;

    use super::super::full::CloseFullMap;
    use super::super::marks::rig::*;
    use super::super::{MapPlugin, MapSurvey, MapSystems, MarkSettings};
    use super::*;
    use crate::area::distance;
    use crate::pins::NoteKey;
    use crate::strokes::{STROKE_POINTS, STROKE_TOTAL_POINTS};
    use crate::survey::Survey;

    /// A key pressed afresh, as a frame's `just_pressed` sees it, and let go
    /// after that frame: the headless app has no `InputPlugin` to clear it.
    fn press_key(app: &mut App, key: KeyCode) {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(key);
        keys.clear();
        keys.press(key);
        app.update();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(key);
        keys.clear();
    }

    fn show_map(app: &mut App, shown: bool) {
        if shown {
            app.world_mut().insert_resource(FullMapOpen);
        } else {
            app.world_mut().remove_resource::<FullMapOpen>();
        }
    }

    #[test]
    fn a_left_drag_on_the_sheet_draws_and_moves_the_sheet_by_nothing() {
        // Only the arrows slide the map; a left drag draws and must move no
        // part of the sheet: its node and the view stay exactly as they were
        // through the drag and its release, while the pen takes the pointer's
        // points.
        let mut app = game_app();
        zoom_in(&mut app);
        app.update();
        let start = view(&app);
        assert!(start.zoom > 1.0, "a zoomed sheet, where a slide would show");
        let sheet = sheet_node(&mut app);
        let mut from = Vec2::new(-0.2, -0.1);
        point_at(&mut app, from);
        press_left(&mut app);
        assert!(pen(&app).drawing(), "a press on the paper starts a stroke");
        for at in [Vec2::new(0.0, 0.0), Vec2::new(0.2, 0.1)] {
            point_at(&mut app, at);
            app.update();
            from = at;
            assert_eq!(sheet_node(&mut app), sheet, "the drag moved the sheet");
            assert_eq!(view(&app), start, "the drag moved the view");
        }
        assert_eq!(from, Vec2::new(0.2, 0.1));
        assert_eq!(in_flight(&app), Some(3), "the pointer's moves are points");
        release_left(&mut app);
        app.update();
        assert_eq!(strokes(&app).strokes().len(), 1, "the release kept it");
        assert!(!pen(&app).drawing(), "and ended the pen");
        assert_eq!(sheet_node(&mut app), sheet, "the release moved the sheet");
        assert_eq!(view(&app), start, "the release moved the view");
    }

    #[test]
    fn a_press_and_release_in_one_frame_starts_no_stroke_and_takes_no_pin() {
        // A click shorter than a frame (or a hitch's backlog) arrives as a
        // press and a release together: `ButtonInput` keeps `just_pressed` set
        // after the release cleared `pressed`, so a gesture started on
        // `just_pressed` alone would then follow a pointer whose button is up.
        // Two rigs: the click's own, and the control's at the end.
        let (mut app, mut held) = (game_app(), game_app());
        click_in_one_frame(&mut app);
        assert!(!pen(&app).drawing(), "no stroke with the button up");
        point_at(&mut app, Vec2::new(0.2, 0.0));
        app.update();
        assert!(!pen(&app).drawing());
        assert!(strokes(&app).is_empty());
        // The same for a pin under the pointer: such a click takes no pin, so
        // the move after it drags nothing.
        let at = world_under(&app, Vec2::ZERO);
        place_pin(&mut app, at);
        point_at(&mut app, Vec2::ZERO);
        app.update();
        click_in_one_frame(&mut app);
        point_at(&mut app, Vec2::new(0.2, 0.0));
        app.update();
        assert_eq!(
            pin_at(&app, 0),
            at,
            "a press and release in a frame: no pin"
        );
        assert!(!pen(&app).drawing());
        // The control: with the button held the pin is taken and dragged, so
        // the check above could fail.
        let at = world_under(&held, Vec2::ZERO);
        place_pin(&mut held, at);
        point_at(&mut held, Vec2::ZERO);
        held.update();
        press_left(&mut held);
        assert!(!pen(&held).drawing(), "the held press is the pin's");
        point_at(&mut held, Vec2::new(0.2, 0.0));
        held.update();
        assert_ne!(pin_at(&held, 0), at, "a held press does take the pin");
    }

    #[test]
    fn losing_the_window_ends_the_stroke_and_the_button_it_left_held_draws_nothing() {
        // Alt-Tab while drawing, or letting go outside the window: the game
        // gets no release, so only the window's own `WindowFocused` message can
        // end the stroke; without it the pen would follow the pointer with no
        // button down, on and on.
        let mut app = game_app();
        start_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        assert!(pen(&app).drawing(), "drawing");
        window_focus(&mut app, false);
        app.update();
        assert!(!pen(&app).drawing(), "the focus loss ended the stroke");
        assert_eq!(strokes(&app).strokes().len(), 1, "what was drawn is kept");
        let kept = strokes(&app).points();
        // Focus returns with a left button that still reads down but has no
        // fresh press behind it: moving the pointer starts nothing.
        window_focus(&mut app, true);
        app.update();
        {
            let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
            mouse.press(MouseButton::Left);
            mouse.clear_just_pressed(MouseButton::Left);
        }
        point_at(&mut app, Vec2::new(0.3, 0.2));
        app.update();
        assert!(!pen(&app).drawing(), "a held button state starts no stroke");
        assert_eq!(strokes(&app).points(), kept);
    }

    #[test]
    fn the_cursor_leaving_the_window_ends_the_stroke() {
        // A pointer that leaves the window has no sheet position and no
        // release: the stroke ends where it was drawn.
        let mut app = game_app();
        start_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        assert!(pen(&app).drawing(), "drawing");
        cursor_leaves(&mut app);
        app.update();
        assert!(!pen(&app).drawing(), "the cursor's leaving ended it");
        assert_eq!(strokes(&app).strokes().len(), 1, "what was drawn is kept");
    }

    #[test]
    fn losing_the_window_takes_a_pin_drag_with_it() {
        // The same missed release would leave a pin following the pointer with
        // no button down once the window is focused again.
        let mut app = game_app();
        let start = world_under(&app, Vec2::ZERO);
        place_pin(&mut app, start);
        point_at(&mut app, Vec2::ZERO);
        press_left(&mut app);
        point_at(&mut app, Vec2::new(0.1, 0.0));
        app.update();
        assert_ne!(pin_at(&app, 0), start, "the drag moves the pin");
        window_focus(&mut app, false);
        app.update();
        let moved = pin_at(&app, 0);
        window_focus(&mut app, true);
        app.update();
        point_at(&mut app, Vec2::new(0.3, 0.2));
        app.update();
        assert_eq!(pin_at(&app, 0), moved, "the drag ended with the focus");
    }

    #[test]
    fn a_press_and_a_window_loss_in_one_frame_start_no_gesture() {
        // Alt-Tab (or the pointer leaving the window) in the very frame of a
        // left press: the window's message ends the gesture in flight and the
        // press must not start a new one in its place. Bevy keeps the pointer
        // where it was when the window loses focus, so a stroke or a drag begun
        // here would follow a pointer whose button is gone, with no release and
        // no further window message ever coming to end it.
        let losers: [fn(&mut App); 2] = [|app| window_focus(app, false), cursor_leaves];
        for lose in losers {
            // Over the paper: no stroke, on that frame or after the move.
            let mut app = game_app();
            point_at(&mut app, Vec2::ZERO);
            app.update();
            press_and_lose_in_one_frame(&mut app, lose);
            assert!(!pen(&app).drawing(), "no stroke with the window gone");
            assert!(strokes(&app).is_empty());
            point_at(&mut app, Vec2::new(0.2, 0.0));
            app.update();
            assert!(!pen(&app).drawing(), "no stroke after the move either");
            assert!(strokes(&app).is_empty());
            // Over a pin: no drag, so the move takes nothing with it.
            let at = world_under(&app, Vec2::ZERO);
            place_pin(&mut app, at);
            point_at(&mut app, Vec2::ZERO);
            app.update();
            press_and_lose_in_one_frame(&mut app, lose);
            assert!(!pen(&app).drawing());
            point_at(&mut app, Vec2::new(0.2, 0.0));
            app.update();
            assert_eq!(
                pin_at(&app, 0),
                at,
                "the press lost with the window: no pin"
            );
        }
    }

    #[test]
    fn a_backlog_of_button_messages_is_drained_in_one_frame() {
        // A hitch's backlog can deliver two releases and a fresh press in one
        // frame. A reader that stops at its first match leaves the second
        // release unread, and the next frame reads it and ends the stroke the
        // press had just begun.
        let mut app = game_app();
        start_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        assert!(pen(&app).drawing(), "drawing");
        {
            let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
            mouse.clear();
            mouse.press(MouseButton::Left);
        }
        release_left(&mut app);
        release_left(&mut app);
        press_message(&mut app);
        app.update();
        assert_eq!(
            strokes(&app).strokes().len(),
            1,
            "the first release kept it"
        );
        assert!(pen(&app).drawing(), "the press began the next stroke");
        app.update();
        assert!(
            pen(&app).drawing(),
            "no release is left to end it a frame late"
        );
        assert_eq!(strokes(&app).strokes().len(), 1);
    }

    #[test]
    fn both_window_messages_are_taken_in_the_frame_they_arrive() {
        // A focus loss and the cursor leaving in the same frame: a reader that
        // stops at the focus message leaves the leave unread, and the press
        // after it draws nothing - the press's own frame reads the leftover,
        // and a press in a frame that lost the window starts no stroke. The
        // fresh press is the frame right after the one that took both
        // messages, with no idle frame between: an idle frame would read the
        // leftover before the press's frame could.
        let mut app = game_app();
        // Time pinned still, so no fixed update ever runs: that is what clears
        // the messages (`TimePlugin` holds their update until one), and this
        // leg needs an unread leave to stay in the buffer for the next frame.
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        start_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        assert!(pen(&app).drawing(), "drawing");
        window_focus(&mut app, false);
        cursor_leaves(&mut app);
        app.update();
        assert!(!pen(&app).drawing(), "the window ended the stroke");
        assert_eq!(strokes(&app).strokes().len(), 1);
        // A fresh press draws again, and no leftover message ends it.
        point_at(&mut app, Vec2::new(0.1, 0.0));
        press_left(&mut app);
        assert!(pen(&app).drawing(), "the new stroke draws");
        app.update();
        assert!(
            pen(&app).drawing(),
            "the cursor's leave was read with the focus loss"
        );
        assert_eq!(strokes(&app).strokes().len(), 1);
    }

    #[test]
    fn the_window_streams_are_empty_after_the_frame_has_read_them() {
        // The belt to the braces above: the reader itself, with no map in the
        // way. `lost` runs twice in the one frame: a second look can only find
        // a message if the first left one unread. No frame runs here at all,
        // so no message update can empty these buffers: only the reader in the
        // test can.
        let mut app = marks_app();
        let mut state = SystemState::<(PointerMessages,)>::new(app.world_mut());
        window_focus(&mut app, false);
        cursor_leaves(&mut app);
        let (mut messages,) = state
            .get_mut(app.world_mut())
            .expect("the map's message readers");
        assert!(!messages.focus.is_empty(), "the frame's focus loss");
        assert!(!messages.leaving.is_empty(), "the frame's cursor leave");
        assert!(messages.lost(), "the frame lost the window");
        assert!(messages.focus.is_empty(), "the focus stream is read whole");
        assert!(
            messages.leaving.is_empty(),
            "the leave is not left for later"
        );
        assert!(!messages.lost(), "a second look finds nothing");
    }

    #[test]
    fn window_messages_while_the_map_is_closed_do_not_end_a_later_stroke() {
        // The window's messages are the frame's, not the map's: they are read
        // before the map's open state is known, so a shut map sees them too. A
        // tail left unread there would make the frame that opens the map look
        // like one that lost the window, and the press would start nothing.
        // This leg needs the `held && !lost` gate as well as the whole-stream
        // read: without the gate the leftover leaves the press free to begin a
        // stroke, so the test tells the two apart only with both in place.
        let mut app = game_app();
        point_at(&mut app, Vec2::ZERO);
        show_map(&mut app, false);
        window_focus(&mut app, false);
        cursor_leaves(&mut app);
        app.update();
        show_map(&mut app, true);
        // The frame the map opens is the one that would read a leftover.
        press_left(&mut app);
        assert!(pen(&app).drawing(), "a press on the newly opened map draws");
        app.update();
        assert!(pen(&app).drawing(), "nothing from the closed map ended it");
        assert!(strokes(&app).is_empty());
    }

    #[test]
    fn a_swatch_click_picks_the_colour_and_starts_no_stroke() {
        let mut app = game_app();
        // Swatch 2's middle, from the frame's outer top-left corner (the frame
        // is 1000 x 600 in this rig; see `swatch_at`).
        let size = Vec2::new(1000.0, 600.0);
        let at = Vec2::new(2.0 + 8.0 + 2.0 * 30.0 + 12.0, 600.0 - 2.0 - 8.0 - 12.0);
        point_at(&mut app, at / size - Vec2::splat(0.5));
        press_left(&mut app);
        assert_eq!(pen(&app).colour(), 2);
        assert!(!pen(&app).drawing(), "a swatch is chrome, not paper");
        release_left(&mut app);
        app.update();
        assert!(strokes(&app).is_empty(), "no stroke from a swatch");
    }

    #[test]
    fn a_left_press_on_a_pin_takes_the_pin_not_the_pen() {
        let mut app = game_app();
        zoom_in(&mut app);
        let pinned = world_under(&app, Vec2::ZERO);
        place_pin(&mut app, pinned);
        point_at(&mut app, Vec2::ZERO);
        press_left(&mut app);
        assert!(!pen(&app).drawing(), "the pin took the press");
        point_at(&mut app, Vec2::new(0.05, 0.0));
        app.update();
        assert_ne!(pin_at(&app, 0), pinned, "the pin follows the pointer");
        assert!(strokes(&app).is_empty(), "and no stroke is drawn under it");
        release_left(&mut app);
        app.update();
    }

    #[test]
    fn a_right_click_rubs_out_a_stroke_and_a_pin_under_the_pointer_wins() {
        let mut app = game_app();
        let first = view(&app);
        // Draw a stroke across the frame's middle, then release it.
        draw_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        assert_eq!(strokes(&app).strokes().len(), 1);
        // A right click on the stroke's first point rubs it out, and drops no
        // note there either.
        point_at(&mut app, Vec2::ZERO);
        right_click(&mut app);
        assert!(
            strokes(&app).is_empty(),
            "the stroke under the pointer goes"
        );
        assert!(!typing(&app), "no note");
        // A fresh stroke across the same spot, then a pin right on it: the pin
        // wins the right click, so it goes and the stroke stays.
        draw_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        assert_eq!(strokes(&app).strokes().len(), 1);
        let pinned = world_under_view(&app, first, Vec2::ZERO);
        place_pin(&mut app, pinned);
        point_at(&mut app, Vec2::ZERO);
        right_click(&mut app);
        assert!(pins(&app).pins().is_empty(), "the pin goes first");
        assert_eq!(strokes(&app).strokes().len(), 1, "and the stroke stays");
        assert!(!typing(&app), "no note");
    }

    #[test]
    fn a_note_being_typed_holds_the_pins_and_the_pen_still() {
        let mut app = game_app();
        zoom_in(&mut app);
        let start = view(&app);
        point_at(&mut app, Vec2::ZERO);
        right_click(&mut app);
        assert!(typing(&app), "the note is open");
        // A press on the paper starts no stroke while the note is typed, and
        // the pointer's move adds nothing.
        point_at(&mut app, Vec2::new(0.2, 0.1));
        press_left(&mut app);
        assert!(!pen(&app).drawing());
        point_at(&mut app, Vec2::new(0.4, 0.2));
        app.update();
        assert!(!pen(&app).drawing());
        assert_eq!(view(&app), start, "no drawing into a note");
        release_left(&mut app);
        app.update();
        // Nor does a press that lands on a pin move it: the pointer leaves the
        // pin's spot and the pin stays where it was.
        let pinned = world_under(&app, Vec2::ZERO);
        place_pin(&mut app, pinned);
        point_at(&mut app, Vec2::ZERO);
        press_left(&mut app);
        point_at(&mut app, Vec2::new(0.3, 0.2));
        app.update();
        assert_eq!(view(&app), start, "no drag from a pin either");
        assert_eq!(pin_at(&app, 0), pinned, "the pin stays put");
        release_left(&mut app);
        app.update();
        // The note is dropped: the pointer is the map's again.
        edit(&mut app, &[NoteKey::Drop]);
        app.update();
        assert!(!typing(&app));
        // A stroke already in flight stops the moment a note opens over it,
        // rather than waiting under the note to be handed back.
        point_at(&mut app, Vec2::new(0.1, 0.1));
        press_left(&mut app);
        assert!(pen(&app).drawing());
        point_at(&mut app, Vec2::new(0.2, 0.1));
        app.update();
        assert_eq!(
            in_flight(&app),
            Some(2),
            "the stroke is live before the note"
        );
        right_click(&mut app);
        assert!(
            typing(&app),
            "the right click opened a note over the stroke"
        );
        assert!(!pen(&app).drawing(), "the stroke ended with the note");
        assert_eq!(strokes(&app).strokes().len(), 1, "what was drawn is kept");
        let kept = strokes(&app).strokes()[0].points.len();
        // Keeping it with the button still down hands the stroke back to
        // nothing: it stopped when the note opened, it was not paused.
        point_at(&mut app, Vec2::new(0.3, 0.1));
        app.update();
        assert_eq!(
            strokes(&app).strokes().len(),
            1,
            "no second stroke under it"
        );
        assert_eq!(strokes(&app).strokes()[0].points.len(), kept);
        edit(&mut app, &[NoteKey::Drop]);
        app.update();
        assert!(!typing(&app));
        point_at(&mut app, Vec2::new(0.4, 0.1));
        app.update();
        assert!(!pen(&app).drawing(), "the stroke did not come back");
        assert_eq!(strokes(&app).strokes()[0].points.len(), kept);
        release_left(&mut app);
        app.update();
        // A fresh press is a fresh stroke.
        point_at(&mut app, Vec2::new(-0.4, -0.3));
        press_left(&mut app);
        assert!(pen(&app).drawing(), "a new press draws again");
        release_left(&mut app);
        app.update();
    }

    #[test]
    fn a_note_kept_in_the_frame_it_opens_ends_the_stroke_in_flight() {
        // A stroke is live and a right click opens a note that the game's key
        // capture, later in the same `PreUpdate`, keeps: the note is gone
        // before any later frame can see it open. Ending the stroke only on a
        // frame that finds `typing()` would let it outlive the note and go on
        // drawing from the very next frame, as if the note had never taken the
        // pointer.
        fn keep_the_note(mut draft: ResMut<MapDraft>, mut pins: ResMut<MapPins>) {
            if draft.typing() {
                draft.edit([NoteKey::Keep], &mut pins.0);
            }
        }
        let mut app = game_app();
        app.add_systems(PreUpdate, keep_the_note.after(MapSystems::Input));
        let start = view(&app);
        point_at(&mut app, Vec2::new(0.2, 0.2));
        press_left(&mut app);
        point_at(&mut app, Vec2::new(0.3, 0.2));
        app.update();
        assert_eq!(in_flight(&app), Some(2), "the stroke is live");
        // The click's frame has a still pointer, so it adds nothing of its
        // own; the frames after it are where a surviving stroke would show.
        right_click(&mut app);
        assert!(!typing(&app));
        assert_eq!(pins(&app).pins().len(), 1, "kept in the frame it opened");
        assert!(!pen(&app).drawing(), "the stroke ended with the note");
        assert_eq!(
            strokes(&app).strokes().len(),
            1,
            "the interrupted stroke is kept"
        );
        let kept = strokes(&app).strokes()[0].points.len();
        assert_eq!(view(&app), start);
        // No release is sent: the button is still held. The stroke the note
        // ended must not come back now that the note is gone.
        point_at(&mut app, Vec2::new(0.4, 0.2));
        app.update();
        assert!(!pen(&app).drawing(), "the stroke is gone with the note");
        assert_eq!(
            strokes(&app).strokes().len(),
            1,
            "and stays gone while held"
        );
        assert_eq!(strokes(&app).strokes()[0].points.len(), kept);
        // A fresh press draws again: let go, press again away from the pin the
        // kept note left behind.
        release_left(&mut app);
        app.update();
        point_at(&mut app, Vec2::new(-0.3, 0.3));
        press_left(&mut app);
        assert!(pen(&app).drawing(), "a new press starts a new stroke");
        release_left(&mut app);
        app.update();
    }

    #[test]
    fn a_stroke_ends_where_the_pointer_leaves_the_sheet() {
        let mut app = game_app();
        start_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        assert_eq!(in_flight(&app), Some(2));
        // The pointer leaves the frame: the stroke is kept where it was drawn.
        hover(&mut app, false, Vec2::new(0.4, 0.0));
        app.update();
        assert!(
            !pen(&app).drawing(),
            "a stroke never reaches outside the sheet"
        );
        assert_eq!(strokes(&app).strokes().len(), 1);
        let kept = strokes(&app).strokes()[0].points.len();
        // Back over the sheet with the button still down: nothing extends.
        hover(&mut app, true, Vec2::new(0.3, 0.0));
        app.update();
        assert!(!pen(&app).drawing());
        assert_eq!(strokes(&app).strokes()[0].points.len(), kept);
    }

    #[test]
    fn rubbing_out_the_pin_a_drag_holds_ends_the_drag_with_it() {
        // Right-clicking a dragged pin removes it; the drag's index must not
        // outlive it, or the button still held shoves whichever pin is placed
        // at that index next.
        let mut app = game_app();
        zoom_in(&mut app);
        let held = world_under(&app, Vec2::ZERO);
        place_pin(&mut app, held);
        press_left(&mut app);
        // The pin follows the pointer: move it off the frame's middle.
        point_at(&mut app, Vec2::new(-0.1, -0.1));
        app.update();
        let dragged = pin_at(&app, 0);
        assert!(distance(dragged, held) > 0.0);
        right_click(&mut app);
        assert!(pins(&app).pins().is_empty(), "the click rubbed the pin out");
        // The next pin takes the removed one's index. It is far from the
        // pointer, so a drag still holding that index would pull it there.
        let fresh = world_under(&app, Vec2::new(-0.4, -0.4));
        app.world_mut()
            .resource_mut::<MapPins>()
            .place(fresh, "fresh");
        app.update();
        assert_eq!(
            pin_at(&app, 0),
            fresh,
            "the removed pin's drag took no new pin"
        );
    }

    #[test]
    fn a_pin_drag_moves_only_the_pin() {
        let mut app = game_app();
        zoom_in(&mut app);
        let start = view(&app);
        // A pin under the pointer (the frame's middle): the press takes it.
        let at = world_under(&app, Vec2::ZERO);
        place_pin(&mut app, at);
        press_left(&mut app);
        assert!(!pen(&app).drawing(), "the pin took the press, not the pen");
        hover(&mut app, true, Vec2::new(0.2, 0.1));
        app.update();
        assert_eq!(view(&app), start, "the map stays");
        let target = world_under_view(&app, start, Vec2::new(0.2, 0.1));
        assert!(distance(pin_at(&app, 0), target) < 1e-2, "the pin follows");
        assert!(strokes(&app).is_empty());
        release_left(&mut app);
        app.update();
        // The pin drag clamps to the sheet: dragged into the black bars it
        // stops on the sheet's edge.
        press_left(&mut app);
        hover(&mut app, true, Vec2::new(-0.45, 0.0));
        app.update();
        let area = app.world().resource::<super::super::MapConfig>().0.area;
        let share = area.to_share(pin_at(&app, 0));
        assert!(on_sheet(share), "the pin stays on the sheet: {share:?}");
        release_left(&mut app);
        app.update();
    }

    /// The view zoomed out to the whole map, where black bars show beside the
    /// sheet.
    fn zoomed_out(app: &mut App) -> MapView {
        let plugin = app.world().resource::<super::super::MapConfig>().0.clone();
        let out = plugin.home_view().zoomed(-50.0, [0.5; 2], plugin.zoom_max);
        set_view(app, out);
        out
    }

    #[test]
    fn zoomed_out_the_black_bars_beside_the_sheet_take_no_pin() {
        let mut app = game_app();
        let out = zoomed_out(&mut app);
        // Left of the sheet (it spans about 0.23..0.77 of the frame's width).
        point_at(&mut app, Vec2::new(-0.45, 0.0));
        assert!(!on_sheet(out.to_map([0.05, 0.5])));
        right_click(&mut app);
        assert!(!typing(&app), "no pin in the bar");
        point_at(&mut app, Vec2::ZERO);
        right_click(&mut app);
        assert!(typing(&app), "on the sheet it does");
    }

    #[test]
    fn a_pin_dragged_into_the_bars_stays_on_the_world() {
        let mut app = game_app();
        let out = zoomed_out(&mut app);
        let at = world_under_view(&app, out, Vec2::ZERO);
        place_pin(&mut app, at);
        press_left(&mut app);
        point_at(&mut app, Vec2::new(-0.45, 0.0));
        app.update();
        let at = pin_at(&app, 0);
        // The clamp lands on the sheet's edge, which is the map's.
        let half = 1440.0 * 2.4 / 2.0;
        assert!(
            at[0].abs().max(at[1].abs()) <= half + 1e-2,
            "{at:?} is off the sheet"
        );
        let area = app.world().resource::<super::super::MapConfig>().0.area;
        assert!(on_sheet(area.to_share(at)));
    }

    #[test]
    fn a_pin_leaves_the_survey_alone() {
        let mut app = game_app();
        let mut seen = Survey::new([-1728.0, -1728.0], 32.0, 108).unwrap();
        let far = [-1400.0, 500.0];
        assert!(!seen.contains(far));
        seen.reveal_around([840.0, -113.0], 300.0);
        app.insert_resource(MapSurvey(seen.clone()));
        place_pin(&mut app, far);
        right_click(&mut app);
        edit(&mut app, &[NoteKey::Drop]);
        app.update();
        let after = &app.world().resource::<MapSurvey>().0;
        assert_eq!(after, &seen, "a pin reveals nothing and hides nothing");
        assert!(!after.contains(far));
        assert_eq!(pins(&app).pins().len(), 1);
    }

    /// Counts the frames on which anything the open map draws from changed.
    #[derive(Resource, Default)]
    struct Touched(usize);

    fn touch_map_resources(
        mut touched: ResMut<Touched>,
        view: Res<FullMapView>,
        pins: Res<MapPins>,
        draft: Res<MapDraft>,
        (pen, strokes): (Res<MapPen>, Res<MapStrokes>),
    ) {
        if view.is_changed()
            || pins.is_changed()
            || draft.is_changed()
            || pen.is_changed()
            || strokes.is_changed()
        {
            touched.0 += 1;
        }
    }

    #[test]
    fn a_held_still_drag_marks_nothing_changed() {
        // Holding the button without moving the pointer must not report the
        // view, the pin, the pen or the strokes changed: there is nothing new
        // to draw.
        let mut app = game_app();
        app.init_resource::<Touched>();
        app.add_systems(Update, touch_map_resources);
        app.update();
        zoom_in(&mut app);
        // The press lands on the map with no pin under it: a stroke.
        press_left(&mut app);
        assert!(pen(&app).drawing());
        app.world_mut().resource_mut::<Touched>().0 = 0;
        for frame in 0..3 {
            app.update();
            let touched = app.world().resource::<Touched>().0;
            assert_eq!(touched, 0, "reported changed on held-still frame {frame}");
        }
        release_left(&mut app);
        app.update();
        // The same for a pin held under the pointer: it stays where it is.
        let at = world_under(&app, Vec2::ZERO);
        place_pin(&mut app, at);
        press_left(&mut app);
        app.world_mut().resource_mut::<Touched>().0 = 0;
        for frame in 0..3 {
            app.update();
            let touched = app.world().resource::<Touched>().0;
            assert_eq!(touched, 0, "a held pin reported changed on frame {frame}");
        }
        assert_eq!(pin_at(&app, 0), at);
    }

    #[test]
    fn an_idle_closed_map_marks_nothing_changed() {
        // The closed branch of `follow_marks` ends a stroke and closes a note
        // only when one is there: a closed map with neither must not report
        // the draft, the pen or the strokes changed, frame after frame.
        fn touch_marks(
            mut touched: ResMut<Touched>,
            (draft, pen, strokes): (Res<MapDraft>, Res<MapPen>, Res<MapStrokes>),
        ) {
            if draft.is_changed() || pen.is_changed() || strokes.is_changed() {
                touched.0 += 1;
            }
        }
        let mut app = game_app();
        app.init_resource::<Touched>();
        app.add_systems(Update, touch_marks);
        draw_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        show_map(&mut app, false);
        // The frame that finds the map shut may settle things; the idle
        // frames after it must not write.
        app.update();
        app.world_mut().resource_mut::<Touched>().0 = 0;
        for frame in 0..3 {
            app.update();
            let touched = app.world().resource::<Touched>().0;
            assert_eq!(touched, 0, "reported changed on closed frame {frame}");
        }
    }

    #[test]
    fn marks_read_the_presses_and_clear_nothing() {
        // The crate consumes no input: a left press, a right press and a wheel
        // notch over the open map in one frame leave `ButtonInput` and the
        // scroll as the test set them, not even marked changed. The test marks
        // are the baseline; any later write would show.
        let mut app = marks_app();
        {
            let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
            mouse.press(MouseButton::Left);
            mouse.press(MouseButton::Right);
        }
        app.world_mut()
            .resource_mut::<AccumulatedMouseScroll>()
            .delta = Vec2::new(0.0, 1.0);
        let stamps = |app: &App| {
            let world = app.world();
            (
                world
                    .resource_ref::<ButtonInput<MouseButton>>()
                    .last_changed(),
                world
                    .resource_ref::<AccumulatedMouseScroll>()
                    .last_changed(),
                world.resource_ref::<ButtonInput<KeyCode>>().last_changed(),
            )
        };
        let before = stamps(&app);
        app.update();
        assert_eq!(stamps(&app), before, "something took the input mutably");
        let mouse = app.world().resource::<ButtonInput<MouseButton>>();
        assert!(mouse.just_pressed(MouseButton::Left));
        assert!(mouse.just_pressed(MouseButton::Right));
        let scroll = app.world().resource::<AccumulatedMouseScroll>();
        assert_eq!(scroll.delta, Vec2::new(0.0, 1.0));
        // And the map did act on them: the wheel zoomed it, the clicks drew
        // and opened a note.
        assert!(view(&app).zoom > 1.0);
        assert!(typing(&app));
    }

    #[test]
    fn the_map_closing_with_the_button_held_keeps_the_stroke_and_ends_the_pen() {
        let mut app = game_app();
        start_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        assert!(pen(&app).drawing());
        app.world_mut().write_message(CloseFullMap);
        app.update();
        assert!(app.world().get_resource::<FullMapOpen>().is_none());
        assert!(!pen(&app).drawing(), "the closing frame ended the stroke");
        assert_eq!(strokes(&app).strokes().len(), 1, "what was drawn is kept");
        let kept = strokes(&app).points();
        // The button is still down as far as anything can tell: moving the
        // pointer adds no point and starts no stroke.
        point_at(&mut app, Vec2::new(0.3, 0.1));
        app.update();
        assert!(!pen(&app).drawing());
        assert_eq!(strokes(&app).points(), kept);
        assert_eq!(strokes(&app).strokes().len(), 1);
    }

    #[test]
    fn a_closed_map_ends_the_stroke_drops_the_drag_and_closes_the_note() {
        // A map closed by the game's own means (the resource gone, no
        // message) still ends what was in flight, in the frame the pointer's
        // follow finds it closed.
        let mut app = game_app();
        let at = world_under(&app, Vec2::ZERO);
        place_pin(&mut app, at);
        point_at(&mut app, Vec2::ZERO);
        press_left(&mut app);
        let from = world_under(&app, Vec2::new(0.2, 0.0));
        let to = world_under(&app, Vec2::new(0.3, 0.0));
        {
            let mut pen = app.world_mut().resource_mut::<MapPen>();
            pen.begin(from, &Strokes::default());
            pen.extend(to, 0);
        }
        app.world_mut().resource_mut::<MapDraft>().open(from);
        show_map(&mut app, false);
        app.update();
        assert!(!pen(&app).drawing(), "the stroke ended");
        assert_eq!(strokes(&app).strokes().len(), 1, "and is kept");
        assert!(!typing(&app), "the note closed");
        // Open again, the pointer elsewhere: the drag did not outlive the map.
        show_map(&mut app, true);
        point_at(&mut app, Vec2::new(0.3, 0.2));
        app.update();
        assert_eq!(pin_at(&app, 0), at, "the drag was dropped");
    }

    #[test]
    fn a_stroke_ended_at_the_per_stroke_cap_does_not_resume_while_the_button_is_held() {
        // The stroke's own cap (256 points) ends it with the map's whole budget
        // (4096) still nearly all free: a held button must still not resume
        // it, and the next press must start a fresh stroke.
        let mut app = game_app();
        point_at(&mut app, Vec2::ZERO);
        press_left(&mut app);
        assert!(pen(&app).drawing(), "the press started a stroke");
        // Back and forth a hundredth of the frame, past the pen's four-pixel
        // step at this zoom: a point a frame.
        for step in 0..STROKE_POINTS {
            let x = if step % 2 == 0 { 0.01 } else { 0.0 };
            point_at(&mut app, Vec2::new(x, 0.0));
            app.update();
            if !pen(&app).drawing() {
                break;
            }
        }
        assert!(!pen(&app).drawing(), "the per-stroke cap ended the stroke");
        assert_eq!(strokes(&app).strokes().len(), 1, "and kept it");
        let kept = strokes(&app).points();
        assert!(
            kept + STROKE_POINTS <= STROKE_TOTAL_POINTS,
            "the whole budget is far from spent: {kept} points"
        );
        // The button is held: more movement draws nothing.
        point_at(&mut app, Vec2::new(0.02, 0.0));
        app.update();
        assert!(!pen(&app).drawing());
        assert_eq!(strokes(&app).points(), kept);
        // Released and pressed again, a fresh stroke starts: there is room.
        release_left(&mut app);
        app.update();
        point_at(&mut app, Vec2::new(-0.2, -0.2));
        press_left(&mut app);
        assert!(pen(&app).drawing(), "a fresh press starts another stroke");
        release_left(&mut app);
        app.update();
        assert_eq!(
            strokes(&app).points(),
            kept,
            "a one-point stroke is dropped"
        );
    }

    #[test]
    fn undo_takes_back_the_last_stroke_but_not_while_a_note_is_open() {
        let mut app = game_app();
        draw_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        draw_stroke(&mut app, Vec2::new(-0.2, -0.2), Vec2::new(-0.1, -0.2));
        assert_eq!(strokes(&app).strokes().len(), 2);
        let last = strokes(&app).strokes()[1].clone();
        // A note owns the key: the game's capture pops its letter, and the
        // undo takes no stroke back. The click lands on clear paper, away from
        // both strokes.
        point_at(&mut app, Vec2::new(-0.3, 0.3));
        right_click(&mut app);
        assert!(typing(&app));
        press_key(&mut app, KeyCode::Backspace);
        assert_eq!(strokes(&app).strokes().len(), 2, "the note owns the key");
        edit(&mut app, &[NoteKey::Drop]);
        app.update();
        assert!(!typing(&app));
        // With no note open, the key undoes the last stroke.
        press_key(&mut app, KeyCode::Backspace);
        assert_eq!(strokes(&app).strokes().len(), 1);
        assert_ne!(strokes(&app).strokes()[0], last, "the newest went");
        // A key that is not the undo takes nothing back.
        press_key(&mut app, KeyCode::KeyZ);
        assert_eq!(strokes(&app).strokes().len(), 1);
        // With no undo key, nothing is undone.
        let settings = MarkSettings {
            undo: None,
            ..MarkSettings::default()
        };
        let mut none = game_app_with(MapPlugin {
            marks: Some(settings),
            ..framed()
        });
        draw_stroke(&mut none, Vec2::ZERO, Vec2::new(0.1, 0.0));
        press_key(&mut none, KeyCode::Backspace);
        assert_eq!(strokes(&none).strokes().len(), 1);
    }

    #[test]
    fn the_frame_the_map_closes_undoes_nothing() {
        // The game's schedule: the map opens and closes in `Update`, where its
        // own systems read the state the frame settled.
        let plugin = MapPlugin {
            open_schedule: Update.intern(),
            ..framed()
        };
        let mut app = game_app_with(plugin);
        draw_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        assert_eq!(strokes(&app).strokes().len(), 1);
        app.world_mut().write_message(CloseFullMap);
        {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.release(KeyCode::Backspace);
            keys.clear();
            keys.press(KeyCode::Backspace);
        }
        app.update();
        assert!(app.world().get_resource::<FullMapOpen>().is_none());
        assert_eq!(
            strokes(&app).strokes().len(),
            1,
            "the closing frame undoes nothing"
        );
    }

    #[test]
    fn end_pen_stroke_ends_a_pin_drag_where_the_pin_was_moved_to() {
        #[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
        struct ScreenTaken;
        let mut app = game_app();
        app.add_systems(ScreenTaken, end_pen_stroke);
        let start = world_under(&app, Vec2::ZERO);
        place_pin(&mut app, start);
        point_at(&mut app, Vec2::ZERO);
        press_left(&mut app);
        point_at(&mut app, Vec2::new(0.1, 0.0));
        app.update();
        let moved = pin_at(&app, 0);
        assert_ne!(moved, start, "the drag moves the pin");
        app.world_mut().run_schedule(ScreenTaken);
        assert_eq!(
            pin_at(&app, 0),
            moved,
            "the pin stays where the drag had it"
        );
        // The button is still down and the map still open, as under a pause:
        // the pointer moves, and the pin no longer follows it.
        point_at(&mut app, Vec2::new(0.3, 0.2));
        app.update();
        assert_eq!(pin_at(&app, 0), moved, "the drag is gone");
    }

    #[test]
    fn end_pen_stroke_commits_the_stroke_where_the_game_runs_it() {
        #[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
        struct ScreenTaken;
        let mut app = game_app();
        app.add_systems(ScreenTaken, end_pen_stroke);
        start_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        assert!(pen(&app).drawing(), "drawing");
        // The map is still open underneath, as under a pause.
        app.world_mut().run_schedule(ScreenTaken);
        assert!(!pen(&app).drawing(), "the stroke ended");
        assert_eq!(strokes(&app).strokes().len(), 1, "and is kept");
        assert!(app.world().get_resource::<FullMapOpen>().is_some());
        // With none in flight it writes nothing.
        let before = app.world().resource_ref::<MapPen>().last_changed();
        app.world_mut().run_schedule(ScreenTaken);
        assert_eq!(app.world().resource_ref::<MapPen>().last_changed(), before);
    }
}
