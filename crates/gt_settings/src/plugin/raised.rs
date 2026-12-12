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

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct RaisedNode {
    entity: Entity,
    node: &'static mut Node,
    shadow: Option<&'static BoxShadow>,
    fill: Option<&'static BackgroundGradient>,
    border: Option<&'static BorderGradient>,
}

impl RaisedNodeItem<'_, '_> {
    pub(super) fn paint(
        &mut self,
        commands: &mut Commands,
        raised: &Raised,
        flat_radius: BorderRadius,
    ) {
        let radius = raised.radius.map_or(flat_radius, BorderRadius::all);
        if self.node.border_radius != radius {
            self.node.border_radius = radius;
        }
        let border = self.node.border;
        let has_border = [border.top, border.right, border.bottom, border.left]
            .into_iter()
            .any(|side| matches!(side, Val::Px(px) if px >= 1.0));
        let fill = raised.fill.as_ref();
        let border = raised.border.as_ref().filter(|_| has_border);
        let mut entity = commands.entity(self.entity);
        if raised.shadows.is_empty() {
            if self.shadow.is_some() {
                entity.remove::<BoxShadow>();
            }
        } else if self.shadow.is_none_or(|shadow| shadow.0 != raised.shadows) {
            entity.insert(BoxShadow(raised.shadows.clone()));
        }
        if let Some(fill) = fill {
            if self
                .fill
                .is_none_or(|old| old.0.as_slice() != std::slice::from_ref(fill))
            {
                entity.insert(BackgroundGradient(vec![fill.clone()]));
            }
        } else if self.fill.is_some() {
            entity.remove::<BackgroundGradient>();
        }
        if let Some(border) = border {
            if self
                .border
                .is_none_or(|old| old.0.as_slice() != std::slice::from_ref(border))
            {
                entity.insert(BorderGradient(vec![border.clone()]));
            }
        } else if self.border.is_some() {
            entity.remove::<BorderGradient>();
        }
    }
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

pub(super) fn paint_outline(
    mut entity: EntityCommands,
    current: Option<&Outline>,
    next: Option<&Outline>,
) {
    if current == next {
        return;
    }
    if let Some(outline) = next {
        entity.insert(*outline);
    } else {
        entity.remove::<Outline>();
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
        fill: Option<Gradient>,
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
