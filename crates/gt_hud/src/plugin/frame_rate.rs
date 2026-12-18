use std::time::Duration;

use bevy::prelude::*;
use bevy::text::FontSize;

use super::KeepClear;
use crate::frame_rate::FrameTimes;

/// Window corner anchoring the readout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameRateCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Change this node's `Visibility` to hide or show the readout at runtime.
#[derive(Component)]
pub struct FrameRateReadout;

/// One pointer-transparent line showing fps and mean frame time.
#[derive(Clone, Resource)]
pub struct FrameRatePlugin {
    pub corner: FrameRateCorner,
    /// Distance from both edges in logical pixels.
    pub margin: f32,
    pub font: Handle<Font>,
    /// Font size in pixels.
    pub font_size: f32,
    pub color: Color,
    pub visible: bool,
    /// Global UI stacking order.
    pub z: i32,
    /// Minimum time between readings. Zero reports every nonzero frame.
    pub window: Duration,
}

impl Default for FrameRatePlugin {
    fn default() -> Self {
        Self {
            corner: FrameRateCorner::TopRight,
            margin: 8.0,
            font: default(),
            font_size: 16.0,
            color: Color::WHITE,
            visible: true,
            z: 0,
            window: Duration::from_millis(500),
        }
    }
}

impl Plugin for FrameRatePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.clone())
            .add_systems(Startup, spawn_readout)
            .add_systems(Update, update_readout);
    }
}

fn placement(corner: FrameRateCorner, margin: f32) -> Node {
    use FrameRateCorner::*;
    let mut node = Node {
        position_type: PositionType::Absolute,
        ..default()
    };
    match corner {
        TopLeft | BottomLeft => node.left = px(margin),
        TopRight | BottomRight => node.right = px(margin),
    }
    match corner {
        TopLeft | TopRight => node.top = px(margin),
        BottomLeft | BottomRight => node.bottom = px(margin),
    }
    node
}

fn spawn_readout(mut commands: Commands, config: Res<FrameRatePlugin>) {
    commands.spawn((
        FrameRateReadout,
        KeepClear,
        Pickable::IGNORE,
        placement(config.corner, config.margin),
        GlobalZIndex(config.z),
        Text::default(),
        TextLayout::no_wrap(),
        TextFont::from_font_size(FontSize::Px(config.font_size)).with_font(config.font.clone()),
        TextColor(config.color),
        if config.visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        },
    ));
}

fn update_readout(
    // Real time measures whole frames even when the game's clock is paused or scaled.
    time: Res<Time<Real>>,
    config: Res<FrameRatePlugin>,
    mut times: Local<FrameTimes>,
    mut text: Single<&mut Text, With<FrameRateReadout>>,
) {
    if let Some(line) = times.record(time.delta(), config.window) {
        text.0 = line;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headless(config: FrameRatePlugin) -> App {
        let mut app = App::new();
        app.init_resource::<Time<Real>>().add_plugins(config);
        app.update();
        app
    }

    fn readout(app: &mut App) -> Entity {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<Text>>()
            .single(world)
            .unwrap()
    }

    #[test]
    fn one_hidden_node_can_be_shown_in_place() {
        let mut app = headless(FrameRatePlugin {
            corner: FrameRateCorner::BottomLeft,
            margin: 13.0,
            visible: false,
            z: 42,
            ..default()
        });
        let id = readout(&mut app);
        let entity = app.world().entity(id);
        assert!(entity.contains::<FrameRateReadout>());
        assert!(entity.contains::<KeepClear>());
        assert_eq!(entity.get::<Pickable>(), Some(&Pickable::IGNORE));
        assert_eq!(entity.get::<GlobalZIndex>(), Some(&GlobalZIndex(42)));
        let node = entity.get::<Node>().unwrap();
        assert_eq!(node.position_type, PositionType::Absolute);
        assert_eq!((node.left, node.bottom), (px(13), px(13)));
        assert_eq!((node.top, node.right), (Val::Auto, Val::Auto));
        assert_eq!(entity.get::<Visibility>(), Some(&Visibility::Hidden));

        *app.world_mut().get_mut::<Visibility>(id).unwrap() = Visibility::Inherited;
        app.update();
        assert_eq!(readout(&mut app), id);
        assert_eq!(
            app.world().get::<Visibility>(id),
            Some(&Visibility::Inherited)
        );
    }

    #[test]
    fn text_changes_only_after_another_full_window() {
        let mut app = headless(FrameRatePlugin::default());
        let id = readout(&mut app);
        let node = app.world().get::<Node>(id).unwrap();
        assert_eq!((node.right, node.top), (px(8), px(8)));
        for (ms, expected) in [
            (250, ""),
            (250, "4 fps  250.0 ms"),
            (100, "4 fps  250.0 ms"),
            (100, "4 fps  250.0 ms"),
            (300, "6 fps  166.7 ms"),
            (500, "2 fps  500.0 ms"),
        ] {
            app.world_mut()
                .resource_mut::<Time<Real>>()
                .advance_by(Duration::from_millis(ms));
            app.update();
            assert_eq!(app.world().get::<Text>(id).unwrap().0, expected);
        }
    }
}
