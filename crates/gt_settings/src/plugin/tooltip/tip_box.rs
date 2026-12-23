//! The box itself, the same for a Settings row and for a game's node: how it
//! is spawned, placed, faded and painted. It is placed by the size the last
//! layout gave it, so it is unseen on the frame it is spawned.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

use crate::placement::{Area, place};
use crate::plugin::ReduceMotion;
use crate::plugin::screen::{ScreenStyle, text_font};

const FADE: Duration = Duration::from_millis(120);

/// Where a node is, in UI pixels, once it has been laid out.
pub(super) fn area_of(node: &ComputedNode, transform: &UiGlobalTransform) -> Option<Area> {
    let size = node.size() * node.inverse_scale_factor;
    let middle = transform.translation * node.inverse_scale_factor;
    (size != Vec2::ZERO).then(|| Area {
        left: middle.x - size.x / 2.0,
        top: middle.y - size.y / 2.0,
        right: middle.x + size.x / 2.0,
        bottom: middle.y + size.y / 2.0,
    })
}

#[derive(Component)]
pub(in crate::plugin) struct TooltipBox;

#[derive(Component)]
pub(in crate::plugin) struct TooltipLine;

/// The spawned box.
pub(super) struct ShownBox {
    frame: Entity,
    about: Entity,
    detail: Entity,
    /// `None` until a layout has given it a size and it has been placed.
    visible_for: Option<Duration>,
}

impl ShownBox {
    pub(super) fn despawn(self, commands: &mut Commands) {
        commands.entity(self.frame).try_despawn();
    }
}

/// What a box says.
pub(super) struct Words {
    pub(super) about: String,
    /// The second line.
    pub(super) detail: Option<String>,
}

type FrameParts = (
    &'static mut Node,
    &'static mut BackgroundColor,
    &'static mut BorderColor,
    &'static mut Visibility,
    &'static ComputedNode,
);

type LineParts = (
    &'static mut Node,
    &'static mut Text,
    &'static mut TextFont,
    &'static mut TextColor,
);

/// The box and its two lines.
#[derive(SystemParam)]
pub(in crate::plugin) struct Boxes<'w, 's> {
    frames: Query<'w, 's, FrameParts, (With<TooltipBox>, Without<TooltipLine>)>,
    lines: Query<'w, 's, LineParts, (With<TooltipLine>, Without<TooltipBox>)>,
}

/// Where the box belongs this frame.
pub(super) struct Spot {
    pub(super) anchor: (f32, f32),
    pub(super) keep_clear: Area,
    pub(super) window: (f32, f32),
}

/// The frame's time, and how long a box takes to fade in.
#[derive(Clone, Copy)]
pub(super) struct Fade {
    step: Duration,
    length: Duration,
}

impl Fade {
    pub(super) fn new(step: Duration, reduce_motion: &ReduceMotion) -> Self {
        let length = if reduce_motion.on() {
            Duration::ZERO
        } else {
            FADE
        };
        Self { step, length }
    }
}

/// How solid the box and its words are.
struct Paint<'a> {
    style: &'a ScreenStyle,
    alpha: f32,
}

impl Paint<'_> {
    fn faded(&self, color: Color) -> Color {
        color.with_alpha(color.alpha() * self.alpha)
    }

    fn background(&self) -> BackgroundColor {
        let color = self.style.tooltip_background.unwrap_or(self.style.panel);
        BackgroundColor(self.faded(color))
    }

    fn border(&self) -> BorderColor {
        let color = self.style.tooltip_border.unwrap_or(self.style.panel_border);
        BorderColor::all(self.faded(color))
    }

    fn text(&self) -> TextColor {
        let color = self.style.tooltip_text.unwrap_or(self.style.text);
        TextColor(self.faded(color))
    }

    fn font(&self) -> TextFont {
        let size = self.style.tooltip_font_size.unwrap_or(self.style.font_size);
        text_font(self.style, None).with_font_size(size)
    }
}

/// The box before it has a place.
fn frame_node(style: &ScreenStyle) -> Node {
    let size = style.tooltip_font_size.unwrap_or(style.font_size);
    Node {
        position_type: PositionType::Absolute,
        left: px(0),
        top: px(0),
        // Fixed, so that where the box stands never changes how its words wrap.
        width: px(style.tooltip_width),
        max_width: percent(100),
        flex_direction: FlexDirection::Column,
        row_gap: px(size / 4.0),
        padding: UiRect::all(px(size / 2.0)),
        border: UiRect::all(px(style.panel_border_width)),
        border_radius: style.raised.radius.map_or_else(default, BorderRadius::all),
        ..default()
    }
}

fn line_node(words: Option<&str>) -> Node {
    Node {
        display: if words.is_some() {
            Display::Flex
        } else {
            Display::None
        },
        ..default()
    }
}

/// A box saying `words`, unseen until it is placed. `home` puts it in its
/// layer: under a parent, or a root of its own.
pub(super) fn spawn_box(
    commands: &mut Commands,
    style: &ScreenStyle,
    words: &Words,
    home: impl Bundle,
) -> ShownBox {
    let paint = Paint { style, alpha: 0.0 };
    let frame = commands
        .spawn((
            TooltipBox,
            frame_node(style),
            paint.background(),
            paint.border(),
            Visibility::Hidden,
            Pickable::IGNORE,
            home,
        ))
        .id();
    let mut line = |words: Option<&str>| {
        commands
            .spawn((
                TooltipLine,
                line_node(words),
                Text::new(words.unwrap_or_default()),
                paint.font(),
                paint.text(),
                Pickable::IGNORE,
                ChildOf(frame),
            ))
            .id()
    };
    ShownBox {
        frame,
        about: line(Some(&words.about)),
        detail: line(words.detail.as_deref()),
        visible_for: None,
    }
}

/// The box's node at its spot, or `None` while it has no size to place.
fn placed(style: &ScreenStyle, computed: &ComputedNode, spot: &Spot) -> Option<Node> {
    let size = computed.size() * computed.inverse_scale_factor;
    if size == Vec2::ZERO {
        return None;
    }
    let (x, y) = place(spot.anchor, size.into(), spot.keep_clear, spot.window);
    let mut node = frame_node(style);
    node.left = px(x);
    // A box above the value is held by its foot, so new words grow it upward.
    if y + size.y <= spot.keep_clear.top {
        node.top = Val::Auto;
        node.bottom = px(spot.window.1 - y - size.y);
    } else {
        node.top = px(y);
    }
    Some(node)
}

/// How far a box `visible_for` this long has faded in over `fade`.
fn faded_in(visible_for: Option<Duration>, fade: Duration) -> f32 {
    if fade.is_zero() {
        return 1.0;
    }
    let since = visible_for.unwrap_or_default();
    (since.as_secs_f32() / fade.as_secs_f32()).min(1.0)
}

impl Boxes<'_, '_> {
    /// Whether the box is still there: whoever despawns it, it is gone.
    pub(super) fn stands(&self, shown: &ShownBox) -> bool {
        self.frames.contains(shown.frame)
    }

    /// One frame of an open box: it stands at `spot` and says `words`.
    pub(super) fn present(
        &mut self,
        shown: &mut ShownBox,
        words: &Words,
        spot: &Spot,
        style: &ScreenStyle,
        fade: Fade,
    ) {
        self.show_at(shown, style, spot, fade.step);
        let paint = Paint {
            style,
            alpha: faded_in(shown.visible_for, fade.length),
        };
        self.paint(shown, words, &paint);
    }

    /// Moves the box to its spot and shows it; `step` is the frame's time.
    fn show_at(&mut self, shown: &mut ShownBox, style: &ScreenStyle, spot: &Spot, step: Duration) {
        let Ok((mut node, _, _, mut visibility, computed)) = self.frames.get_mut(shown.frame)
        else {
            return;
        };
        let Some(wanted) = placed(style, computed, spot) else {
            return;
        };
        node.set_if_neq(wanted);
        visibility.set_if_neq(Visibility::Inherited);
        shown.visible_for = Some(shown.visible_for.map_or(Duration::ZERO, |it| it + step));
    }

    fn paint(&mut self, shown: &ShownBox, words: &Words, paint: &Paint) {
        if let Ok((_, mut background, mut border, ..)) = self.frames.get_mut(shown.frame) {
            background.set_if_neq(paint.background());
            border.set_if_neq(paint.border());
        }
        let lines = [
            (shown.about, Some(words.about.as_str())),
            (shown.detail, words.detail.as_deref()),
        ];
        for (entity, words) in lines {
            let Ok((mut node, mut text, mut font, mut color)) = self.lines.get_mut(entity) else {
                continue;
            };
            node.set_if_neq(line_node(words));
            text.set_if_neq(Text::new(words.unwrap_or_default()));
            font.set_if_neq(paint.font());
            color.set_if_neq(paint.text());
        }
    }
}
