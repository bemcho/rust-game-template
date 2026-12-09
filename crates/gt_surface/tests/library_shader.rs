//! Compiles the library offline, the way Bevy's shader cache does (WESL imports and conditional
//! translation, the material's shader defs as feature flags), then validates the result with naga.
//! `tests/library.wesl` calls every function of the library, so each is checked in each variant. A WESL
//! error otherwise shows only when a game runs.
//!
//! The library imports no Bevy module, so this needs nothing from the cargo registry. It proves that the
//! library builds, not that it looks right.

use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;

use gt_surface::{PROCEDURAL, SHADER_LIBRARY, UNFILTERED};
use wesl::error::ResolveError;
use wesl::syntax::{ModulePath, PathOrigin};
use wesl::{CompileOptions, Resolver};

/// Serves the library's modules from the crate's sources and the test shader from its file.
struct Modules;

impl Resolver for Modules {
    fn resolve_source(&self, path: &ModulePath) -> Result<Cow<'_, str>, ResolveError> {
        let missing = |why: &str| ResolveError::ModuleNotFound(path.clone(), why.into());
        match &path.origin {
            PathOrigin::Package(package) if package == "gt_surface" => {
                let import = format!("gt_surface::{}", path.components.join("::"));
                SHADER_LIBRARY
                    .iter()
                    .find(|module| module.import == import)
                    .map(|module| Cow::Borrowed(module.source))
                    .ok_or_else(|| missing("not in SHADER_LIBRARY"))
            }
            PathOrigin::Absolute if path.components == ["tests", "library"] => {
                let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/library.wesl");
                fs::read_to_string(&file)
                    .map(Cow::Owned)
                    .map_err(|error| missing(&format!("{}: {error}", file.display())))
            }
            _ => Err(missing("not a module of the library or the test")),
        }
    }
}

/// Compiles `tests/library.wesl` with `flags` set, validates it and returns the WGSL.
fn check(flags: &[&str]) -> Result<String, String> {
    let mut options = CompileOptions {
        imports: true,
        condcomp: true,
        visibility: false,
        ..Default::default()
    };
    for flag in flags {
        options.features.flags.insert((*flag).into(), true.into());
    }
    let root = ModulePath {
        origin: PathOrigin::Absolute,
        components: vec!["tests".into(), "library".into()],
    };

    let wgsl = wesl::compile(&root, &options, &Modules)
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

/// The body of the compiled `shows`, whatever prefix the mangler gave it.
fn shows_body(wgsl: &str) -> &str {
    let start = wgsl
        .lines()
        .scan(0, |offset, line| {
            let at = *offset;
            *offset += line.len() + 1;
            Some((at, line))
        })
        .find(|(_, line)| line.starts_with("fn ") && line.contains("filter_shows("))
        .map(|(at, _)| at)
        .expect("the compiled library has `shows`");
    let rest = &wgsl[start..];
    &rest[..rest.find("\n}").unwrap_or(rest.len())]
}

#[test]
fn the_library_compiles_plain() {
    check(&[]).unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn the_library_compiles_procedural() {
    check(&[PROCEDURAL]).unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn the_library_compiles_unfiltered() {
    check(&[PROCEDURAL, UNFILTERED]).unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn the_unfiltered_control_keeps_every_feature() {
    let unfiltered = check(&[PROCEDURAL, UNFILTERED]).unwrap_or_else(|error| panic!("{error}"));
    let filtered = check(&[PROCEDURAL]).unwrap_or_else(|error| panic!("{error}"));

    let kept = shows_body(&unfiltered);
    assert!(kept.contains("return 1.0"), "{kept}");
    assert!(!kept.contains("smoothstep"), "{kept}");
    assert!(shows_body(&filtered).contains("smoothstep"));
}
