//! The images of the map's layers, and the panels that show them.

use bevy::asset::RenderAssetUsages;
use bevy::ecs::entity::EntityHashSet;
use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use bevy::ui::widget::NodeImageMode;
use wgpu_types::{Extent3d, TextureDimension, TextureFormat};

use super::fog::MapFogLayer;
use super::marks::{MapInkLayer, MapPinLayer};
use super::sheet::SheetLayer;
use super::{MapConfig, MapHit, MapPlugin};
use crate::pointer::MapPanel;

/// Put on a UI node of the game's to show the minimap in it. The node is the
/// game's to place and size; one that is not square stretches the map.
#[derive(Component, Default)]
pub struct Minimap;

/// The dot and outline images of both views, and the background they share.
#[derive(Resource)]
pub(crate) struct MapImages {
    pub mini_dots: Handle<Image>,
    pub mini_outline: Handle<Image>,
    pub full_dots: Handle<Image>,
    pub full_outline: Handle<Image>,
    /// `None` until the game has sent one.
    pub background: Option<Handle<Image>>,
}

/// The node that holds the layers of one view, and what picking hits.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Panel(pub MapPanel);

/// The layers of a panel, drawn in this order.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    Background,
    Dots,
    Outline,
}

/// The full map's background, which grows and moves with its view.
#[derive(Component)]
pub(crate) struct Sheet;

/// A square image as the map keeps them, from its RGBA bytes.
pub(super) fn layer_image(pixels: u32, data: Vec<u8>) -> Image {
    let size = Extent3d {
        width: pixels,
        height: pixels,
        depth_or_array_layers: 1,
    };
    // The default usages keep the pixels in the main world, to paint them again.
    Image::new(
        size,
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

pub(super) fn create_images(
    mut commands: Commands,
    config: Res<MapConfig>,
    mut images: ResMut<Assets<Image>>,
) {
    let mut transparent = |pixels: u32| {
        let bytes = (pixels * pixels * 4) as usize;
        images.add(layer_image(pixels, vec![0; bytes]))
    };
    let (mini, full) = (config.0.minimap.pixels, config.0.full_map.pixels);
    commands.insert_resource(MapImages {
        mini_dots: transparent(mini),
        mini_outline: transparent(mini),
        full_dots: transparent(full),
        full_outline: transparent(full),
        background: None,
    });
}

/// A node over all of its parent.
pub(super) fn fill_parent() -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::ZERO,
        top: Val::ZERO,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..default()
    }
}

/// Spawns a view's panel and its three layers under `parent`.
pub(crate) fn spawn_panel(
    parent: &mut ChildSpawnerCommands,
    panel: MapPanel,
    images: &MapImages,
    config: &MapPlugin,
) -> Entity {
    let background = match &images.background {
        Some(image) => ImageNode::new(image.clone()),
        None => ImageNode::solid_color(config.style.empty),
    };
    let (dots, outline) = match panel {
        MapPanel::Minimap => (&images.mini_dots, &images.mini_outline),
        MapPanel::Full => (&images.full_dots, &images.full_outline),
    };
    let layers = [
        (Layer::Background, background),
        (Layer::Dots, ImageNode::new(dots.clone())),
        (Layer::Outline, ImageNode::new(outline.clone())),
    ];
    // The full map's sheet outgrows its panel when zoomed.
    let node = Node {
        overflow: Overflow::clip(),
        ..fill_parent()
    };
    parent
        .spawn((node, Panel(panel)))
        .with_children(|children| {
            for (layer, image) in layers {
                let image = image.with_mode(NodeImageMode::Stretch);
                // The layers let the pointer through to the panel.
                let mut child = children.spawn((fill_parent(), layer, image, Pickable::IGNORE));
                if (panel, layer) == (MapPanel::Full, Layer::Background) {
                    child.insert(Sheet).with_children(|sheet| {
                        let layer = |layer| (fill_parent(), layer, Pickable::IGNORE);
                        sheet.spawn(layer(SheetLayer::UnderFog));
                        if config.fog.is_some() {
                            sheet.spawn((fill_parent(), MapFogLayer, Pickable::IGNORE));
                        }
                        if config.marks.is_some() {
                            sheet.spawn((fill_parent(), MapInkLayer, Pickable::IGNORE));
                        }
                        sheet.spawn(layer(SheetLayer::OverFog));
                        if config.marks.is_some() {
                            sheet.spawn((fill_parent(), MapPinLayer, Pickable::IGNORE));
                        }
                    });
                }
            }
        })
        .id()
}

/// Keep the generated panel for as long as its parent has `Minimap`.
pub(super) fn add_minimap_panels(
    mut commands: Commands,
    added: Query<(Entity, Option<&Children>), Added<Minimap>>,
    minimaps: Query<(), With<Minimap>>,
    panels: Query<(Entity, &Panel, &ChildOf)>,
    images: Res<MapImages>,
    config: Res<MapConfig>,
) {
    for (entity, panel, parent) in &panels {
        if panel.0 == MapPanel::Minimap && !minimaps.contains(parent.parent()) {
            commands.entity(entity).despawn();
        }
    }
    for (minimap, children) in &added {
        // Removing and reinserting the marker in one frame keeps its panel.
        if children.is_some_and(|children| {
            children.iter().any(|child| {
                panels
                    .get(child)
                    .is_ok_and(|(_, panel, _)| panel.0 == MapPanel::Minimap)
            })
        }) {
            continue;
        }
        let mut node = commands.entity(minimap);
        if config.0.hit == MapHit::Bounds {
            node.insert_if_new(RelativeCursorPosition::default());
        }
        node.with_children(|parent| {
            spawn_panel(parent, MapPanel::Minimap, &images, &config.0);
        });
    }
}

/// Warns once for each minimap whose node, once laid out, is not square.
pub(super) fn warn_stretched_minimaps(
    minimaps: Query<(Entity, &ComputedNode), With<Minimap>>,
    mut warned: Local<EntityHashSet>,
) {
    for (minimap, node) in &minimaps {
        let size = node.size();
        // Physical pixels: rounding may leave a square node one apart.
        if size.min_element() > 0.0 && (size.x - size.y).abs() > 1.0 && warned.insert(minimap) {
            warn!(
                "Map: the Minimap node is {} x {}, not square: the map is stretched",
                size.x, size.y
            );
        }
    }
}
