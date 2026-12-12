use bevy::ecs::entity_disabling::Disabled;
use bevy::ecs::query::QueryData;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::ui::{Pressed, ShadowStyle};

/// Optional UI chrome. Shadow layers are listed back to front.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Raised {
    pub shadows: Vec<ShadowStyle>,
    pub fill: Option<Gradient>,
    pub border: Option<Gradient>,
    pub radius: Option<Val>,
}

/// Persistent material and ink for a selected Settings tab, row or action,
/// or for a dialog's selected row or answer.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionLook {
    pub raised: Raised,
    /// Flat fill underneath any gradient in `raised`.
    pub background: Color,
    pub text: Color,
}

#[derive(Component, Default)]
struct ChromeBase {
    shadow: Option<Option<BoxShadow>>,
    fill: Option<Option<BackgroundGradient>>,
    border: Option<Option<BorderGradient>>,
    radius: Option<BorderRadius>,
}

impl ChromeBase {
    fn is_empty(&self) -> bool {
        self.shadow.is_none()
            && self.fill.is_none()
            && self.border.is_none()
            && self.radius.is_none()
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct RaisedNode {
    entity: Entity,
    node: &'static mut Node,
    shadow: Option<&'static BoxShadow>,
    fill: Option<&'static BackgroundGradient>,
    border: Option<&'static BorderGradient>,
    base: Option<&'static mut ChromeBase>,
}

impl RaisedNodeItem<'_, '_> {
    pub(super) fn paint(&mut self, commands: &mut Commands, raised: &Raised) {
        if self.base.is_none() && *raised == Raised::default() {
            return;
        }
        let had_base = self.base.is_some();
        let mut new_base = ChromeBase::default();
        let base = self.base.as_deref_mut().unwrap_or(&mut new_base);
        let radius = if let Some(radius) = raised.radius {
            base.radius.get_or_insert(self.node.border_radius);
            Some(BorderRadius::all(radius))
        } else {
            base.radius.take()
        };
        if let Some(radius) = radius
            && self.node.border_radius != radius
        {
            self.node.border_radius = radius;
        }

        let border = self.node.border;
        let has_border = [border.top, border.right, border.bottom, border.left]
            .into_iter()
            .any(|side| matches!(side, Val::Px(px) if px >= 1.0));
        let mut entity = commands.entity(self.entity);
        paint_override(
            &mut entity,
            self.shadow,
            &mut base.shadow,
            (!raised.shadows.is_empty()).then(|| BoxShadow(raised.shadows.clone())),
        );
        paint_override(
            &mut entity,
            self.fill,
            &mut base.fill,
            raised
                .fill
                .as_ref()
                .map(|fill| BackgroundGradient(vec![fill.clone()])),
        );
        paint_override(
            &mut entity,
            self.border,
            &mut base.border,
            raised
                .border
                .as_ref()
                .filter(|_| has_border)
                .map(|border| BorderGradient(vec![border.clone()])),
        );
        if had_base && base.is_empty() {
            entity.remove::<ChromeBase>();
        } else if !had_base && !new_base.is_empty() {
            entity.insert(new_base);
        }
    }
}

fn paint_override<T: Component + Clone + PartialEq>(
    entity: &mut EntityCommands,
    current: Option<&T>,
    base: &mut Option<Option<T>>,
    next: Option<T>,
) {
    let value = if let Some(next) = next {
        base.get_or_insert_with(|| current.cloned());
        Some(next)
    } else if let Some(original) = base.take() {
        original
    } else {
        return;
    };
    if current != value.as_ref() {
        if let Some(value) = value {
            entity.insert(value);
        } else {
            entity.remove::<T>();
        }
    }
}

/// A decorative child holds the animated surface while its parent handles input.
#[derive(Component)]
#[require(Node, Pickable = Pickable::IGNORE)]
pub(super) struct LiftVisual;

pub(super) fn surface(
    hit: Entity,
    children: &Query<&Children>,
    visuals: &Query<(), With<LiftVisual>>,
) -> Entity {
    children
        .get(hit)
        .ok()
        .and_then(|children| children.iter().find(|child| visuals.contains(*child)))
        .unwrap_or(hit)
}

/// Preserve the hit node's size and placement. Its visual child lays out the
/// content and supplies the padding and border that contribute to natural size.
pub(super) fn lift_content(
    hit: &mut EntityCommands,
    mut layout: Node,
    chrome: impl Bundle,
    content: impl FnOnce(&mut ChildSpawnerCommands),
) {
    let visual = Node {
        flex_direction: layout.flex_direction,
        flex_wrap: layout.flex_wrap,
        justify_content: layout.justify_content,
        align_items: layout.align_items,
        align_content: layout.align_content,
        row_gap: layout.row_gap,
        column_gap: layout.column_gap,
        padding: std::mem::replace(&mut layout.padding, UiRect::ZERO),
        border: std::mem::replace(&mut layout.border, UiRect::ZERO),
        border_radius: std::mem::replace(&mut layout.border_radius, BorderRadius::ZERO),
        flex_grow: 1.0,
        align_self: AlignSelf::Stretch,
        ..default()
    };
    hit.insert(layout).with_children(|hit| {
        hit.spawn((LiftVisual, visual, chrome))
            .with_children(content);
    });
}

/// The pointer that owns the template's press. A release can be delivered to
/// a different node, so cleanup follows the pointer, not the current hit.
#[derive(Component)]
pub(super) struct HeldBy(pub PointerId);

type Holds<'w, 's> = Query<'w, 's, (Entity, &'static HeldBy), Allow<Disabled>>;

pub(super) fn observe_press_end(app: &mut App) {
    app.add_observer(
        |mut event: On<PointerRelease>, held: Holds, mut commands: Commands| {
            if held.contains(event.entity) {
                event.propagate(false);
            }
            if event.button == PointerButton::Primary {
                end_press(event.pointer.id, &held, &mut commands);
            }
        },
    )
    .add_observer(
        |mut event: On<PointerDragEnd>, held: Holds, mut commands: Commands| {
            if held.contains(event.entity) {
                event.propagate(false);
            }
            if event.button == PointerButton::Primary {
                end_press(event.pointer.id, &held, &mut commands);
            }
        },
    )
    .add_observer(
        |mut event: On<PointerCancel>, held: Holds, mut commands: Commands| {
            if held.contains(event.entity) {
                event.propagate(false);
            }
            end_press(event.pointer.id, &held, &mut commands);
        },
    );
}

fn end_press(pointer: PointerId, held: &Holds, commands: &mut Commands) {
    for (entity, owner) in held {
        if owner.0 == pointer {
            commands.entity(entity).remove::<(Pressed, HeldBy)>();
        }
    }
}

#[derive(Component, Default)]
pub(super) struct OutlineBase(Option<Outline>);

pub(super) fn paint_outline(
    mut entity: EntityCommands,
    current: Option<&Outline>,
    base: Option<&OutlineBase>,
    next: Option<&Outline>,
) {
    let mut original = base.map(|base| base.0);
    paint_override(&mut entity, current, &mut original, next.copied());
    match (base, original) {
        (None, Some(original)) => {
            entity.insert(OutlineBase(original));
        }
        (Some(_), None) => {
            entity.remove::<OutlineBase>();
        }
        _ => {}
    }
}
#[cfg(test)]
pub(super) mod tests {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::{backend::HitData, events::Pointer, pointer::Location, pointer::PointerId};
    use bevy::prelude::*;
    use bevy::ui::{ColorStop, ShadowStyle};

    use crate::Raised;

    #[derive(Debug, Default, PartialEq)]
    pub(crate) struct RaisedNodes {
        shadows: Vec<ShadowStyle>,
        pub(crate) fill: Option<Gradient>,
        border: Option<Gradient>,
        radius: BorderRadius,
    }

    pub(crate) fn raised_of(app: &App, entity: Entity) -> RaisedNodes {
        let world = app.world();
        RaisedNodes {
            shadows: world
                .get::<BoxShadow>(entity)
                .map_or_else(Vec::new, |s| s.0.clone()),
            fill: world
                .get::<BackgroundGradient>(entity)
                .and_then(|g| g.0.first().cloned()),
            border: world
                .get::<BorderGradient>(entity)
                .and_then(|g| g.0.first().cloned()),
            radius: world
                .get::<Node>(entity)
                .map_or(BorderRadius::ZERO, |n| n.border_radius),
        }
    }

    pub(crate) fn look_of(raised: &Raised) -> RaisedNodes {
        RaisedNodes {
            shadows: raised.shadows.clone(),
            fill: raised.fill.clone(),
            border: raised.border.clone(),
            radius: raised.radius.map_or(BorderRadius::ZERO, BorderRadius::all),
        }
    }

    pub(crate) fn raised_fixture(radius: f32) -> Raised {
        let shadow = |y, blur| ShadowStyle {
            color: Color::srgba(0.1, 0.2, 0.3, 0.4),
            x_offset: px(0),
            y_offset: px(y),
            blur_radius: px(blur),
            spread_radius: px(0),
        };
        let stop = ColorStop::percent;
        Raised {
            shadows: vec![shadow(17., 31.), shadow(3., 6.)],
            fill: Some(Gradient::Linear(LinearGradient::new(
                165_f32.to_radians(),
                vec![stop(Color::BLACK, 0.), stop(Color::WHITE, 70.)],
            ))),
            border: Some(Gradient::Linear(LinearGradient::to_bottom(vec![
                stop(Color::WHITE, 0.),
                stop(Color::BLACK, 64.),
                stop(Color::WHITE, 100.),
            ]))),
            radius: Some(px(radius)),
        }
    }

    pub(crate) fn lit_fixture() -> Raised {
        let mut raised = raised_fixture(4.);
        raised.fill = raised.border.clone();
        raised.shadows.pop();
        raised
    }

    pub(crate) fn pointer() -> Pointer {
        Pointer::new(
            PointerId::Mouse,
            Location {
                target: NormalizedRenderTarget::None {
                    width: 0,
                    height: 0,
                },
                position: Vec2::ZERO,
            },
        )
    }

    pub(crate) fn hit() -> HitData {
        HitData::new(Entity::PLACEHOLDER, 0.0, None, None)
    }

    pub(crate) fn press(app: &mut App, entity: Entity, button: PointerButton) {
        app.world_mut().trigger(PointerPress {
            entity,
            pointer: pointer(),
            button,
            hit: hit(),
            count: 1,
        });
        app.update();
    }

    pub(crate) fn release(app: &mut App, entity: Entity) {
        app.world_mut().trigger(PointerRelease {
            entity,
            pointer: pointer(),
            button: PointerButton::Primary,
            hit: hit(),
        });
        app.update();
    }

    pub(crate) fn cancel(app: &mut App, entity: Entity) {
        app.world_mut().trigger(PointerCancel {
            entity,
            pointer: pointer(),
            hit: hit(),
        });
        app.update();
    }

    pub(crate) fn drag_end(app: &mut App, entity: Entity) {
        app.world_mut().trigger(PointerDragEnd {
            entity,
            pointer: pointer(),
            button: PointerButton::Primary,
            distance: Vec2::ONE,
        });
        app.update();
    }
}
