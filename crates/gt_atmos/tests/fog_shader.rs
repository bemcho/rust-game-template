//! Compiles the fog pass's WESL offline, the way Bevy's shader cache does (WESL imports and
//! conditional translation, the pipeline's shader defs as feature flags and a virtual `constants`
//! module), then validates the result with naga: the default fragment in the four sets of
//! `MULTISAMPLED` and `ATMOSPHERE`, the whole library through `tests/fog_library.wesl` (which
//! calls every function, as WESL strips what nothing calls), and the plants' bend. A WESL error
//! otherwise shows only when a game runs.
//!
//! `the_uniform_matches_the_rust_struct` holds the WGSL `GroundFog` to the Rust one: the offsets
//! and the size, which Bevy does not check (it validates only the binding's total size).
//!
//! Bevy's modules come from its sources in the cargo registry, so the compiles are `#[ignore]`d
//! (run them with `cargo test -p gt_atmos --test fog_shader -- --ignored`). They prove that the
//! shaders build, not that the fog looks right.

use std::borrow::Cow;
use std::path::PathBuf;
use std::{env, fs};

use bevy::render::render_resource::{ShaderType, TextureSampleType};
use gt_atmos::{DEFAULT_FRAGMENT, GroundFog, SHADER_MODULES, fog_layout_entries};
use wesl::error::ResolveError;
use wesl::syntax::{ModulePath, PathOrigin};
use wesl::{CompileOptions, Mangler, Resolver};

/// The Bevy whose shaders are imported: the workspace's, as
/// `the_imported_bevy_is_the_locked_one` holds it to be.
const BEVY: &str = "0.20.1";

/// The shader defs Bevy sets for the mesh pipeline, which the library's Bevy imports read.
const DEFS: &[&str] = &[
    "VERTEX_POSITIONS",
    "VERTEX_NORMALS",
    "VERTEX_UVS",
    "VERTEX_UVS_A",
    "VERTEX_TANGENTS",
    "VERTEX_COLORS",
    "VERTEX_OUTPUT_INSTANCE_INDEX",
    "TONEMAP_IN_SHADER",
    "STANDARD_MATERIAL_NORMAL_MAP",
    "ENVIRONMENT_MAP",
    "SHADOW_FILTER_METHOD_GAUSSIAN",
];

/// The shader defs that have a value.
const VALUES: &[(&str, u32)] = &[
    ("MATERIAL_BIND_GROUP", 3),
    ("MAX_DIRECTIONAL_LIGHTS", 10),
    ("MAX_CASCADES_PER_LIGHT", 4),
    ("TONEMAPPING_LUT_TEXTURE_BINDING_INDEX", 18),
    ("TONEMAPPING_LUT_SAMPLER_BINDING_INDEX", 19),
    ("VIEW_BIND_GROUP", 0),
    ("MAX_RECT_LIGHTS", 4),
    ("PER_OBJECT_BUFFER_BATCH_SIZE", 64),
];

/// What the pass's pipeline sets (`plugin/fog.rs`, `specialize`): the view's shadow filter,
/// which replaces `DEFS`' Gaussian one (Bevy's `@elif` chain would take the Gaussian first).
const PASS: &[&str] = &["SHADOW_FILTER_METHOD_HARDWARE_2X2"];
/// What the plants' material sets for its prepass, and for the motion vectors.
const PLANT_PREPASS: &[&str] = &[
    "PREPASS_PIPELINE",
    "NORMAL_PREPASS_OR_DEFERRED_PREPASS",
    "MOTION_VECTOR_PREPASS",
];
const MULTISAMPLED: &str = "MULTISAMPLED";
const ATMOSPHERE: &str = "ATMOSPHERE";

/// Finds the library, the default fragment, the test shaders, Bevy's modules and `constants`.
struct Modules {
    constants: String,
}

impl Resolver for Modules {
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
        match &path.origin {
            PathOrigin::Absolute => {
                // `tests/<name>.wesl` of this crate.
                let mut file = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
                file.extend(&path.components);
                file.set_extension("wesl");
                fs::read_to_string(&file)
                    .map(Cow::Owned)
                    .map_err(|error| missing(format!("{}: {error}", file.display())))
            }
            PathOrigin::Package(package) if package == "constants" => {
                Ok(Cow::Borrowed(&self.constants))
            }
            PathOrigin::Package(package) if package == "gt_atmos" => {
                let import = format!("gt_atmos::{}", path.components.join("::"));
                SHADER_MODULES
                    .iter()
                    .chain([&DEFAULT_FRAGMENT])
                    .find(|module| module.import == import)
                    .map(|module| Cow::Borrowed(module.source))
                    .ok_or_else(|| missing(format!("{import} is not in SHADER_MODULES")))
            }
            // `bevy_pbr::render::forward_io` is `src/render/forward_io.wesl`.
            PathOrigin::Package(package) => {
                let mut file = registry_source(package).map_err(missing)?;
                file.extend(&path.components);
                file.set_extension("wesl");
                fs::read_to_string(&file)
                    .map(Cow::Owned)
                    .map_err(|error| missing(format!("{}: {error}", file.display())))
            }
            PathOrigin::Relative(_) => Err(missing("a relative path".into())),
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

/// Where a shader starts: the default fragment is a package module, a test shader a file.
fn package(import: &str) -> ModulePath {
    let mut parts = import.split("::").map(String::from);
    ModulePath {
        origin: PathOrigin::Package(parts.next().expect("a package")),
        components: parts.collect(),
    }
}

fn test_shader(name: &str) -> ModulePath {
    ModulePath {
        origin: PathOrigin::Absolute,
        components: vec!["tests".into(), name.into()],
    }
}

/// Compiles the shader at `root` with the defs above and `flags`, validates it with naga and
/// returns the WGSL and the parsed module.
fn check(root: &ModulePath, flags: &[&str]) -> Result<(String, naga::Module), String> {
    let mut options = CompileOptions {
        imports: true,
        condcomp: true,
        visibility: false,
        ..Default::default()
    };
    let hardware = flags.contains(&PASS[0]);
    let defs = DEFS
        .iter()
        .filter(|def| !(hardware && **def == "SHADOW_FILTER_METHOD_GAUSSIAN"));
    let names = VALUES.iter().map(|(name, _)| name);
    for flag in defs.chain(flags).chain(names) {
        options.features.flags.insert((*flag).into(), true.into());
    }
    let modules = Modules {
        constants: VALUES
            .iter()
            .map(|(name, value)| format!("const {name} = {value};\n"))
            .collect(),
    };

    let wgsl = wesl::compile(root, &options, &modules)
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
    Ok((wgsl, module))
}

fn passes(root: &ModulePath, flags: &[&str]) -> (String, naga::Module) {
    check(root, flags).unwrap_or_else(|error| panic!("{error}"))
}

/// The pass's flags for a variant: the shadow filter, then what the view layout key sets.
fn pass_flags(multisampled: bool, atmosphere: bool) -> Vec<&'static str> {
    let mut flags = PASS.to_vec();
    flags.extend(multisampled.then_some(MULTISAMPLED));
    flags.extend(atmosphere.then_some(ATMOSPHERE));
    flags
}

/// A test per variant of the pass, so a failure names it.
macro_rules! pass_variants {
    ($($name:ident: $multisampled:literal, $atmosphere:literal;)*) => {$(
        mod $name {
            use super::*;

            #[test]
            #[ignore = "resolves Bevy's shaders from the cargo registry"]
            fn default_fragment_compiles() {
                let flags = pass_flags($multisampled, $atmosphere);
                let (wgsl, _) = passes(&package(DEFAULT_FRAGMENT.import), &flags);
                assert_eq!(
                    wgsl.contains("texture_depth_multisampled_2d"),
                    $multisampled,
                    "the depth texture follows MULTISAMPLED"
                );
            }

            #[test]
            #[ignore = "resolves Bevy's shaders from the cargo registry"]
            fn library_calls_every_function() {
                let flags = pass_flags($multisampled, $atmosphere);
                let (wgsl, _) = passes(&test_shader("fog_library"), &flags);
                assert_eq!(
                    wgsl.contains("sample_transmittance_lut"),
                    $atmosphere,
                    "the atmosphere's transmittance follows ATMOSPHERE"
                );
                for binding in ["overlay", "overlay_sampler", "field_texture", "depth_texture"] {
                    assert!(wgsl.contains(binding), "the library's test reads `{binding}`");
                }
            }
        }
    )*};
}

pass_variants! {
    single_without_atmosphere: false, false;
    single_with_atmosphere: false, true;
    multisampled_without_atmosphere: true, false;
    multisampled_with_atmosphere: true, true;
}

#[test]
#[ignore = "resolves Bevy's shaders from the cargo registry"]
fn bend_compiles_forward() {
    passes(&test_shader("fog_bend"), &[]);
}

#[test]
#[ignore = "resolves Bevy's shaders from the cargo registry"]
fn bend_compiles_prepass_with_motion_vectors() {
    passes(&test_shader("fog_bend"), PLANT_PREPASS);
}

/// The registry keeps old versions, so after an upgrade a stale [`BEVY`] would go on checking
/// the shaders against the old modules.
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

/// What a game's offline test strips from a compiled declaration to read it as it was written:
/// `_1gt_atmos_plugin_fog_<module>_`, then `_<n>` when the name holds `n` underscores. It is wesl's
/// default (escape) mangler's, so these pin it against drifting.
#[test]
fn the_modules_prefix_is_the_manglers() {
    let mangle = |module: &str, name: &str| {
        let path = package(&format!("gt_atmos::plugin::fog::{module}"));
        wesl::mangler::EscapeMangler.mangle(&path, name)
    };
    assert_eq!(
        mangle("sample", "thicken"),
        "_1gt_atmos_plugin_fog_sample_thicken"
    );
    assert_eq!(
        mangle("noise", "noise2"),
        "_1gt_atmos_plugin_fog_noise_noise2"
    );
    assert_eq!(
        mangle("layer", "march_ground_fog"),
        "_1gt_atmos_plugin_fog_layer__2march_ground_fog"
    );
    assert_eq!(
        mangle("layer", "MAX_STEPS"),
        "_1gt_atmos_plugin_fog_layer__1MAX_STEPS"
    );
}

/// The marching uses no derivative, so there is no uniform control flow to keep: the weathering
/// rule (derivatives only at the top of a fragment) has nothing to guard, and this keeps it so.
#[test]
fn the_library_takes_no_derivative() {
    for module in SHADER_MODULES.iter().chain([&DEFAULT_FRAGMENT]) {
        for derivative in ["dpdx", "dpdy", "fwidth"] {
            assert!(
                !module.source.contains(derivative),
                "{} calls `{derivative}`",
                module.import
            );
        }
    }
}

/// The WGSL `GroundFog` and the Rust one agree: the lanes' names in order, each offset, the
/// arrays' stride and length, and the size. Otherwise the pass draws nothing or garbage.
#[test]
#[ignore = "resolves Bevy's shaders from the cargo registry"]
fn the_uniform_matches_the_rust_struct() {
    const LANES: [&str; 11] = [
        "field",
        "weather",
        "shape",
        "wind",
        "ambient",
        "clear_box",
        "clouds",
        "settled",
        "source_look",
        "sources",
        "extra",
    ];
    let (_, module) = passes(&package(DEFAULT_FRAGMENT.import), &pass_flags(false, false));
    let (members, span) = module
        .types
        .iter()
        .find_map(|(_, ty)| match &ty.inner {
            naga::TypeInner::Struct { members, span }
                if ty
                    .name
                    .as_deref()
                    .is_some_and(|name| name.ends_with("GroundFog")) =>
            {
                Some((members, *span))
            }
            _ => None,
        })
        .expect("the compiled fragment has the GroundFog struct");

    let names: Vec<_> = members
        .iter()
        .map(|member| member.name.as_deref().unwrap_or_default())
        .collect();
    assert_eq!(names, LANES);
    for (index, member) in members.iter().enumerate() {
        let rust = <GroundFog as ShaderType>::METADATA.offset(index);
        assert_eq!(
            u64::from(member.offset),
            rust,
            "`{}` is at {} in WGSL and {rust} in Rust",
            LANES[index],
            member.offset
        );
    }
    for name in ["sources", "extra"] {
        let member = members
            .iter()
            .find(|member| member.name.as_deref() == Some(name))
            .expect("an array lane");
        match &module.types[member.ty].inner {
            naga::TypeInner::Array { size, stride, .. } => {
                assert_eq!(*stride, 16, "{name}'s stride");
                assert_eq!(
                    *size,
                    naga::ArraySize::Constant(std::num::NonZeroU32::new(4).expect("four")),
                    "{name}'s length"
                );
            }
            other => panic!("{name} is {other:?}, not an array"),
        }
    }
    assert_eq!(u64::from(span), <GroundFog as ShaderType>::min_size().get());
    assert_eq!(span, 272);
}

/// What the pass binds in group 1 and what the shader declares there agree, binding by binding,
/// in kind: the uniform, the depth buffer (multisampled or not), the field and the overlay with
/// their samplers. `tests/fog_library.wesl` reads all six, which the default fragment does not.
#[test]
#[ignore = "resolves Bevy's shaders from the cargo registry"]
fn the_pass_binds_what_the_shader_declares() {
    use bevy::render::render_resource::{BindingType, BufferBindingType, SamplerBindingType};

    for multisampled in [false, true] {
        let (_, module) = passes(
            &test_shader("fog_library"),
            &pass_flags(multisampled, false),
        );
        let mut declared: Vec<(u32, &str)> = module
            .global_variables
            .iter()
            .filter_map(|(_, global)| {
                let binding = global
                    .binding
                    .as_ref()
                    .filter(|binding| binding.group == 1)?;
                let kind = match (&global.space, &module.types[global.ty].inner) {
                    (naga::AddressSpace::Uniform, _) => "uniform",
                    (
                        _,
                        naga::TypeInner::Image {
                            class: naga::ImageClass::Depth { multi: true },
                            ..
                        },
                    ) => "depth_multisampled",
                    (
                        _,
                        naga::TypeInner::Image {
                            class: naga::ImageClass::Depth { multi: false },
                            ..
                        },
                    ) => "depth",
                    (
                        _,
                        naga::TypeInner::Image {
                            class:
                                naga::ImageClass::Sampled {
                                    kind: naga::ScalarKind::Float,
                                    multi: false,
                                },
                            ..
                        },
                    ) => "texture",
                    (_, naga::TypeInner::Sampler { comparison: false }) => "sampler",
                    _ => "other",
                };
                Some((binding.binding, kind))
            })
            .collect();
        declared.sort_unstable();

        let bound: Vec<(u32, &str)> = fog_layout_entries(multisampled)
            .iter()
            .map(|entry| {
                let kind = match entry.ty {
                    BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        ..
                    } => "uniform",
                    BindingType::Texture {
                        sample_type: TextureSampleType::Depth,
                        multisampled: true,
                        ..
                    } => "depth_multisampled",
                    BindingType::Texture {
                        sample_type: TextureSampleType::Depth,
                        multisampled: false,
                        ..
                    } => "depth",
                    BindingType::Texture {
                        sample_type: TextureSampleType::Float { .. },
                        ..
                    } => "texture",
                    BindingType::Sampler(SamplerBindingType::Filtering) => "sampler",
                    _ => "other",
                };
                (entry.binding, kind)
            })
            .collect();
        assert_eq!(declared, bound, "multisampled: {multisampled}");
    }
}
