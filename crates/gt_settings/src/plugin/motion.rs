use std::time::Duration;

use bevy::curve::CubicSegment;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

/// Real-time transitions for the template's UI. Zero durations disable motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub quick: Duration,
    pub standard: Duration,
    pub lift_px: f32,
    pub press_px: f32,
    pub rise_px: f32,
    pub scale_from: f32,
    pub ease: [Vec2; 2],
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            quick: Duration::ZERO,
            standard: Duration::ZERO,
            lift_px: 0.0,
            press_px: 0.0,
            rise_px: 0.0,
            scale_from: 1.0,
            ease: [Vec2::ZERO, Vec2::ONE],
        }
    }
}

impl Motion {
    pub(super) fn moves_widgets(self) -> bool {
        !self.quick.is_zero() && (self.lift_px != 0.0 || self.press_px != 0.0)
    }
}

#[derive(Component)]
pub(super) struct Tween {
    start: f32,
    end: f32,
    since: Duration,
    duration: Duration,
    ease: CubicSegment<Vec2>,
}

impl Tween {
    pub(super) fn sample(&self, now: Duration) -> (f32, bool) {
        let elapsed = now.saturating_sub(self.since);
        if elapsed >= self.duration {
            return (self.end, true);
        }
        let progress = elapsed.as_secs_f32() / self.duration.as_secs_f32();
        (
            self.start + (self.end - self.start) * self.ease.ease(progress),
            false,
        )
    }
}

#[derive(SystemParam)]
pub(super) struct MotionClock<'w> {
    time: Res<'w, Time<Real>>,
    reduce: Res<'w, super::ReduceMotion>,
}

impl MotionClock<'_> {
    pub(super) fn preference_changed(&self) -> bool {
        self.reduce.is_changed()
    }
    fn arm(&self, start: f32, end: f32, duration: Duration, ease: [Vec2; 2]) -> Tween {
        Tween {
            start,
            end,
            since: self.time.elapsed(),
            duration,
            ease: CubicSegment::new_bezier_easing(ease[0], ease[1]),
        }
    }

    pub(super) fn entrance(&self, motion: Motion) -> Option<Tween> {
        (!self.reduce.on() && !motion.standard.is_zero())
            .then(|| self.arm(0.0, 1.0, motion.standard, motion.ease))
    }

    pub(super) fn entrance_progress(&self, tween: &Tween) -> (f32, bool) {
        if self.reduce.on() {
            (1.0, true)
        } else {
            tween.sample(self.time.elapsed())
        }
    }

    pub(super) fn offset(
        &self,
        mut entity: EntityCommands,
        mut transform: Mut<UiTransform>,
        tween: Option<&Tween>,
        motion: Motion,
        target: f32,
        active: bool,
    ) {
        let current = match transform.translation.y {
            Val::Px(y) => y,
            _ => 0.0,
        };
        let target = if active && !motion.quick.is_zero() {
            target
        } else {
            0.0
        };
        let value = if !active || motion.quick.is_zero() || self.reduce.on() {
            if tween.is_some() {
                entity.remove::<Tween>();
            }
            target
        } else if tween.is_some_and(|tween| tween.end == target) {
            return;
        } else {
            let start = tween.map_or(current, |tween| tween.sample(self.time.elapsed()).0);
            if start != target {
                entity.insert(self.arm(start, target, motion.quick, motion.ease));
            } else if tween.is_some() {
                entity.remove::<Tween>();
            }
            start
        };
        if current != value {
            transform.translation.y = px(value);
        }
    }
}

pub(super) fn sample_lifts(
    mut visuals: Query<(Entity, &Tween, &mut UiTransform), With<super::raised::LiftVisual>>,
    time: Res<Time<Real>>,
    mut commands: Commands,
) {
    for (entity, tween, mut transform) in &mut visuals {
        let (y, done) = tween.sample(time.elapsed());
        if transform.translation.y != px(y) {
            transform.translation.y = px(y);
        }
        if done {
            commands.entity(entity).remove::<Tween>();
        }
    }
}
