//! The ground material: coloured by height and slope, with no texture files.

use bevy::asset::{AssetPath, embedded_asset, embedded_path};
use bevy::material::OpaqueRendererMethod;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use super::TerrainChunk;

/// How the ground is coloured: from `low` to `high` with the world height, and
/// `steep` where it slopes. World-space noise mottles it.
#[derive(Clone, Debug, PartialEq)]
pub struct Ground {
    /// The colour at `low_height` and below.
    pub low: Color,
    /// The colour at `high_height` and above.
    pub high: Color,
    /// The colour of slopes of `steep_full` and more, at any height.
    pub steep: Color,
    /// The world height where the change to `high` begins, in metres.
    pub low_height: f32,
    /// The world height where it ends, in metres.
    pub high_height: f32,
    /// The angle from level where the change to `steep` begins, in radians.
    pub steep_from: f32,
    /// The angle where it ends, in radians.
    pub steep_full: f32,
}

impl Default for Ground {
    /// Olive low ground, pale dry ground from 200 m up and grey rock.
    fn default() -> Self {
        Self {
            low: Color::srgb(0.33, 0.40, 0.22),
            high: Color::srgb(0.72, 0.68, 0.55),
            steep: Color::srgb(0.45, 0.45, 0.47),
            low_height: 0.0,
            high_height: 200.0,
            steep_from: 0.6,
            steep_full: 0.9,
        }
    }
}

impl Ground {
    /// Checks that every value is finite and that each range has its lower end
    /// first. The error names the field.
    pub fn validate(&self) -> Result<(), String> {
        let colours = [
            ("low", self.low),
            ("high", self.high),
            ("steep", self.steep),
        ];
        for (name, colour) in colours {
            if !LinearRgba::from(colour).to_vec4().is_finite() {
                return Err(format!("Ground.{name} must be finite, not {colour:?}"));
            }
        }
        let numbers = [
            ("low_height", self.low_height),
            ("high_height", self.high_height),
            ("steep_from", self.steep_from),
            ("steep_full", self.steep_full),
        ];
        for (name, value) in numbers {
            if !value.is_finite() {
                return Err(format!("Ground.{name} must be finite, not {value}"));
            }
        }
        let ranges = [
            (
                "low_height",
                self.low_height,
                "high_height",
                self.high_height,
            ),
            ("steep_from", self.steep_from, "steep_full", self.steep_full),
        ];
        for (from_name, from, to_name, to) in ranges {
            if from >= to {
                return Err(format!(
                    "Ground.{from_name} {from} must be below Ground.{to_name} {to}"
                ));
            }
        }
        Ok(())
    }
}

/// The material of a [`Ground`]: Bevy's standard material, drawn forward, with
/// the ground's colour.
pub type GroundMaterial = ExtendedMaterial<StandardMaterial, GroundExtension>;

/// What [`GroundMaterial`] adds to the standard material.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
pub struct GroundExtension {
    /// The values the shader reads.
    #[uniform(100)]
    pub params: GroundParams,
}

impl MaterialExtension for GroundExtension {
    fn fragment_shader() -> ShaderRef {
        AssetPath::from_path_buf(embedded_path!("ground.wesl"))
            .with_source("embedded")
            .into()
    }
}

/// A [`Ground`] as the shader reads it.
#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
pub struct GroundParams {
    /// [`Ground::low`], linear RGBA.
    pub low: Vec4,
    /// [`Ground::high`], linear RGBA.
    pub high: Vec4,
    /// [`Ground::steep`], linear RGBA.
    pub steep: Vec4,
    /// `low_height`, `high_height`, `steep_from` and `steep_full`.
    pub ranges: Vec4,
}

impl From<&Ground> for GroundParams {
    fn from(ground: &Ground) -> Self {
        let linear = |colour: Color| LinearRgba::from(colour).to_vec4();
        Self {
            low: linear(ground.low),
            high: linear(ground.high),
            steep: linear(ground.steep),
            ranges: Vec4::new(
                ground.low_height,
                ground.high_height,
                ground.steep_from,
                ground.steep_full,
            ),
        }
    }
}

/// The one material all chunks share.
#[derive(Resource)]
struct SharedMaterial(Handle<GroundMaterial>);

/// Adds the material and puts it on every chunk as it is spawned.
pub(super) fn add(app: &mut App, ground: &Ground) {
    embedded_asset!(app, "ground.wesl");
    let params = GroundParams::from(ground);
    let create = move |mut commands: Commands, mut materials: ResMut<Assets<GroundMaterial>>| {
        let material = materials.add(GroundMaterial {
            base: StandardMaterial {
                base_color: Color::WHITE,
                perceptual_roughness: 0.9,
                // The shader has no deferred path.
                opaque_render_method: OpaqueRendererMethod::Forward,
                ..default()
            },
            extension: GroundExtension { params },
        });
        commands.insert_resource(SharedMaterial(material));
    };
    app.add_plugins(MaterialPlugin::<GroundMaterial>::default())
        .add_systems(Startup, create)
        .add_observer(paint);
}

fn paint(chunk: On<Add<TerrainChunk>>, material: Res<SharedMaterial>, mut commands: Commands) {
    commands
        .entity(chunk.entity)
        .insert(MeshMaterial3d(material.0.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_ground_is_valid() {
        assert_eq!(Ground::default().validate(), Ok(()));
    }

    #[test]
    fn bad_grounds_name_the_field() {
        let d = Ground::default();
        let error = |ground: Ground| ground.validate().unwrap_err();

        let reversed = Ground {
            low_height: 200.0,
            high_height: 0.0,
            ..d.clone()
        };
        assert!(error(reversed).contains("Ground.low_height"));
        let flat = Ground {
            steep_from: 0.9,
            steep_full: 0.9,
            ..d.clone()
        };
        assert!(error(flat).contains("Ground.steep_from"));
        let nan = Ground {
            steep_full: f32::NAN,
            ..d.clone()
        };
        assert!(error(nan).contains("Ground.steep_full"));
        let colour = Ground {
            steep: Color::srgb(0.5, f32::INFINITY, 0.5),
            ..d
        };
        assert!(error(colour).contains("Ground.steep "));
    }

    #[test]
    fn params_pack_linear_colours_and_ranges() {
        let ground = Ground::default();
        let params = GroundParams::from(&ground);
        let linear = |colour| Vec4::from(LinearRgba::from(colour).to_f32_array());

        assert_eq!(params.ranges, Vec4::new(0.0, 200.0, 0.6, 0.9));
        assert_eq!(params.low, linear(ground.low));
        assert_eq!(params.high, linear(ground.high));
        assert_eq!(params.steep, linear(ground.steep));
    }
}
