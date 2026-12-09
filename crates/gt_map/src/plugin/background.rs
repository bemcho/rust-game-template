//! The background: the game's image, or one painted off-thread from its colour
//! function.

use std::sync::Arc;
use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};

use super::MapConfig;
use super::layers::{Layer, MapImages, layer_image};
use crate::paint::paint_background;

/// What the map shows under its dots.
#[derive(Clone)]
pub enum MapBackground {
    /// The sRGB RGBA at a world point (x, z), painted off-thread.
    Colour(Arc<dyn Fn([f32; 2]) -> [u8; 4] + Send + Sync>),
    /// An image of the whole map, shown as it is: -Z at the top, +X to the
    /// right, or the other way round on both for a turned `MapArea`.
    Image(Handle<Image>),
}

/// Gives the map its background. A later one replaces an earlier one, even one
/// still being painted.
#[derive(Message, Clone)]
pub struct SetMapBackground(pub MapBackground);

/// The pixels of a painted background, and how long they took.
type Painted = (Vec<u8>, Duration);

pub(super) fn receive_background(
    mut messages: MessageReader<SetMapBackground>,
    config: Res<MapConfig>,
    mut map: ResMut<MapImages>,
    mut images: ResMut<Assets<Image>>,
    mut painting: Local<Option<Task<Painted>>>,
) {
    let (pixels, area) = (config.0.background_pixels, config.0.area);
    // Replacing the task drops the one in flight, so its result is never read.
    if let Some(SetMapBackground(latest)) = messages.read().last() {
        *painting = match latest {
            MapBackground::Image(image) => {
                map.background = Some(image.clone());
                None
            }
            MapBackground::Colour(colour) => {
                let colour = Arc::clone(colour);
                Some(AsyncComputeTaskPool::get().spawn(async move {
                    let start = Instant::now();
                    let data = paint_background(pixels, &area, &*colour);
                    (data, start.elapsed())
                }))
            }
        };
    }
    if let Some((data, took)) = painting.as_mut().and_then(check_ready) {
        *painting = None;
        map.background = Some(images.add(layer_image(pixels, data)));
        info!(
            "Map: background painted in {} ms ({pixels} x {pixels})",
            took.as_millis()
        );
    }
}

/// Puts the background on every panel that does not show it yet.
pub(super) fn show_background(map: Res<MapImages>, mut layers: Query<(&Layer, &mut ImageNode)>) {
    let Some(background) = &map.background else {
        return;
    };
    for (layer, mut node) in &mut layers {
        if *layer == Layer::Background && (node.image != *background || node.color != Color::WHITE)
        {
            node.image = background.clone();
            node.color = Color::WHITE;
        }
    }
}
