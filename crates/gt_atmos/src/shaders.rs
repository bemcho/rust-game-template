//! The WESL library's sources. They are plain strings, so a game's offline shader test can
//! serve the package without Bevy: `gt_atmos::plugin::fog::bend` is what a plant's vertex
//! shader imports, and a fog fragment imports the rest (`types`, `noise`, `sample`, `light`,
//! `layer`, `clouds`).

/// One module of the WESL library: the path a shader imports it by, and its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShaderModule {
    pub import: &'static str,
    pub source: &'static str,
}

/// The library, as `AtmosPlugin` registers it: `import gt_atmos::plugin::fog::layer::march_ground_fog;`.
/// `types` holds the uniform and the bindings and `noise` the hashes; `sample` is the fog's
/// density at a point, `light` the light in it, `layer` the ground fog's march and `clouds`
/// the cloud layers'; `bend` is the plants' wind bend.
pub const SHADER_MODULES: [ShaderModule; 7] = [
    ShaderModule {
        import: "gt_atmos::plugin::fog::types",
        source: include_str!("plugin/fog/types.wesl"),
    },
    ShaderModule {
        import: "gt_atmos::plugin::fog::noise",
        source: include_str!("plugin/fog/noise.wesl"),
    },
    ShaderModule {
        import: "gt_atmos::plugin::fog::sample",
        source: include_str!("plugin/fog/sample.wesl"),
    },
    ShaderModule {
        import: "gt_atmos::plugin::fog::light",
        source: include_str!("plugin/fog/light.wesl"),
    },
    ShaderModule {
        import: "gt_atmos::plugin::fog::layer",
        source: include_str!("plugin/fog/layer.wesl"),
    },
    ShaderModule {
        import: "gt_atmos::plugin::fog::clouds",
        source: include_str!("plugin/fog/clouds.wesl"),
    },
    ShaderModule {
        import: "gt_atmos::plugin::fog::bend",
        source: include_str!("plugin/fog/bend.wesl"),
    },
];

/// The default fragment of the fog pass: the ground fog and the clouds over the scene, which
/// `FogFragment::Default` draws with. It is a shader, not a library module: nothing imports it.
pub const DEFAULT_FRAGMENT: ShaderModule = ShaderModule {
    import: "gt_atmos::plugin::fog::fog",
    source: include_str!("plugin/fog/fog.wesl"),
};

#[cfg(test)]
mod tests {
    use super::*;

    const IMPORT_PREFIX: &str = "gt_atmos::plugin::fog::";

    #[test]
    fn every_module_is_in_the_library_once_under_its_file_name() {
        let mut imports: Vec<_> = SHADER_MODULES.iter().map(|m| m.import).collect();
        imports.sort_unstable();
        imports.dedup();
        assert_eq!(imports.len(), SHADER_MODULES.len(), "an import twice");

        for module in SHADER_MODULES {
            let name = module
                .import
                .strip_prefix(IMPORT_PREFIX)
                .unwrap_or_else(|| panic!("{} is not under {IMPORT_PREFIX}", module.import));
            assert!(
                !name.is_empty() && !name.contains("::"),
                "{}",
                module.import
            );
            assert!(!module.source.trim().is_empty(), "{name} is empty");
        }
        let names: Vec<_> = SHADER_MODULES
            .iter()
            .map(|m| &m.import[IMPORT_PREFIX.len()..])
            .collect();
        assert_eq!(
            names,
            [
                "types", "noise", "sample", "light", "layer", "clouds", "bend"
            ]
        );
    }

    #[test]
    fn the_library_imports_only_itself_and_bevy() {
        for module in SHADER_MODULES {
            assert!(
                !module.source.contains("package::"),
                "{} keeps a `package::` path",
                module.import
            );
            for line in module
                .source
                .lines()
                .filter(|line| line.starts_with("import "))
            {
                assert!(
                    line.starts_with(&format!("import {IMPORT_PREFIX}"))
                        || line.starts_with("import bevy_pbr::"),
                    "{}: {line}",
                    module.import
                );
            }
        }
    }

    #[test]
    fn the_default_fragment_imports_only_the_library_and_bevy() {
        for line in DEFAULT_FRAGMENT
            .source
            .lines()
            .filter(|line| line.starts_with("import "))
        {
            assert!(
                line.starts_with(&format!("import {IMPORT_PREFIX}"))
                    || line.starts_with("import bevy_pbr::")
                    || line.starts_with("import bevy_core_pipeline::"),
                "{line}"
            );
        }
    }

    #[test]
    fn the_names_are_neutral() {
        // No game's words in the library, comments included.
        const GAME_WORDS: [&str; 8] = [
            "harmont", "vapor", "shroud", "mist", "hall", "stalker", "zone", "roadside",
        ];
        for module in SHADER_MODULES.iter().chain([&DEFAULT_FRAGMENT]) {
            let text = module.source.to_lowercase();
            for word in GAME_WORDS {
                assert!(!text.contains(word), "{} says `{word}`", module.import);
            }
        }
    }
}
