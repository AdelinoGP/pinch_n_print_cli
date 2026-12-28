//! Implementation of the `pnp_cli module new` subcommand.
//!
//! Scaffolds a new module project directory with the correct structure,
//! Cargo.toml, manifest template, and a passing test suite.
//! Extends the scaffold with `.cargo/config.toml` (WASM alias) and `README.md`.

use std::fmt;
use std::fs;
use std::path::Path;

use slicer_schema::{stage_by_id, STAGES};

/// The list of valid pipeline stages, derived from the shared
/// `slicer-schema` table so the CLI and the `#[slicer_module]` macro
/// cannot disagree on the supported stage set.
fn supported_stage_ids() -> Vec<&'static str> {
    STAGES.iter().map(|s| s.stage_id).collect()
}

/// Errors that can occur during scaffolding.
#[derive(Debug)]
pub enum NewError {
    /// Module name is not valid kebab-case.
    InvalidName(String),
    /// Stage is not one of the recognized pipeline stages.
    InvalidStage(String),
    /// The target directory already exists.
    DirectoryExists(String),
    /// An I/O error occurred while creating files.
    Io(std::io::Error),
}

impl fmt::Display for NewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NewError::InvalidName(name) => write!(
                f,
                "invalid module name '{name}': must be kebab-case (lowercase letters, digits, hyphens; \
                 must start with a letter, must not start or end with a hyphen, no consecutive hyphens)"
            ),
            NewError::InvalidStage(stage) => {
                write!(
                    f,
                    "unknown stage '{stage}'. Valid stages: {}",
                    supported_stage_ids().join(", ")
                )
            }
            NewError::DirectoryExists(path) => {
                write!(f, "directory '{path}' already exists")
            }
            NewError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for NewError {}

impl From<std::io::Error> for NewError {
    fn from(e: std::io::Error) -> Self {
        NewError::Io(e)
    }
}

/// Returns true if `name` is valid kebab-case for a module name.
///
/// Rules:
/// - Only lowercase ASCII letters, digits, and hyphens.
/// - Must start with a lowercase letter.
/// - Must not end with a hyphen.
/// - No consecutive hyphens.
/// - At least one character.
pub fn is_valid_module_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let bytes = name.as_bytes();
    // Must start with lowercase letter.
    if !bytes[0].is_ascii_lowercase() {
        return false;
    }
    // Must not end with hyphen.
    if bytes[bytes.len() - 1] == b'-' {
        return false;
    }
    // Only allowed characters, no consecutive hyphens.
    let mut prev_hyphen = false;
    for &b in bytes {
        if b == b'-' {
            if prev_hyphen {
                return false;
            }
            prev_hyphen = true;
        } else if b.is_ascii_lowercase() || b.is_ascii_digit() {
            prev_hyphen = false;
        } else {
            return false;
        }
    }
    true
}

/// Returns true if `stage` is one of the valid pipeline stages in the
/// shared schema (the single source of truth shared with
/// `#[slicer_module]`).
pub fn is_valid_stage(stage: &str) -> bool {
    stage_by_id(stage).is_some()
}

/// Execute the `pnp_cli module new` command, creating the module under `dir/<name>`.
///
/// This is the core implementation used by both the CLI entry point and tests.
pub fn execute_in(dir: &Path, name: &str, stage: &str) -> Result<(), NewError> {
    if !is_valid_module_name(name) {
        return Err(NewError::InvalidName(name.to_string()));
    }
    if !is_valid_stage(stage) {
        return Err(NewError::InvalidStage(stage.to_string()));
    }

    let base = dir.join(name);
    if base.exists() {
        return Err(NewError::DirectoryExists(name.to_string()));
    }

    // Create directory structure.
    fs::create_dir_all(base.join("src"))?;
    fs::create_dir_all(base.join("tests/fixtures"))?;

    // Write Cargo.toml.
    fs::write(base.join("Cargo.toml"), generate_cargo_toml(name))?;

    // Write module manifest.
    fs::write(
        base.join(format!("{name}.toml")),
        generate_manifest(name, stage),
    )?;

    // Write lib.rs.
    fs::write(base.join("src/lib.rs"), generate_lib_rs(name, stage))?;

    // Write basic.rs test.
    fs::write(base.join("tests/basic.rs"), generate_basic_test(name))?;

    // Write fixture JSON.
    fs::write(
        base.join("tests/fixtures/square_20mm.json"),
        generate_fixture_json(),
    )?;

    // Write .cargo/config.toml with the wasm build alias.
    let cargo_dir = base.join(".cargo");
    fs::create_dir_all(&cargo_dir).map_err(NewError::Io)?;
    fs::write(
        cargo_dir.join("config.toml"),
        "[alias]\nbuild-wasm = \"build --target wasm32-unknown-unknown --release\"\n",
    )
    .map_err(NewError::Io)?;

    // Write README.md with a short module-author intro.
    let name_underscore = name.replace('-', "_");
    let readme_text = format!(
        "# {}\n\n\
         ## Building\n\n\
         ```sh\n\
         cargo build-wasm\n\
         wasm-tools component new target/wasm32-unknown-unknown/release/{}.wasm -o target/slicer/{}.wasm\n\
         ```\n",
        name, name_underscore, name,
    );
    fs::write(base.join("README.md"), readme_text).map_err(NewError::Io)?;

    println!("Created module '{name}' with stage {stage}");
    println!("  {name}/Cargo.toml");
    println!("  {name}/{name}.toml");
    println!("  {name}/src/lib.rs");
    println!("  {name}/tests/basic.rs");
    println!("  {name}/tests/fixtures/square_20mm.json");
    println!("  {name}/.cargo/config.toml");
    println!("  {name}/README.md");

    Ok(())
}

/// Generate the Cargo.toml for a new module crate.
fn generate_cargo_toml(name: &str) -> String {
    let underscore_name = name.replace('-', "_");
    format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2021"

[lib]
name = "{underscore_name}"
# `rlib` is what lets the generated `tests/basic.rs` integration test import
# the crate; `cdylib` is the wasm component artifact the module ships.
crate-type = ["cdylib", "rlib"]

[dependencies]
slicer-sdk = {{ path = "../../crates/slicer-sdk", default-features = false }}
slicer-schema = {{ path = "../../crates/slicer-schema" }}
slicer-ir = {{ path = "../../crates/slicer-ir" }}
# Required by the `#[slicer_module]` macro's guest component export glue.
# The emitted `wit_bindgen::generate!` call is gated behind
# `#[cfg(feature = "wasm-guest")]` and is never expanded on native builds.
wit-bindgen = {{ version = "0.60.0", optional = true }}

[features]
default = ["native-host"]
native-host = ["slicer-sdk/native-host"]
wasm-guest = ["slicer-sdk/wasm-guest", "dep:wit-bindgen"]

[dev-dependencies]
slicer-sdk = {{ path = "../../crates/slicer-sdk", features = ["test"] }}
"#
    )
}

/// Generate the module manifest TOML.
fn generate_manifest(name: &str, stage: &str) -> String {
    // Precondition, kept for its panic: the stage must be in the canonical
    // table. Its columns are no longer read here — the qualified export below
    // is the only schema-derived value the manifest advertises.
    stage_by_id(stage).expect("is_valid_stage() already checked");
    let parallel_safe = stage != "PostPass::LayerFinalization";

    // Packet 164: every WASM stage owns a versioned per-stage package, and the
    // func is `run` for all of them — so the bare export name no longer
    // identifies a contract. Advertise the qualified spelling
    // (`slicer:<pkg>/<iface>@<ver>#run`), which does.
    let expected_export =
        slicer_schema::qualified_export_for_stage_id(stage).unwrap_or_else(|| {
            // Host-built-in stages (PrePass::PaintSegmentation, packet 97) have no
            // WIT contract; `module new` still scaffolds them, so keep the
            // scaffold honest rather than printing a misleading export.
            "(none — this stage is host-built-in and has no WIT export)".to_string()
        });

    format!(
        r#"# Generated by `pnp_cli module new`; metadata derived from slicer-schema.
# Expected WIT export for stage `{stage}`:
#   {expected_export}
# (the stage-specific export emitted by #[slicer_module])
[module]
id           = "com.example.{name}"
version      = "0.1.0"
display-name = "{display}"
description  = "A {stage} module"
author       = "developer"
license      = "MIT"
[stage]
id = "{stage}"

[ir-access]
reads  = []
writes = []

[claims]
holds    = []
requires = []

[compatibility]
incompatible-with = []
requires          = []
min-host-version  = "0.1.0"
min-ir-schema     = "1.0.0"
max-ir-schema     = "2.0.0"

[config.schema]

[hints]
estimated-ms-per-layer = 10
layer-parallel-safe    = {parallel_safe}
"#,
        display = display_name_from_kebab(name),
    )
}

/// Convert kebab-case name to a display name (title case).
fn display_name_from_kebab(name: &str) -> String {
    name.split('-')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(c) => {
                    let upper: String = c.to_uppercase().collect();
                    upper + chars.as_str()
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Default body expression for a stage method stub.
fn default_body_for_stage(stage: &str) -> &'static str {
    match stage {
        "PostPass::TextPostProcess" => "Ok(gcode_text.to_string())",
        _ => "Ok(())",
    }
}

/// Generate the lib.rs stub for the appropriate stage.
fn generate_lib_rs(name: &str, stage: &str) -> String {
    let underscore_name = name.replace('-', "_");
    let struct_name = struct_name_from_kebab(&underscore_name);
    let (trait_name, fn_name, fn_sig) = trait_info_for_stage(stage);
    let fn_body = default_body_for_stage(stage);

    format!(
        r#"//! {display} — a Pinch 'n Print module.

use slicer_sdk::prelude::*;

/// The main module struct.
pub struct {struct_name};

#[slicer_module]
impl {trait_name} for {struct_name} {{
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {{
        Ok(Self)
    }}

    {fn_sig} {{
        {fn_body}
    }}
}}

#[cfg(test)]
mod tests {{
    use super::*;

    #[test]
    fn module_struct_exists() {{
        let _ = {struct_name};
    }}

    #[test]
    fn {fn_name}_succeeds() {{
        let _ = {struct_name};
    }}
}}
"#,
        display = display_name_from_kebab(name),
    )
}

/// Convert underscore_name to PascalCase struct name.
fn struct_name_from_kebab(underscore_name: &str) -> String {
    underscore_name
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(c) => {
                    let upper: String = c.to_uppercase().collect();
                    upper + chars.as_str()
                }
            }
        })
        .collect::<Vec<_>>()
        .join("")
}

/// Return (trait_name, fn_name, fn_signature) for a given stage.
fn trait_info_for_stage(stage: &str) -> (&'static str, &'static str, &'static str) {
    let fn_signature = stage_fn_signature(stage);
    match stage_by_id(stage) {
        Some(spec) => (spec.trait_name, spec.method, fn_signature),
        None => (
            "LayerModule",
            "run",
            "fn run(&self) -> Result<(), ModuleError>",
        ),
    }
}

/// The full method signature, keyed by stage id.
fn stage_fn_signature(stage: &str) -> &'static str {
    match stage {
        "Layer::AnchoredEvents" => "fn run_anchored_events(\n        &self,\n        _layer_index: u32,\n        _regions: &[SliceRegionView],\n        _collection: &mut LayerCollectionBuilder,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "Layer::Infill" => "fn run_infill(\n        &self,\n        _layer_index: u32,\n        _regions: &[SliceRegionView],\n        _paint: &PaintRegionLayerView,\n        _output: &mut InfillOutputBuilder,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "Layer::Perimeters" => "fn run_perimeters(\n        &self,\n        _layer_index: u32,\n        _regions: &[SliceRegionView],\n        _paint: &PaintRegionLayerView,\n        _output: &mut PerimeterOutputBuilder,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "Layer::PerimetersPostProcess" => "fn run_wall_postprocess(\n        &self,\n        _layer_index: u32,\n        _regions: &[PerimeterRegionView],\n        _output: &mut PerimeterOutputBuilder,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "Layer::InfillPostProcess" => "fn run_infill_postprocess(\n        &self,\n        _layer_index: u32,\n        _regions: &[PerimeterRegionView],\n        _prior_infill: &[InfillRegion],\n        _output: &mut InfillOutputBuilder,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "Layer::Support" => "fn run_support(\n        &self,\n        _layer_index: u32,\n        _regions: &[SliceRegionView],\n        _paint: &PaintRegionLayerView,\n        _output: &mut SupportOutputBuilder,\n        _collection: &mut LayerCollectionBuilder,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "Layer::SupportPostProcess" => "fn run_support_postprocess(\n        &self,\n        _layer_index: u32,\n        _regions: &[SliceRegionView],\n        _prior_support: &[slicer_ir::SupportEntry],\n        _support_queries: &slicer_sdk::views::SupportPlanView,\n        _output: &mut SupportOutputBuilder,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "Layer::PathOptimization" => "fn run_path_optimization(\n        &self,\n        _layer_index: u32,\n        _regions: &[PerimeterRegionView],\n        _output: &mut GcodeOutputBuilder,\n        _collection: &mut LayerCollectionBuilder,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "PrePass::MeshAnalysis" => "fn run_mesh_analysis(\n        &self,\n        _objects: &[ObjectId],\n        _output: &mut MeshAnalysisOutput,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "PrePass::LayerPlanning" => "fn run_layer_planning(\n        &self,\n        _objects: &[slicer_sdk::traits::LayerPlanningObject],\n        _output: &mut LayerPlanOutput,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "PrePass::PaintSegmentation" => "fn run_paint_segmentation(\n        &self,\n        _objects: &[PaintSegmentationObjectView],\n        _output: &mut PaintSegmentationOutput,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "PrePass::SeamPlanning" => "fn run_seam_planning(\n        &self,\n        _objects: &[MeshObjectView],\n        _layer_plan: &LayerPlanView,\n        _output: &mut SeamPlanningOutput,\n        _config: &ConfigView,\n        _region_input: &SeamPlanningView,\n    ) -> Result<(), ModuleError>",
        "PrePass::SliceTransform" => "fn run_slice_transform(\n        &self,\n        _objects: &[MeshObjectView],\n        _layer_plan: &LayerPlanView,\n        _output: &mut SlicePostProcessOutput,\n        _config: &ConfigView,\n        _regions: &SlicePostProcessView,\n    ) -> Result<(), ModuleError>",
        "PrePass::SlicePostProcess" => "fn run_prepass_slice_postprocess(\n        &self,\n        _objects: &[MeshObjectView],\n        _layer_plan: &LayerPlanView,\n        _output: &mut SlicePostProcessOutput,\n        _config: &ConfigView,\n        _regions: &SlicePostProcessView,\n    ) -> Result<(), ModuleError>",
        "PrePass::SupportGeometry" => "fn run_support_geometry(\n        &self,\n        _objects: &[MeshObjectView],\n        _layer_plan: &LayerPlanView,\n        _region_segmentation: &RegionSegmentationView,\n        _support_geometry: &SupportGeometryView,\n        _output: &mut SupportGeometryOutput,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "PostPass::LayerFinalization" => "fn run_finalization(\n        &self,\n        _layers: &[LayerCollectionView],\n        _output: &mut FinalizationOutputBuilder,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "PostPass::GCodePostProcess" => "fn run_gcode_postprocess(\n        &self,\n        _commands: &[GcodeCommand],\n        _output: &mut GcodeOutputBuilder,\n        _config: &ConfigView,\n    ) -> Result<(), ModuleError>",
        "PostPass::TextPostProcess" => "fn run_text_postprocess(\n        &self,\n        gcode_text: &str,\n        _config: &ConfigView,\n    ) -> Result<String, ModuleError>",
        _ => "fn run(&self) -> Result<(), ModuleError>",
    }
}

/// Generate the basic.rs test stub.
fn generate_basic_test(name: &str) -> String {
    let underscore_name = name.replace('-', "_");
    let struct_name = struct_name_from_kebab(&underscore_name);
    format!(
        r#"//! Basic tests for the {display} module.

use {underscore_name}::{struct_name};

#[test]
fn module_can_be_instantiated() {{
    let _module = {struct_name};
}}
"#,
        display = display_name_from_kebab(name),
    )
}

/// Generate a simple 20mm square SliceRegionView fixture as JSON.
fn generate_fixture_json() -> String {
    serde_json::json!({
        "object_id": "default",
        "region_id": 0,
        "z": 0.2,
        "effective_layer_height": 0.2,
        "contour": {
            "points": [
                {"x": 0, "y": 0},
                {"x": 200000, "y": 0},
                {"x": 200000, "y": 200000},
                {"x": 0, "y": 200000}
            ]
        },
        "holes": [],
        "infill_areas": [{
            "contour": {
                "points": [
                    {"x": 4000, "y": 4000},
                    {"x": 196000, "y": 4000},
                    {"x": 196000, "y": 196000},
                    {"x": 4000, "y": 196000}
                ]
            },
            "holes": []
        }],
        "has_nonplanar": false,
        "segment_annotations": []
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    //! Template-vs-compiled distinction: the tests below that touch a generated
    //! file check the *text* the `generate_*` helpers emit. They do not compile
    //! a scaffold; `tests/module_new_scaffold_compile_tdd.rs` owns that check,
    //! so a green run here proves the templates say what this file expects, and
    //! that target proves the emitted crates and their generated tests build.
    use super::*;

    #[test]
    fn valid_module_names() {
        assert!(is_valid_module_name("my-infill"));
        assert!(is_valid_module_name("tpms"));
        assert!(is_valid_module_name("a"));
        assert!(is_valid_module_name("my-cool-module2"));
        assert!(is_valid_module_name("x1"));
    }

    #[test]
    fn invalid_module_names() {
        assert!(!is_valid_module_name(""));
        assert!(!is_valid_module_name("-foo"));
        assert!(!is_valid_module_name("foo-"));
        assert!(!is_valid_module_name("foo--bar"));
        assert!(!is_valid_module_name("Foo"));
        assert!(!is_valid_module_name("foo_bar"));
        assert!(!is_valid_module_name("foo bar"));
        assert!(!is_valid_module_name("123"));
        assert!(!is_valid_module_name("1foo"));
        assert!(!is_valid_module_name("foo.bar"));
    }

    #[test]
    fn valid_stages() {
        for stage in supported_stage_ids() {
            assert!(is_valid_stage(stage), "stage '{stage}' should be valid");
        }
    }

    #[test]
    fn invalid_stages() {
        assert!(!is_valid_stage("Layer::Unknown"));
        assert!(!is_valid_stage("infill"));
        assert!(!is_valid_stage(""));
    }

    #[test]
    fn display_name_conversion() {
        assert_eq!(display_name_from_kebab("my-infill"), "My Infill");
        assert_eq!(display_name_from_kebab("tpms"), "Tpms");
        assert_eq!(display_name_from_kebab("a-b-c"), "A B C");
    }

    #[test]
    fn struct_name_conversion() {
        assert_eq!(struct_name_from_kebab("my_infill"), "MyInfill");
        assert_eq!(struct_name_from_kebab("tpms"), "Tpms");
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn cargo_toml_generation() {
        let toml = generate_cargo_toml("my-infill");
        assert!(toml.contains(r#"name = "my-infill""#));
        assert!(toml.contains(r#"name = "my_infill""#));
        assert!(toml.contains(r#"crate-type = ["cdylib", "rlib"]"#));
        assert!(toml.contains("slicer-sdk"));
        assert!(toml.contains(r#"slicer-schema = { path = "../../crates/slicer-schema" }"#));
        assert!(toml.contains(r#"slicer-ir = { path = "../../crates/slicer-ir" }"#));
        assert!(toml.contains(r#"wit-bindgen = { version = "0.60.0", optional = true }"#));
        assert!(toml.contains("wasm-guest = [\"slicer-sdk/wasm-guest\", \"dep:wit-bindgen\"]"));
        assert!(toml
            .contains(r#"slicer-sdk = { path = "../../crates/slicer-sdk", features = ["test"] }"#));
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn manifest_generation() {
        let manifest = generate_manifest("my-infill", "Layer::Infill");
        assert!(manifest.contains(r#"id           = "com.example.my-infill""#));
        assert!(manifest.contains(r#"id = "Layer::Infill""#));
        // Verify it's valid TOML.
        let parsed: Result<toml::Value, _> = toml::from_str(&manifest);
        assert!(parsed.is_ok(), "generated manifest must be valid TOML");
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn lib_rs_names_struct_and_stage_method() {
        for (name, stage, struct_name, method) in [
            ("my-infill", "Layer::Infill", "MyInfill", "run_infill"),
            ("wall-gen", "Layer::Perimeters", "WallGen", "run_perimeters"),
            (
                "mesh-tool",
                "PrePass::MeshAnalysis",
                "MeshTool",
                "run_mesh_analysis",
            ),
            (
                "gcode-fix",
                "PostPass::TextPostProcess",
                "GcodeFix",
                "run_text_postprocess",
            ),
        ] {
            let lib = generate_lib_rs(name, stage);
            let expected_struct = format!("pub struct {struct_name}");
            assert!(
                lib.contains(&expected_struct),
                "{name} ({stage}) must declare `{expected_struct}`, got:\n{lib}"
            );
            let expected_method = format!("fn {method}(");
            assert!(
                lib.contains(&expected_method),
                "{name} ({stage}) must declare `{expected_method}`, got:\n{lib}"
            );
        }
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn fixture_json_is_valid() {
        let json = generate_fixture_json();
        let parsed: Result<serde_json::Value, _> = serde_json::from_str(&json);
        assert!(parsed.is_ok(), "fixture JSON must be valid");
        let val = parsed.unwrap();
        assert_eq!(val["object_id"], "default");
        assert_eq!(val["z"], 0.2);
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn basic_test_generation() {
        let test = generate_basic_test("my-infill");
        assert!(test.contains("use my_infill::MyInfill"));
        assert!(test.contains("fn module_can_be_instantiated"));
    }

    // ── Generated skeleton correctness ──────────────────────────────────

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn lib_rs_uses_slicer_module_macro() {
        let lib = generate_lib_rs("my-infill", "Layer::Infill");
        assert!(
            lib.contains("#[slicer_module]"),
            "generated lib.rs must use #[slicer_module] attribute"
        );
        assert!(
            !lib.contains("TODO"),
            "generated lib.rs must not contain TODO placeholders"
        );
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn lib_rs_uses_prelude_import() {
        let lib = generate_lib_rs("my-infill", "Layer::Infill");
        assert!(
            lib.contains("use slicer_sdk::prelude::*;"),
            "generated lib.rs must import the SDK prelude"
        );
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn lib_rs_stage_families_use_their_sdk_trait() {
        // Literal (stage, trait) oracle kept independent of `STAGES`: a
        // schema-table edit must not silently rewrite what the template emits.
        for (stage, trait_name) in [
            ("Layer::Infill", "LayerModule"),
            ("Layer::Perimeters", "LayerModule"),
            ("Layer::PerimetersPostProcess", "LayerModule"),
            ("Layer::InfillPostProcess", "LayerModule"),
            ("Layer::Support", "LayerModule"),
            ("Layer::SupportPostProcess", "LayerModule"),
            ("Layer::PathOptimization", "LayerModule"),
            ("PrePass::MeshAnalysis", "PrepassModule"),
            ("PrePass::LayerPlanning", "PrepassModule"),
            ("PrePass::PaintSegmentation", "PrepassModule"),
            ("PostPass::LayerFinalization", "FinalizationModule"),
            ("PostPass::GCodePostProcess", "PostpassModule"),
            ("PostPass::TextPostProcess", "PostpassModule"),
        ] {
            let lib = generate_lib_rs("test-mod", stage);
            let expected_impl = format!("impl {trait_name} for TestMod");
            assert!(
                lib.contains(&expected_impl),
                "{stage} must emit `{expected_impl}`, got:\n{lib}"
            );
        }
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn lib_rs_has_from_config_constructor() {
        let lib = generate_lib_rs("my-infill", "Layer::Infill");
        assert!(
            lib.contains("fn from_config"),
            "generated lib.rs must include from_config constructor"
        );
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn lib_rs_text_postprocess_returns_string() {
        let lib = generate_lib_rs("text-pp", "PostPass::TextPostProcess");
        assert!(
            lib.contains("gcode_text.to_string()"),
            "TextPostProcess body must return the input string"
        );
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn manifest_finalization_forces_parallel_safe_false() {
        let manifest = generate_manifest("layer-fin", "PostPass::LayerFinalization");
        assert!(
            manifest.contains("layer-parallel-safe    = false"),
            "LayerFinalization manifest must set layer-parallel-safe = false"
        );
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn manifest_layer_stage_defaults_parallel_safe_true() {
        let manifest = generate_manifest("my-infill", "Layer::Infill");
        assert!(
            manifest.contains("layer-parallel-safe    = true"),
            "Layer stages should default to layer-parallel-safe = true"
        );
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn every_stage_produces_valid_manifest_toml() {
        for stage in supported_stage_ids() {
            let manifest = generate_manifest("test-mod", stage);
            let parsed: Result<toml::Value, _> = toml::from_str(&manifest);
            assert!(
                parsed.is_ok(),
                "manifest for stage '{stage}' must be valid TOML: {:?}",
                parsed.err()
            );
        }
    }

    // ── Schema-driven drift prevention ────────────────────────────────

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn every_generated_manifest_omits_the_legacy_world_key() {
        let legacy_key = format!("{}-{}", "wit", "world");
        for spec in STAGES {
            let manifest = generate_manifest("test-mod", spec.stage_id);
            let parsed: toml::Value = toml::from_str(&manifest).unwrap();
            assert!(
                parsed
                    .get("module")
                    .and_then(|m| m.get(legacy_key.as_str()))
                    .is_none(),
                "generated manifest for stage {} must omit the legacy key",
                spec.stage_id
            );
        }
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn every_generated_manifest_stage_id_matches_the_shared_schema() {
        for spec in STAGES {
            let manifest = generate_manifest("test-mod", spec.stage_id);
            let parsed: toml::Value = toml::from_str(&manifest).unwrap();
            let stage_id = parsed
                .get("stage")
                .and_then(|s| s.get("id"))
                .and_then(|v| v.as_str())
                .unwrap();
            assert_eq!(stage_id, spec.stage_id);
        }
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn generated_manifest_comments_advertise_schema_derived_exports() {
        // Asserting `contains(spec.wit_export)` was near-vacuous after packet
        // 164: `wit_export` is the bare `"run"` for every migrated stage (and
        // `""` for the host-built-in one), so it matched almost any text. Pin
        // the qualified spelling, which is the actual contract.
        let mut checked = 0;
        for spec in STAGES {
            let Some(qualified) = slicer_schema::qualified_export_for_stage_id(spec.stage_id)
            else {
                // PrePass::PaintSegmentation is host-built-in (packet 97).
                continue;
            };
            let manifest = generate_manifest("test-mod", spec.stage_id);
            assert!(
                manifest.contains(&qualified),
                "generated manifest for {} must advertise its qualified WIT \
                 export `{qualified}`, got:\n{manifest}",
                spec.stage_id,
            );
            checked += 1;
        }
        assert_eq!(
            checked, 17,
            "all 17 WASM-dispatched stages must be covered; a drop here means \
             the loop stopped exercising stages rather than the scaffold \
             getting better",
        );
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn generated_lib_rs_trait_name_matches_shared_schema() {
        for spec in STAGES {
            let lib = generate_lib_rs("test-mod", spec.stage_id);
            let expected_impl = format!("impl {} for TestMod", spec.trait_name);
            assert!(
                lib.contains(&expected_impl),
                "generated lib.rs for {} must impl {} (schema says so), got:\n{lib}",
                spec.stage_id,
                spec.trait_name
            );
        }
    }

    // test-quality: generated-source template check — template text is the product; does not prove the scaffold compiles
    #[test]
    fn generated_lib_rs_stage_method_matches_shared_schema() {
        for spec in STAGES {
            let lib = generate_lib_rs("test-mod", spec.stage_id);
            let expected_method = format!("fn {}(", spec.method);
            assert!(
                lib.contains(&expected_method),
                "generated lib.rs for {} must define `{expected_method}` (schema says so), got:\n{lib}",
                spec.stage_id,
            );
        }
    }

    // test-quality: defect witness — a STAGES id with no stage_fn_signature arm falls through to fn run(&self) (crates/pnp-cli/src/module_new.rs)
    #[test]
    fn scaffold_fallthrough_stages_defect_witness() {
        let missing: Vec<&str> = STAGES
            .iter()
            .filter(|spec| {
                !generate_lib_rs("test-mod", spec.stage_id)
                    .contains(&format!("fn {}(", spec.method))
            })
            .map(|spec| spec.stage_id)
            .collect();
        assert!(
            missing.is_empty(),
            "stage(s) fell through to `fn run(&self)` instead of their SDK trait method; add a \
             `stage_fn_signature` arm for: {missing:?}"
        );
    }

    #[test]
    fn valid_stage_set_matches_shared_schema_length() {
        assert_eq!(supported_stage_ids().len(), STAGES.len());
        for spec in STAGES {
            assert!(supported_stage_ids().contains(&spec.stage_id));
        }
    }
}
