//! The buildings: solids on the ground, the demo sites among them.

use bevy::prelude::*;
use gt_collision::{Shape, Solid, SolidIndex};
use gt_npc::Body;
use gt_terrain::{Heightfield, TerrainHeights};
use gt_vfx::Blast;

use crate::AppState;
use crate::npc::News;
use crate::npcs;
use crate::sites::{self, Site};

/// How tall a building's walls are, in metres.
pub(crate) const BUILDING_HEIGHT: f32 = 10.0;
/// How long a building placed during play is news to the townsfolk, seconds.
const NEWS_S: f32 = 20.0;
/// How far a building reaches into the ground, so that a slope shows no gap.
const SUNK: f32 = 1.0;

/// How big a razed building's blast is: a body half its height.
pub(crate) const BLAST_SIZE: f32 = 0.5 * BUILDING_HEIGHT;

/// A solid that the player can find under the pointer and raze.
#[derive(Component)]
pub(crate) struct Building;

/// The material of every building. Without it, as in headless tests, a building
/// has no mesh.
#[derive(Resource)]
pub(crate) struct BuildingLook(pub Handle<StandardMaterial>);

/// Inserted once the demo sites are spawned: how many there are.
#[derive(Resource)]
pub(crate) struct SitesBuilt(pub usize);

/// Builds the demo sites while loading, as soon as there is ground.
pub(crate) fn add_buildings(app: &mut App) {
    app.add_systems(
        Startup,
        make_look.run_if(resource_exists::<Assets<StandardMaterial>>),
    )
    .add_systems(
        Update,
        build_sites
            .run_if(in_state(AppState::Loading))
            .run_if(resource_exists::<TerrainHeights>)
            .run_if(not(resource_exists::<SitesBuilt>)),
    );
}

/// A building on `site`, standing on the ground at its middle.
pub(crate) fn spawn_building(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    look: Option<&BuildingLook>,
    heights: &Heightfield,
    site: Site,
) -> Entity {
    let [x, z] = site.at;
    let y = heights.height_at(site.at) + BUILDING_HEIGHT / 2.0 - SUNK;
    let transform = Transform::from_xyz(x, y, z).with_rotation(Quat::from_rotation_y(site.yaw));
    let mut building = commands.spawn((
        Building,
        Solid(Shape::Rect { half: site.half }),
        transform,
        // So that the solid index sees the pose in the next frame, not the origin.
        GlobalTransform::from(transform),
    ));
    if let Some(look) = look {
        let [half_x, half_z] = site.half;
        let shape = Cuboid::new(2.0 * half_x, BUILDING_HEIGHT, 2.0 * half_z);
        building.insert((Mesh3d(meshes.add(shape)), MeshMaterial3d(look.0.clone())));
    }
    building.id()
}

/// The blast of a building razed where `pose` has it: at its centre lowered to the ground, plus a
/// little under the body's middle.
pub(crate) fn blast_from(pose: &Transform) -> Blast {
    let ground = pose.translation.y - (BUILDING_HEIGHT / 2.0 - SUNK);
    Blast {
        at: Vec3::new(
            pose.translation.x,
            ground + 0.45 * BLAST_SIZE,
            pose.translation.z,
        ),
        size: BLAST_SIZE,
    }
}

/// The building whose footprint holds `point`, on (x, z).
pub(crate) fn building_at(
    point: Vec2,
    solids: &SolidIndex,
    buildings: &Query<&Transform, With<Building>>,
) -> Option<Entity> {
    solids
        .in_rect(point, point)
        // The index may still hold a building that is gone.
        .find(|(entity, footprint)| {
            footprint.distance(point.to_array()) <= 0.0 && buildings.contains(*entity)
        })
        .map(|(entity, _)| entity)
}

/// What a building placed during play is besides a solid: a disc the NPCs see,
/// as wide as its half-diagonal, and news for a while, so that the townsfolk
/// gather at it.
pub(crate) fn placed_building(commands: &mut Commands, building: Entity, site: Site) {
    commands.entity(building).insert((
        Body {
            radius: site.half[0].hypot(site.half[1]),
            tags: npcs::BUILDING,
        },
        News { left_s: NEWS_S },
    ));
}

fn make_look(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(BuildingLook(materials.add(Color::srgb(0.55, 0.55, 0.6))));
}

fn build_sites(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    look: Option<Res<BuildingLook>>,
    heights: Res<TerrainHeights>,
) {
    let mut built = 0;
    for site in sites::town().into_iter().chain(sites::compound()) {
        spawn_building(
            &mut commands,
            &mut meshes,
            look.as_deref(),
            &heights.0,
            site,
        );
        built += 1;
    }
    commands.insert_resource(SitesBuilt(built));
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;
    use gt_collision::{CollisionPlugin, CollisionStats};
    use gt_terrain::{Heightfield, Layout};

    use super::*;
    use crate::sites::TOWN_CENTRE;
    use crate::{AppState, land};

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            StatesPlugin,
            CollisionPlugin::new(),
        ))
        .init_resource::<Assets<Mesh>>()
        .init_state::<AppState>();
        add_buildings(&mut app);
        app
    }

    fn with_land(app: &mut App) {
        let heights = Heightfield::build(Layout::default(), &land::height);
        app.insert_resource(TerrainHeights(heights));
    }

    fn buildings(app: &mut App) -> usize {
        let world = app.world_mut();
        world.query::<&Building>().iter(world).count()
    }

    #[test]
    fn the_sites_are_built_once_the_heights_exist() {
        let mut app = app();
        app.update();
        assert_eq!(buildings(&mut app), 0);
        with_land(&mut app);
        app.update();
        assert_eq!(app.world().resource::<SitesBuilt>().0, 10);
        app.update();
        app.update();
        assert_eq!(app.world().resource::<CollisionStats>().solids, 10);

        // The street between the town's rows is free; a building lines it.
        let solids = app.world().resource::<SolidIndex>();
        let street = Vec2::from_array(TOWN_CENTRE);
        assert_eq!(solids.near(street, 0.5).count(), 0);
        let (found, _) = solids
            .near(street + Vec2::new(0.0, 13.0), 0.5)
            .next()
            .expect("a building south of the street");
        assert!(app.world().get::<Building>(found).is_some());

        app.update();
        assert_eq!(buildings(&mut app), 10);
    }

    /// What `building_at` answers for `point`.
    fn at(app: &mut App, point: Vec2) -> Option<Entity> {
        app.world_mut()
            .run_system_cached_with(
                |In(point): In<Vec2>,
                 solids: Res<SolidIndex>,
                 buildings: Query<&Transform, With<Building>>| {
                    building_at(point, &solids, &buildings)
                },
                point,
            )
            .expect("the system runs")
    }

    #[test]
    fn building_at_finds_only_a_building_under_the_point() {
        let mut app = app();
        let solid = |x: f32| {
            let transform = Transform::from_xyz(x, 0.0, 0.0);
            let shape = Shape::Rect { half: [5.0, 5.0] };
            (Solid(shape), transform, GlobalTransform::from(transform))
        };
        let building = app.world_mut().spawn((Building, solid(20.0))).id();
        app.world_mut().spawn(solid(-20.0));
        app.update();

        assert_eq!(at(&mut app, Vec2::new(22.0, 1.0)), Some(building));
        assert_eq!(at(&mut app, Vec2::new(-20.0, 0.0)), None);
        assert_eq!(at(&mut app, Vec2::new(40.0, 0.0)), None);
        // The index still holds the building until the collision systems run.
        app.world_mut().despawn(building);
        assert_eq!(at(&mut app, Vec2::new(20.0, 0.0)), None);
    }
}
