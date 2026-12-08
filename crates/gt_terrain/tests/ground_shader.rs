//! Compiles `src/plugin/ground.wesl` offline, the way Bevy's shader cache does
//! (WESL imports and conditional translation, the pipeline's shader defs as
//! feature flags and a virtual `constants` module), then validates the result
//! with naga. A WESL error otherwise shows only when a game runs.
//!
//! Bevy's modules come from its sources in the cargo registry. This proves that
//! the shader builds, not that it looks right.

use std::borrow::Cow;
use std::path::PathBuf;
use std::{env, fs};

use wesl::error::ResolveError;
use wesl::syntax::{ModulePath, PathOrigin};
use wesl::{CompileOptions, Resolver};

/// The Bevy whose shaders are imported: the workspace's, as
/// `the_imported_bevy_is_the_locked_one` holds it to be.
const BEVY: &str = "0.20.1";

/// The shader defs Bevy sets in the forward pass for a mesh with positions and
/// normals only.
const FLAGS: &[&str] = &[
    "VERTEX_POSITIONS",
    "VERTEX_NORMALS",
    "VERTEX_OUTPUT_INSTANCE_INDEX",
    "TONEMAP_IN_SHADER",
    "SHADOW_FILTER_METHOD_GAUSSIAN",
];

/// The shader defs that have a value.
const VALUES: &[(&str, u32)] = &[
    ("MATERIAL_BIND_GROUP", 3),
    ("VIEW_BIND_GROUP", 0),
    ("MAX_DIRECTIONAL_LIGHTS", 10),
    ("MAX_CASCADES_PER_LIGHT", 4),
    ("MAX_RECT_LIGHTS", 4),
    ("PER_OBJECT_BUFFER_BATCH_SIZE", 64),
    ("TONEMAPPING_LUT_TEXTURE_BINDING_INDEX", 18),
    ("TONEMAPPING_LUT_SAMPLER_BINDING_INDEX", 19),
];

/// Finds the shader itself, Bevy's modules and the `constants` module.
struct Modules<'a> {
    shader: &'a str,
    constants: String,
}

impl Resolver for Modules<'_> {
    /// Bevy's rule: the package `bevy_pbr/bevy_render` is `bevy_render`.
    fn canonical_path(&self, path: &ModulePath) -> ModulePath {
        match &path.origin {
            PathOrigin::Package(name) if name.contains('/') => ModulePath {
                origin: PathOrigin::Package(name.rsplit('/').next().unwrap_or(name).into()),
                components: path.components.clone(),
            },
            _ => path.clone(),
        }
    }

    fn resolve_source(&self, path: &ModulePath) -> Result<Cow<'_, str>, ResolveError> {
        let path = &self.canonical_path(path);
        let missing = |why: String| ResolveError::ModuleNotFound(path.clone(), why);
        let PathOrigin::Package(package) = &path.origin else {
            return Err(missing("not a package".into()));
        };
        match package.as_str() {
            "gt_terrain" => Ok(Cow::Borrowed(self.shader)),
            "constants" => Ok(Cow::Borrowed(&self.constants)),
            // `bevy_pbr::render::forward_io` is `src/render/forward_io.wesl`.
            _ => {
                let mut file = registry_source(package).map_err(missing)?;
                file.extend(&path.components);
                file.set_extension("wesl");
                fs::read_to_string(&file)
                    .map(Cow::Owned)
                    .map_err(|error| missing(format!("{}: {error}", file.display())))
            }
        }
    }
}

/// The `src` folder of a Bevy crate in the cargo registry.
fn registry_source(package: &str) -> Result<PathBuf, String> {
    let cargo_home = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".cargo")))
        .ok_or("no cargo home")?;
    let registries = cargo_home.join("registry/src");
    fs::read_dir(&registries)
        .map_err(|error| format!("{}: {error}", registries.display()))?
        .flatten()
        .map(|registry| registry.path().join(format!("{package}-{BEVY}/src")))
        .find(|source| source.is_dir())
        .ok_or_else(|| format!("{package} {BEVY} is not in {}", registries.display()))
}

fn ground_wesl() -> String {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/plugin/ground.wesl");
    fs::read_to_string(file).expect("the ground shader")
}

/// Compiles `shader` with the flags above and `more`, validates it and returns
/// the WGSL.
fn check(shader: &str, more: &[&str]) -> Result<String, String> {
    let mut options = CompileOptions {
        imports: true,
        condcomp: true,
        visibility: false,
        ..Default::default()
    };
    let names = VALUES.iter().map(|(name, _)| name);
    for flag in FLAGS.iter().chain(more).chain(names) {
        options.features.flags.insert((*flag).into(), true.into());
    }
    let modules = Modules {
        shader,
        constants: VALUES
            .iter()
            .map(|(name, value)| format!("const {name} = {value};\n"))
            .collect(),
    };
    // The module path Bevy gives the embedded shader.
    let root = ModulePath {
        origin: PathOrigin::Package("gt_terrain".into()),
        components: vec!["plugin".into(), "ground".into()],
    };

    let wgsl = wesl::compile(&root, &options, &modules)
        .map_err(|error| format!("WESL: {}", error.diagnostic().render_plain()))?
        .to_string();
    let module = naga::front::wgsl::parse_str(&wgsl)
        .map_err(|error| format!("WGSL: {}", error.emit_to_string(&wgsl)))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .map_err(|error| format!("naga: {}", error.emit_to_string(&wgsl)))?;
    Ok(wgsl)
}

/// The registry keeps old versions, so after an upgrade a stale [`BEVY`] would
/// go on checking the shader against the old modules.
#[test]
fn the_imported_bevy_is_the_locked_one() {
    let lock = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let lock = fs::read_to_string(lock).expect("the workspace's Cargo.lock");
    let mut lines = lock.lines();
    let mut locked = Vec::new();
    while let Some(line) = lines.next() {
        if line == r#"name = "bevy_pbr""# {
            locked.extend(lines.next());
        }
    }

    assert_eq!(locked, [format!(r#"version = "{BEVY}""#)]);
}

#[test]
fn the_ground_shader_compiles_for_the_forward_pass() {
    check(&ground_wesl(), &[]).unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn the_ground_shader_compiles_with_distance_fog() {
    check(&ground_wesl(), &["DISTANCE_FOG"]).unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn the_ground_takes_clustered_decals() {
    let wgsl = check(&ground_wesl(), &["CLUSTERED_DECALS_ARE_USABLE"])
        .unwrap_or_else(|error| panic!("{error}"));

    // Unused declarations are stripped, so the fragment reads the decals.
    assert!(wgsl.contains("clustered_decal_textures"), "no decals");
}

#[test]
fn a_broken_shader_fails_the_check() {
    let shader = ground_wesl();
    // The import and its use, so that the module asked for something Bevy lacks.
    let broken = shader.replace("apply_pbr_lighting", "apply_no_lighting");
    assert_ne!(broken, shader, "the import to rename is gone");

    let error = check(&broken, &[]).expect_err("a renamed import");

    assert!(error.contains("apply_no_lighting"), "{error}");
}
