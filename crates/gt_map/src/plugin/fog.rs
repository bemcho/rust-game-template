//! The fog of war over the full map, painted from the game's [`MapSurvey`].

use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::ui::widget::NodeImageMode;

use super::full::FullMapOpen;
use super::layers::layer_image;
use super::{MapConfig, MapSurvey};
use crate::fog::{fog_side, paint_fog};

/// The fog's node on the full map's sheet, between the two `SheetLayer`s.
/// There when [`super::MapPlugin::fog`] is set.
#[derive(Component)]
pub struct MapFogLayer;

/// Paints the fog when the map has just opened or the survey has changed, only
/// while it is open. The image is made on first use, and again for a survey
/// whose cells need another size.
pub(super) fn paint_fog_layer(
    mut commands: Commands,
    config: Res<MapConfig>,
    open: Option<Res<FullMapOpen>>,
    survey: Option<Res<MapSurvey>>,
    layers: Query<(Entity, Option<&ImageNode>), With<MapFogLayer>>,
    mut images: ResMut<Assets<Image>>,
    mut side_painted: Local<Option<u32>>,
) {
    let (Some(style), Some(open), Some(survey), Ok((layer, shown))) =
        (config.0.fog, open, survey, layers.single())
    else {
        return;
    };
    let area = config.0.area;
    let side = fog_side(area.size, survey.cell());
    let paint = |data: &mut [u8]| paint_fog(data, side, &area, &survey, &style);
    match shown {
        Some(fog) if *side_painted == Some(side) => {
            if (open.is_added() || survey.is_changed())
                && let Some(mut image) = images.get_mut(&fog.image)
                && let Some(data) = image.data.as_mut()
            {
                paint(data);
            }
        }
        // No `ImageNode` until now: one with no image would draw white.
        _ => {
            let mut data = vec![0; (side * side * 4) as usize];
            paint(&mut data);
            let mut image = layer_image(side, data);
            image.sampler = ImageSampler::linear();
            let node = ImageNode::new(images.add(image)).with_mode(NodeImageMode::Stretch);
            commands.entity(layer).insert(node);
            *side_painted = Some(side);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::image::ImageSampler;

    use super::super::full::{CloseFullMap, OpenFullMap};
    use super::super::layers::Sheet;
    use super::super::{MapPlugin, SheetLayer, headless};
    use super::*;
    use crate::area::MapArea;
    use crate::fog::FogStyle;
    use crate::survey::Survey;

    /// A 256 m map with a fog, one update in.
    fn app() -> App {
        let mut app = headless(MapPlugin {
            fog: Some(FogStyle {
                dark: [9, 10, 12],
                light: [22, 24, 28],
                seed: 1,
            }),
            ..MapPlugin::new(MapArea::centred(256.0))
        });
        app.update();
        app
    }

    fn survey(cell: f32, cells: usize) -> MapSurvey {
        MapSurvey(Survey::new([-128.0; 2], cell, cells).unwrap())
    }

    fn open(app: &mut App) {
        app.world_mut().write_message(OpenFullMap);
        app.update();
    }

    fn close(app: &mut App) {
        app.world_mut().write_message(CloseFullMap);
        app.update();
    }

    fn reveal(app: &mut App, column: usize, row: usize) {
        let mut survey = app.world_mut().resource_mut::<MapSurvey>();
        survey.reveal_cell(column, row);
        app.update();
    }

    fn fog_image(app: &mut App) -> Option<Handle<Image>> {
        let mut layers = app
            .world_mut()
            .query_filtered::<Option<&ImageNode>, With<MapFogLayer>>();
        let node = layers.single(app.world()).unwrap();
        node.map(|node| node.image.clone())
    }

    /// The fog's side, and the alpha of each texel.
    fn alphas(app: &mut App) -> (u32, Vec<u8>) {
        let handle = fog_image(app).unwrap();
        let image = app.world().resource::<Assets<Image>>().get(&handle);
        let image = image.unwrap();
        assert_eq!(image.width(), image.height());
        let data = image.data.as_ref().unwrap();
        let alphas = data.as_chunks::<4>().0.iter().map(|texel| texel[3]);
        (image.width(), alphas.collect())
    }

    /// One update, and whether the fog's image was sent to be uploaded in it.
    fn uploads(app: &mut App, fog: &Handle<Image>) -> bool {
        app.world_mut()
            .resource_mut::<Messages<AssetEvent<Image>>>()
            .clear();
        app.update();
        let events = app.world().resource::<Messages<AssetEvent<Image>>>();
        events
            .iter_current_update_messages()
            .any(|event| event.is_modified(fog))
    }

    #[test]
    fn the_fog_layer_sits_between_the_games_layers() {
        let mut app = app();
        let mut sheets = app.world_mut().query_filtered::<&Children, With<Sheet>>();
        let layers = sheets.single(app.world()).unwrap().to_vec();
        assert_eq!(layers.len(), 3);
        let world = app.world();
        assert_eq!(
            world.get::<SheetLayer>(layers[0]),
            Some(&SheetLayer::UnderFog)
        );
        assert!(world.get::<MapFogLayer>(layers[1]).is_some());
        assert_eq!(
            world.get::<SheetLayer>(layers[2]),
            Some(&SheetLayer::OverFog)
        );

        let mut plain = headless(MapPlugin::new(MapArea::centred(256.0)));
        plain.update();
        let mut fogs = plain.world_mut().query::<&MapFogLayer>();
        assert_eq!(fogs.iter(plain.world()).count(), 0);
    }

    #[test]
    fn the_fog_is_painted_on_opening_and_when_the_survey_changes() {
        let mut app = app();
        app.insert_resource(survey(32.0, 8));
        app.update();
        assert_eq!(fog_image(&mut app), None);
        open(&mut app);
        assert_eq!(alphas(&mut app), (8, vec![255; 64]));
        let fog = fog_image(&mut app).unwrap();
        let image = app.world().resource::<Assets<Image>>().get(&fog).unwrap();
        assert_eq!(image.sampler, ImageSampler::linear());

        reveal(&mut app, 0, 0);
        assert_eq!(alphas(&mut app).1[..2], [0, 255]);
        assert!(!uploads(&mut app, &fog));

        // Revealed while closed: painted on opening again.
        close(&mut app);
        reveal(&mut app, 1, 0);
        open(&mut app);
        assert_eq!(alphas(&mut app).1[..3], [0, 0, 255]);
        assert_eq!(fog_image(&mut app), Some(fog));
    }

    #[test]
    fn a_closed_map_or_no_survey_paints_no_fog() {
        let mut app = app();
        open(&mut app);
        assert_eq!(fog_image(&mut app), None);
        close(&mut app);
        app.insert_resource(survey(32.0, 8));
        app.update();
        assert_eq!(fog_image(&mut app), None);

        open(&mut app);
        let fog = fog_image(&mut app).unwrap();
        close(&mut app);
        app.world_mut().resource_mut::<MapSurvey>().reveal_all();
        assert!(!uploads(&mut app, &fog));
    }

    #[test]
    fn a_survey_on_another_grid_rebuilds_the_fog() {
        let mut app = app();
        app.insert_resource(survey(32.0, 8));
        open(&mut app);
        assert_eq!(alphas(&mut app).0, 8);
        app.insert_resource(survey(64.0, 4));
        app.update();
        assert_eq!(alphas(&mut app), (4, vec![255; 16]));
    }
}
