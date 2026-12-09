//! The blast's kit and its three systems: set off, give off wisps, burn.

use std::sync::Arc;

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;

use super::Blast;
use super::particle::{Particle, Smoulder, particles};
use crate::blast::{BlastLook, LONGEST, Mote, STAGES, flash_strength, stage_at};

/// The height the sparks and shards meet, at world (x, z).
#[derive(Resource, Clone)]
pub(crate) struct Ground(pub Arc<dyn Fn([f32; 2]) -> f32 + Send + Sync>);

#[derive(Resource, Clone)]
pub(crate) struct Look(pub BlastLook);

/// The meshes and materials every blast shares.
#[derive(Resource)]
pub(crate) struct BlastKit {
    puff: Handle<Mesh>,
    shard: Handle<Mesh>,
    fire: [Handle<StandardMaterial>; STAGES],
    smoke: [Handle<StandardMaterial>; STAGES],
    spark: Handle<StandardMaterial>,
    metal: Handle<StandardMaterial>,
}

/// The root of one blast or wisp; it despawns itself once its smoke is gone.
#[derive(Component)]
pub struct BlastRoot {
    age: f32,
}

/// The flash at a blast's heart.
#[derive(Component)]
pub(crate) struct Flash {
    age: f32,
}

/// Builds the kit, unless the app has no mesh or material assets (a headless test): then
/// there is no kit and blasts are drained.
pub(crate) fn prepare_blast_kit(
    mut commands: Commands,
    look: Res<Look>,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
) {
    let (Some(mut meshes), Some(mut materials)) = (meshes, materials) else {
        return;
    };
    let look = &look.0;
    let mut glow = |glow: crate::blast::Glow| {
        let [r, g, b] = glow.colour;
        materials.add(StandardMaterial {
            // Lit but black and matte, so only the glow adds to what is behind
            // (an unlit material would show its black base color alone).
            base_color: Color::BLACK,
            emissive: LinearRgba::rgb(r, g, b) * glow.strength,
            perceptual_roughness: 1.0,
            reflectance: 0.0,
            alpha_mode: AlphaMode::Add,
            fog_enabled: false,
            ..default()
        })
    };
    let fire = look.fire.map(&mut glow);
    let spark = glow(look.spark);
    let smoke = look.smoke.map(|haze| {
        materials.add(StandardMaterial {
            base_color: Color::srgba(haze.grey, haze.grey, haze.grey * 0.95, haze.alpha),
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 1.0,
            reflectance: 0.0,
            ..default()
        })
    });
    let shard = &look.shard;
    let [base_r, base_g, base_b] = shard.colour;
    let [glow_r, glow_g, glow_b] = shard.glow.colour;
    let metal = materials.add(StandardMaterial {
        base_color: Color::srgb(base_r, base_g, base_b),
        emissive: LinearRgba::rgb(glow_r, glow_g, glow_b) * shard.glow.strength,
        metallic: shard.metallic,
        perceptual_roughness: shard.roughness,
        ..default()
    });
    commands.insert_resource(BlastKit {
        puff: meshes.add(Sphere::new(1.0).mesh().ico(2).expect("a low ico sphere")),
        shard: meshes.add(Cuboid::new(1.0, 0.35, 0.6)),
        fire,
        smoke,
        spark,
        metal,
    });
}

/// Lets each smouldering wreck give off its next wisp when it is due.
pub(crate) fn give_off_wisps(
    mut commands: Commands,
    time: Res<Time>,
    kit: Option<Res<BlastKit>>,
    mut wrecks: Query<(&mut Smoulder, &GlobalTransform, &InheritedVisibility)>,
) {
    let Some(kit) = kit else {
        return;
    };
    let dt = time.delta_secs();
    for (mut smoulder, pose, visible) in &mut wrecks {
        smoulder.wait -= dt;
        if smoulder.wait > 0.0 {
            continue;
        }
        let (scale, _, at) = pose.to_scale_rotation_translation();
        if visible.get() {
            let at = at + Vec3::Y * scale.y * 0.3;
            set_off(&mut commands, &kit, at, smoulder.wisp(scale.y), None);
        }
        smoulder.wisps += 1;
        smoulder.wait = smoulder.next_wait();
    }
}

/// Sets off each blast sent: its flash and every part, hidden until it shows.
pub(crate) fn set_off_blasts(
    mut commands: Commands,
    look: Res<Look>,
    kit: Option<Res<BlastKit>>,
    mut blasts: MessageReader<Blast>,
    mut count: Local<u32>,
) {
    let Some(kit) = kit else {
        blasts.clear();
        return;
    };
    let flash_look = &look.0.flash;
    for blast in blasts.read() {
        *count = count.wrapping_add(1);
        let [r, g, b] = flash_look.colour;
        let flash = (
            Flash { age: 0.0 },
            PointLight {
                color: Color::srgb(r, g, b),
                intensity: flash_look.peak,
                range: flash_look.range,
                shadow_maps_enabled: false,
                ..default()
            },
        );
        set_off(
            &mut commands,
            &kit,
            blast.at,
            particles(*count, blast.size),
            Some(flash),
        );
    }
}

/// Spawns `parts` around `at` under one root cleared once its smoke is
/// gone, with `flash` at its heart if given.
fn set_off(
    commands: &mut Commands,
    kit: &BlastKit,
    at: Vec3,
    parts: Vec<(Particle, Vec3)>,
    flash: Option<(Flash, PointLight)>,
) {
    let root = commands
        .spawn((
            Name::new("Blast"),
            BlastRoot { age: 0.0 },
            Transform::IDENTITY,
            Visibility::default(),
        ))
        .id();
    if let Some(flash) = flash {
        commands.spawn((ChildOf(root), flash, Transform::from_translation(at)));
    }
    for (particle, offset) in parts {
        let (mesh, material) = match particle.mote {
            Mote::Fire => (&kit.puff, &kit.fire[0]),
            Mote::Smoke => (&kit.puff, &kit.smoke[0]),
            Mote::Spark => (&kit.puff, &kit.spark),
            Mote::Debris => (&kit.shard, &kit.metal),
        };
        commands.spawn((
            ChildOf(root),
            particle,
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(at + offset).with_scale(Vec3::ZERO),
            Visibility::Hidden,
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
}

/// Moves every blast's parts on, fades its flash, and clears it once its smoke is gone.
#[expect(
    clippy::too_many_arguments,
    reason = "a system's parameters: the clock, the game's ground and the look, and four queries"
)]
pub(crate) fn burn_blasts(
    mut commands: Commands,
    time: Res<Time>,
    ground: Res<Ground>,
    look: Res<Look>,
    kit: Option<Res<BlastKit>>,
    mut roots: Query<(Entity, &mut BlastRoot)>,
    mut flashes: Query<(&mut Flash, &mut PointLight)>,
    mut particles: Query<(
        &mut Particle,
        &mut Transform,
        &mut Visibility,
        &mut MeshMaterial3d<StandardMaterial>,
    )>,
) {
    let dt = time.delta_secs();
    let Some(kit) = kit else {
        return;
    };
    if dt <= 0.0 {
        return;
    }
    for (entity, mut root) in &mut roots {
        root.age += dt;
        if root.age >= LONGEST {
            commands.entity(entity).despawn();
        }
    }
    for (mut flash, mut light) in &mut flashes {
        flash.age += dt;
        light.intensity = flash_strength(look.0.flash.peak, look.0.flash.fade, flash.age);
    }
    for (mut particle, mut pose, mut visibility, mut material) in &mut particles {
        let ground = (ground.0)(pose.translation.xz().to_array());
        particle.advance(&mut pose, dt, ground);
        let Some(progress) = particle.progress() else {
            continue;
        };
        let shown = progress < 1.0;
        visibility.set_if_neq(if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        let stages = match particle.mote {
            Mote::Fire => &kit.fire[..],
            Mote::Smoke => &kit.smoke[..],
            _ => continue,
        };
        let stage = stage_at(progress, stages.len());
        if stage != particle.stage {
            particle.stage = stage;
            material.0 = stages[stage].clone();
        }
    }
}

/// Despawns every blast and wisp now: add it where your game tears its world down.
pub fn clear_blasts(mut commands: Commands, roots: Query<Entity, With<BlastRoot>>) {
    for root in &roots {
        commands.entity(root).despawn();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::Duration;

    use bevy::ecs::schedule::ScheduleLabel;

    use super::*;
    use crate::blast::{DEBRIS, FIRE, FlashLook, SMOKE, SPARKS};
    use crate::plugin::VfxPlugin;

    /// An app with the plugin on a ground of `ground`, and the assets it builds its kit from.
    fn app_on(ground: impl Fn([f32; 2]) -> f32 + Send + Sync + 'static) -> App {
        let mut app = App::new();
        app.insert_resource(Time::<()>::default())
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_plugins(VfxPlugin::new(ground));
        app
    }

    fn step(app: &mut App, seconds: f32) {
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(seconds));
        app.update();
    }

    #[test]
    fn a_blast_sets_off_fades_its_flash_and_clears_away() {
        let mut app = app_on(|_| 0.0);
        app.update();
        let at = Vec3::new(600.0, 30.0, 0.0);
        app.world_mut().write_message(Blast { at, size: 2.3 });
        step(&mut app, 0.05);
        let world = app.world_mut();
        let parts = world.query::<&Particle>().iter(world).count() as u32;
        assert_eq!(parts, FIRE + SPARKS + DEBRIS + SMOKE);
        let bright = world
            .query::<&PointLight>()
            .single(world)
            .expect("flash")
            .intensity;
        for _ in 0..20 {
            step(&mut app, 0.05);
        }
        let world = app.world_mut();
        let dim = world
            .query::<&PointLight>()
            .single(world)
            .expect("flash")
            .intensity;
        assert!(
            bright > BlastLook::default().flash.peak * 0.5 && dim == 0.0,
            "{bright} then {dim}"
        );
        for _ in 0..(LONGEST / 0.25) as usize + 2 {
            step(&mut app, 0.25);
        }
        let world = app.world_mut();
        assert_eq!(world.query::<&BlastRoot>().iter(world).count(), 0);
    }

    #[test]
    fn debris_rests_on_the_games_ground() {
        let ground = |[x, _]: [f32; 2]| 5.0 + 0.01 * x;
        let mut app = app_on(ground);
        app.update();
        app.world_mut().write_message(Blast {
            at: Vec3::new(0.0, 6.0, 0.0),
            size: 2.0,
        });
        // Every part samples the ground where it was before it moved, so a piece sliding uphill
        // may sit a hair under the ground at its new place: at most a step's slope.
        let slack = 0.005;
        // Fewer steps than the root's life: after it the pieces are gone.
        for _ in 0..540 {
            step(&mut app, 1.0 / 60.0);
            let world = app.world_mut();
            let mut debris = 0;
            for (particle, pose) in world.query::<(&Particle, &Transform)>().iter(world) {
                if particle.mote() == Mote::Debris {
                    debris += 1;
                    let at = pose.translation;
                    assert!(at.y >= ground([at.x, at.z]) - slack, "{at}");
                }
            }
            assert_eq!(debris, DEBRIS);
        }
        let world = app.world_mut();
        for (particle, pose) in world.query::<(&Particle, &Transform)>().iter(world) {
            if particle.mote() == Mote::Debris {
                let at = pose.translation;
                assert!((at.y - ground([at.x, at.z])).abs() < 0.05, "{at}");
            }
        }
    }

    #[test]
    fn without_assets_blasts_are_drained_and_nothing_spawns() {
        let mut app = App::new();
        app.insert_resource(Time::<()>::default())
            .add_plugins(VfxPlugin::new(|_| 0.0));
        app.update();
        app.world_mut().write_message(Blast {
            at: Vec3::ZERO,
            size: 2.0,
        });
        for _ in 0..3 {
            step(&mut app, 0.05);
        }
        let world = app.world_mut();
        assert_eq!(world.query::<&BlastRoot>().iter(world).count(), 0);
        assert_eq!(world.query::<&Particle>().iter(world).count(), 0);
    }

    #[test]
    fn a_paused_frame_moves_nothing() {
        let mut app = app_on(|_| 0.0);
        app.update();
        app.world_mut().write_message(Blast {
            at: Vec3::new(0.0, 3.0, 0.0),
            size: 2.0,
        });
        for _ in 0..10 {
            step(&mut app, 1.0 / 60.0);
        }
        let snapshot = |app: &mut App| {
            let world = app.world_mut();
            let parts: Vec<(Transform, Visibility)> = world
                .query::<(&Transform, &Visibility, &Particle)>()
                .iter(world)
                .map(|(pose, visibility, _)| (*pose, *visibility))
                .collect();
            let flash = world
                .query::<&PointLight>()
                .single(world)
                .expect("flash")
                .intensity;
            (parts, flash)
        };
        let before = snapshot(&mut app);
        assert!(!before.0.is_empty());
        step(&mut app, 0.0);
        assert_eq!(snapshot(&mut app), before);
    }

    #[test]
    fn a_smoulder_gives_off_wisps_only_where_it_is_seen() {
        let mut app = app_on(|_| 0.0);
        app.update();
        let wreck = |x: f32, visibility| {
            (
                Smoulder::new(7),
                GlobalTransform::from(Transform {
                    translation: Vec3::new(x, 0.0, 0.0),
                    scale: Vec3::splat(2.3),
                    ..default()
                }),
                visibility,
            )
        };
        app.world_mut()
            .spawn(wreck(100.0, InheritedVisibility::VISIBLE));
        app.world_mut()
            .spawn(wreck(-100.0, InheritedVisibility::HIDDEN));
        // Each root's parts where they were when it first showed.
        let mut seen: HashMap<Entity, Vec<Vec3>> = HashMap::new();
        for _ in 0..(40 * 30) {
            step(&mut app, 1.0 / 30.0);
            let world = app.world_mut();
            let mut now: HashMap<Entity, Vec<Vec3>> = HashMap::new();
            for (parent, pose) in world.query::<(&ChildOf, &Transform)>().iter(world) {
                now.entry(parent.parent())
                    .or_default()
                    .push(pose.translation);
            }
            for (root, parts) in now {
                seen.entry(root).or_insert(parts);
            }
        }
        assert!(seen.len() >= 2, "{} wisps", seen.len());
        for parts in seen.values() {
            assert_eq!(parts.len(), 4);
            for at in parts {
                assert!((at.x - 100.0).abs() < 1.0 && at.z.abs() < 1.0, "{at}");
                // Born 0.3 of the wreck's height (scale 2.3) up, and a frame's motion at most.
                assert!((at.y - 0.3 * 2.3).abs() < 0.25, "{at}");
            }
        }
    }

    #[test]
    fn clear_blasts_takes_every_blast_away() {
        #[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
        struct Clear;

        let mut app = app_on(|_| 0.0);
        app.update();
        for x in [0.0, 10.0] {
            app.world_mut().write_message(Blast {
                at: Vec3::new(x, 1.0, 0.0),
                size: 2.0,
            });
        }
        step(&mut app, 0.05);
        let world = app.world_mut();
        assert_eq!(world.query::<&BlastRoot>().iter(world).count(), 2);
        app.add_systems(Clear, clear_blasts);
        app.world_mut().run_schedule(Clear);
        let world = app.world_mut();
        assert_eq!(world.query::<&BlastRoot>().iter(world).count(), 0);
        assert_eq!(world.query::<&Particle>().iter(world).count(), 0);
        assert_eq!(world.query::<&PointLight>().iter(world).count(), 0);
    }

    #[test]
    #[should_panic(expected = "VfxPlugin.look")]
    fn a_bad_look_is_refused() {
        let stock = BlastLook::default();
        let plugin = VfxPlugin {
            look: BlastLook {
                flash: FlashLook {
                    fade: 0.0,
                    ..stock.flash
                },
                ..stock
            },
            ..VfxPlugin::new(|_| 0.0)
        };
        App::new().add_plugins(plugin);
    }

    #[test]
    fn a_blast_sets_off_in_the_frame_it_is_sent() {
        let mut app = app_on(|_| 0.0);
        app.add_systems(
            Update,
            |mut blasts: MessageWriter<Blast>, mut sent: Local<bool>| {
                if !*sent {
                    *sent = true;
                    blasts.write(Blast {
                        at: Vec3::ZERO,
                        size: 2.0,
                    });
                }
            },
        );
        step(&mut app, 0.05);
        let world = app.world_mut();
        assert_eq!(
            world.query::<&Particle>().iter(world).count() as u32,
            FIRE + SPARKS + DEBRIS + SMOKE
        );
        let intensity = world
            .query::<&PointLight>()
            .single(world)
            .expect("flash")
            .intensity;
        assert!(intensity < BlastLook::default().flash.peak, "{intensity}");
    }
}
