//! The WESL library's sources. They are plain strings, so a game's offline shader test can
//! serve the package without Bevy: `gt_atmos::plugin::fog::bend` is what a plant's vertex
//! shader imports.

/// One module of the WESL library: the path a shader imports it by, and its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShaderModule {
    pub import: &'static str,
    pub source: &'static str,
}

/// The library, as `AtmosPlugin` registers it: `import gt_atmos::plugin::fog::bend::bent;`.
pub const SHADER_MODULES: [ShaderModule; 1] = [ShaderModule {
    import: "gt_atmos::plugin::fog::bend",
    source: include_str!("plugin/fog/bend.wesl"),
}];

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
        assert_eq!(names, ["bend"]);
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
}
