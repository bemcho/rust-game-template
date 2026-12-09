//! The WESL library's sources and the shader defs it reads. The sources are plain strings, so a game's
//! offline shader test can serve the package without Bevy.

/// One module of the WESL library: the path a shader imports it by, and its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShaderModule {
    pub import: &'static str,
    pub source: &'static str,
}

/// The library, as `SurfacePlugin` registers it: `import gt_surface::plugin::filter::band;`.
pub const SHADER_LIBRARY: [ShaderModule; 4] = [
    ShaderModule {
        import: "gt_surface::plugin::noise",
        source: include_str!("plugin/noise.wesl"),
    },
    ShaderModule {
        import: "gt_surface::plugin::filter",
        source: include_str!("plugin/filter.wesl"),
    },
    ShaderModule {
        import: "gt_surface::plugin::layers",
        source: include_str!("plugin/layers.wesl"),
    },
    ShaderModule {
        import: "gt_surface::plugin::wet",
        source: include_str!("plugin/wet.wesl"),
    },
];

/// The shader def a procedural detail sets: the library's procedural variants.
pub const PROCEDURAL: &str = "SURFACE_PROCEDURAL";
/// The shader def of the unfiltered control: features no longer fade by the pixel's footprint.
pub const UNFILTERED: &str = "SURFACE_UNFILTERED";

#[cfg(test)]
mod tests {
    use super::*;

    const IMPORT_PREFIX: &str = "gt_surface::plugin::";

    #[test]
    fn every_module_is_in_the_library_once_under_its_file_name() {
        let mut imports: Vec<_> = SHADER_LIBRARY.iter().map(|m| m.import).collect();
        imports.sort_unstable();
        imports.dedup();
        assert_eq!(imports.len(), SHADER_LIBRARY.len(), "an import twice");

        for module in SHADER_LIBRARY {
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
        let names: Vec<_> = SHADER_LIBRARY
            .iter()
            .map(|m| &m.import[IMPORT_PREFIX.len()..])
            .collect();
        assert_eq!(names, ["noise", "filter", "layers", "wet"]);
    }

    #[test]
    fn the_library_imports_only_itself() {
        for module in SHADER_LIBRARY {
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
                    line.starts_with(&format!("import {IMPORT_PREFIX}")),
                    "{}: {line}",
                    module.import
                );
            }
        }
    }

    #[test]
    fn the_defs_are_the_ones_the_library_reads() {
        let source = |name: &str| {
            SHADER_LIBRARY
                .iter()
                .find(|m| m.import.ends_with(name))
                .map(|m| m.source)
                .unwrap_or_else(|| panic!("no module {name}"))
        };
        assert!(source("::filter").contains("@if(SURFACE_UNFILTERED)"));
        assert!(source("::layers").contains("@if(SURFACE_PROCEDURAL)"));
        assert_eq!(PROCEDURAL, "SURFACE_PROCEDURAL");
        assert_eq!(UNFILTERED, "SURFACE_UNFILTERED");
    }
}
