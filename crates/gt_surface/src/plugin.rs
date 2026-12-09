//! The plugin that registers the WESL library, the detail a game's materials draw at and the pipeline key
//! that detail sets.

use bevy::prelude::*;
use bevy::render::render_resource::RenderPipelineDescriptor;
use bevy::shader::{ShaderDefVal, load_shader_library};

use crate::shaders::{PROCEDURAL, UNFILTERED};

/// Which surfaces a game's materials draw. The game picks it (by GPU, preset or flag) and inserts it; the
/// crate never does.
#[derive(Resource, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceDetail {
    /// The material's plain path: its own maps and shader, no library variant.
    #[default]
    Classic,
    /// Baked maps, live layers and the wet model.
    Procedural,
    /// Procedural with the fade by pixel footprint off: the control a shimmer measurement compares against.
    Unfiltered,
}

impl SurfaceDetail {
    /// The detail named `value`: `classic`, `procedural` or `unfiltered`.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "classic" => Some(Self::Classic),
            "procedural" => Some(Self::Procedural),
            "unfiltered" => Some(Self::Unfiltered),
            _ => None,
        }
    }

    /// The name [`SurfaceDetail::parse`] reads back.
    pub fn name(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Procedural => "procedural",
            Self::Unfiltered => "unfiltered",
        }
    }
}

/// The part of a material's pipeline key its [`SurfaceDetail`] sets. Put `#[bind_group_data(SurfaceKey)]` on
/// the extension, implement `From<&YourExtension> for SurfaceKey`, and call `key.bind_group_data.define(descriptor)`
/// in `specialize`: a change of detail then specializes the material again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceKey {
    procedural: bool,
    unfiltered: bool,
}

impl From<SurfaceDetail> for SurfaceKey {
    fn from(detail: SurfaceDetail) -> Self {
        Self {
            procedural: detail != SurfaceDetail::Classic,
            unfiltered: detail == SurfaceDetail::Unfiltered,
        }
    }
}

impl SurfaceKey {
    /// The library's `SURFACE_PROCEDURAL` and `SURFACE_UNFILTERED`.
    fn shader_defs(self) -> [ShaderDefVal; 2] {
        [
            ShaderDefVal::Bool(PROCEDURAL.into(), self.procedural),
            ShaderDefVal::Bool(UNFILTERED.into(), self.unfiltered),
        ]
    }

    /// Sets the defs for every stage of a material's pipeline.
    pub fn define(self, descriptor: &mut RenderPipelineDescriptor) {
        // A depth-only pipeline has no fragment stage.
        if let Some(fragment) = &mut descriptor.fragment {
            fragment.shader_defs.extend(self.shader_defs());
        }
        descriptor.vertex.shader_defs.extend(self.shader_defs());
    }
}

/// Registers the WESL library under `gt_surface::plugin::<module>`. Add it after `DefaultPlugins` (it needs
/// the `AssetServer`).
pub struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        load_shader_library!(app, "plugin/noise.wesl");
        load_shader_library!(app, "plugin/filter.wesl");
        load_shader_library!(app, "plugin/layers.wesl");
        load_shader_library!(app, "plugin/wet.wesl");
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use bevy::asset::io::embedded::EmbeddedAssetRegistry;
    use bevy::asset::{AssetPlugin, embedded_path};
    use bevy::render::render_resource::FragmentState;
    use bevy::shader::{Shader, ShaderImport};

    use SurfaceDetail::{Classic, Procedural, Unfiltered};

    use super::*;
    use crate::shaders::SHADER_LIBRARY;

    #[test]
    fn every_name_parses_back() {
        for detail in [Classic, Procedural, Unfiltered] {
            assert_eq!(SurfaceDetail::parse(detail.name()), Some(detail));
        }
        assert_eq!(SurfaceDetail::parse("Procedural"), None);
        assert_eq!(SurfaceDetail::parse(""), None);
    }

    #[test]
    fn the_key_sets_the_shader_defs() {
        let defs = |detail| SurfaceKey::from(detail).shader_defs();
        let expected = |procedural, unfiltered| {
            [
                ShaderDefVal::Bool("SURFACE_PROCEDURAL".into(), procedural),
                ShaderDefVal::Bool("SURFACE_UNFILTERED".into(), unfiltered),
            ]
        };
        assert_eq!(defs(Classic), expected(false, false));
        assert_eq!(defs(Procedural), expected(true, false));
        assert_eq!(defs(Unfiltered), expected(true, true));
    }

    #[test]
    fn define_sets_both_stages_and_a_depth_only_pipeline_has_one() {
        let key = SurfaceKey::from(Procedural);
        let defs = key.shader_defs().to_vec();

        let mut with_fragment = RenderPipelineDescriptor {
            fragment: Some(FragmentState::default()),
            ..default()
        };
        key.define(&mut with_fragment);
        assert_eq!(with_fragment.vertex.shader_defs, defs);
        assert_eq!(
            with_fragment.fragment.map(|fragment| fragment.shader_defs),
            Some(defs.clone())
        );

        let mut depth_only = RenderPipelineDescriptor::default();
        key.define(&mut depth_only);
        assert_eq!(depth_only.vertex.shader_defs, defs);
        assert!(depth_only.fragment.is_none());
    }

    /// The path `load_shader_library!` embeds `plugin/<file>.wesl` at, in the order of `SHADER_LIBRARY`.
    fn embedded_paths() -> [(&'static str, std::path::PathBuf); 4] {
        [
            ("noise", embedded_path!("plugin/noise.wesl")),
            ("filter", embedded_path!("plugin/filter.wesl")),
            ("layers", embedded_path!("plugin/layers.wesl")),
            ("wet", embedded_path!("plugin/wet.wesl")),
        ]
    }

    #[test]
    fn the_library_registers_under_its_import_paths() {
        // Review Focus 3: the path load_shader_library! embeds each module at, and the import path Bevy
        // gives a WESL shader at that path, are the ones SHADER_LIBRARY names.
        for (module, (file, path)) in SHADER_LIBRARY.iter().zip(embedded_paths()) {
            assert_eq!(
                path,
                Path::new("gt_surface/plugin").join(format!("{file}.wesl"))
            );
            let shader = Shader::from_wesl(module.source, format!("embedded://{}", path.display()));
            assert_eq!(
                shader.import_path,
                ShaderImport::Custom(module.import.into())
            );
        }
    }

    #[test]
    fn the_plugin_builds_after_the_asset_plugin() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>();

        app.add_plugins(SurfacePlugin);

        // The registry has no listing, so take each embedded file out by its path.
        let registry = app.world().resource::<EmbeddedAssetRegistry>();
        for (file, path) in embedded_paths() {
            assert!(
                registry.remove_asset(&path).is_some(),
                "{file} is not embedded"
            );
        }
    }
}
