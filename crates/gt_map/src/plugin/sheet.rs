//! The game's own nodes on the full map: layers that grow and move with the
//! sheet, and nodes held at world points.

use bevy::prelude::*;

use super::MapConfig;

/// A node over the whole of the full map's sheet, which grows and moves with the
/// view; the crate spawns one of each at `Startup`. Put your nodes under one:
/// later children draw on top, and both draw under the dots and the camera's
/// outline.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetLayer {
    /// Under the fog of war.
    UnderFog,
    /// Over the fog of war.
    OverFog,
}

/// The world point (x, z) a node is held at: its `left` and `top` become that
/// point's share of the parent, which must cover the sheet (a [`SheetLayer`]).
/// Give the node `PositionType::Absolute`; its size, margins and `UiTransform`
/// stay yours, so it keeps its pixel size at any zoom.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MapAnchor(pub Vec2);

/// Moves the nodes whose anchor has changed.
pub(super) fn place_anchors(
    config: Res<MapConfig>,
    mut anchored: Query<(&MapAnchor, &mut Node), Changed<MapAnchor>>,
) {
    for (anchor, mut node) in &mut anchored {
        let share = config.0.area.to_share(anchor.0.to_array());
        let [left, top] = share.map(|share| Val::Percent(share * 100.0));
        if node.left != left {
            node.left = left;
        }
        if node.top != top {
            node.top = top;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::picking::Pickable;

    use super::super::layers::{Sheet, fill_parent};
    use super::super::{MapPlugin, Minimap, headless};
    use super::*;
    use crate::area::MapArea;

    /// A 256 m map, one update in.
    fn app(turned: bool) -> App {
        let area = MapArea {
            turned,
            ..MapArea::centred(256.0)
        };
        let mut app = headless(MapPlugin::new(area));
        app.update();
        app
    }

    fn layer(app: &mut App, wanted: SheetLayer) -> Entity {
        let mut layers = app.world_mut().query::<(Entity, &SheetLayer)>();
        let mut found = layers
            .iter(app.world())
            .filter(|(_, layer)| **layer == wanted);
        found.next().unwrap().0
    }

    fn anchored(app: &mut App, at: Vec2, node: Node) -> Entity {
        let parent = layer(app, SheetLayer::OverFog);
        let entity = app
            .world_mut()
            .spawn((MapAnchor(at), node, ChildOf(parent)))
            .id();
        app.update();
        entity
    }

    fn place(app: &App, entity: Entity) -> (Val, Val) {
        let node = app.world().get::<Node>(entity).unwrap();
        (node.left, node.top)
    }

    fn percent(left: f32, top: f32) -> (Val, Val) {
        (Val::Percent(left), Val::Percent(top))
    }

    #[test]
    fn the_full_sheet_holds_layers_under_and_over_the_fog() {
        let mut app = app(false);
        app.world_mut().spawn((Minimap, Node::default()));
        app.update();
        let under = layer(&mut app, SheetLayer::UnderFog);
        let over = layer(&mut app, SheetLayer::OverFog);
        let mut sheets = app.world_mut().query_filtered::<&Children, With<Sheet>>();
        let sheet = sheets.single(app.world()).unwrap();
        assert_eq!(sheet.to_vec(), [under, over]);
        for layer in [under, over] {
            assert_eq!(app.world().get::<Node>(layer), Some(&fill_parent()));
            assert_eq!(app.world().get::<Pickable>(layer), Some(&Pickable::IGNORE));
        }
        // Only the full map's: the minimap has none.
        let mut layers = app.world_mut().query::<&SheetLayer>();
        assert_eq!(layers.iter(app.world()).count(), 2);
    }

    #[test]
    fn an_anchor_puts_its_node_at_the_world_point() {
        for (turned, expected) in [(false, percent(75.0, 25.0)), (true, percent(25.0, 75.0))] {
            let mut app = app(turned);
            let node = anchored(&mut app, Vec2::new(64.0, -64.0), Node::default());
            assert_eq!(place(&app, node), expected, "turned: {turned}");
            app.world_mut().get_mut::<MapAnchor>(node).unwrap().0 = Vec2::ZERO;
            app.update();
            assert_eq!(place(&app, node), percent(50.0, 50.0));
        }
    }

    #[test]
    fn an_unchanged_anchor_leaves_its_node_alone() {
        #[derive(Resource, Default)]
        struct Writes(usize);
        let mut app = app(false);
        let node = anchored(&mut app, Vec2::ZERO, Node::default());
        app.init_resource::<Writes>().add_systems(
            Last,
            move |nodes: Query<Ref<Node>>, mut changed: ResMut<Writes>| {
                changed.0 += usize::from(nodes.get(node).unwrap().is_changed());
            },
        );
        // A new system sees everything as changed once.
        app.update();
        let seen = app.world().resource::<Writes>().0;
        // The anchor written again, with the same point.
        app.world_mut().get_mut::<MapAnchor>(node).unwrap().0 = Vec2::ZERO;
        app.update();
        app.update();
        assert_eq!(app.world().resource::<Writes>().0, seen);
    }

    #[test]
    fn an_anchor_keeps_the_nodes_own_size_and_margins() {
        let mut app = app(false);
        let own = Node {
            position_type: PositionType::Absolute,
            width: Val::Px(12.0),
            height: Val::Px(12.0),
            margin: UiRect::all(Val::Px(-6.0)),
            ..default()
        };
        let node = anchored(&mut app, Vec2::ZERO, own.clone());
        let expected = Node {
            left: Val::Percent(50.0),
            top: Val::Percent(50.0),
            ..own
        };
        assert_eq!(app.world().get::<Node>(node), Some(&expected));
    }
}
