//! `cargo xtask gen-config-docs`
//!
//! Regenerates the machine-derived sections of `docs/15_config_keys_reference.md`
//! so config-key defaults can never be hand-copied wrong again:
//!
//!   * **Module-owned config keys** — read directly from every
//!     `modules/core-modules/*/<name>.toml` `[config.schema.*]` table.
//!   * **Host-registered per-role speeds** — read from `docs/config/host-keys.toml`
//!     (which a slicer-runtime test locks to `FeedrateConfig::default()`).
//!   * **Deviations from OrcaSlicer** — generated keys whose numeric *or
//!     boolean* default differs from the matching key in
//!     `docs/ORCA_CONFIG_REFERENCE.md`. Booleans compare as 1/0 against the
//!     reference's `coBool` defaults, which are themselves written as 1/0.
//!
//! Each section lives between a `BEGIN GENERATED` / `END GENERATED` marker pair;
//! prose outside the markers is preserved.
//!
//! - default: rewrite the three generated blocks.
//! - `--check`: exit 1 if any block is out of date (CI guard).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// A config key destined for a generated table.
struct KeyRow {
    key: String,
    ty: String,
    default: String,
    /// Numeric default for Orca comparison, if the default is a number.
    default_num: Option<f64>,
    range: String,
    values: Option<String>,
    owner: String,
    /// Typed absolute base for percent-authored values
    /// (`RegistryEntry.base_key`), if the manifest declares one.
    base_key: Option<String>,
}

const MOD_BEGIN: &str =
    "<!-- BEGIN GENERATED: module-config-keys (cargo xtask gen-config-docs) -->";
const MOD_END: &str = "<!-- END GENERATED: module-config-keys -->";
const SPD_BEGIN: &str = "<!-- BEGIN GENERATED: host-speeds (cargo xtask gen-config-docs) -->";
const SPD_END: &str = "<!-- END GENERATED: host-speeds -->";
const DEV_BEGIN: &str = "<!-- BEGIN GENERATED: orca-deviations (cargo xtask gen-config-docs) -->";
const DEV_END: &str = "<!-- END GENERATED: orca-deviations -->";

/// The upstream reference snapshot every deviation is compared against.
/// Named as a workspace-relative path in errors so the message is portable and
/// greppable, independent of the checkout location.
const ORCA_REFERENCE_PATH: &str = "docs/ORCA_CONFIG_REFERENCE.md";

/// Format a TOML scalar default the way a reader expects (floats keep a decimal).
fn fmt_scalar(v: &toml::Value) -> Option<String> {
    match v {
        toml::Value::Integer(i) => Some(i.to_string()),
        toml::Value::Float(f) => Some(fmt_float(*f)),
        toml::Value::Boolean(b) => Some(b.to_string()),
        toml::Value::String(s) => {
            // Sanitize for a single markdown table cell: collapse newlines,
            // escape pipes, cap length (full value lives in the source file).
            let one = s
                .replace('\\', "\\\\")
                .replace(['\n', '\r'], "\\n")
                .replace('|', "\\|");
            let capped = if one.chars().count() > 48 {
                format!("{}…", one.chars().take(47).collect::<String>())
            } else {
                one
            };
            Some(format!("\"{capped}\""))
        }
        toml::Value::Array(items) => Some(if items.is_empty() {
            "[]".to_string()
        } else {
            "[…]".to_string()
        }),
        _ => None,
    }
}

fn fmt_float(f: f64) -> String {
    if f == f.trunc() && f.is_finite() {
        format!("{f:.1}")
    } else {
        format!("{f}")
    }
}

fn num_of(v: &toml::Value) -> Option<f64> {
    match v {
        toml::Value::Integer(i) => Some(*i as f64),
        toml::Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// The comparable form of a *default* value.
///
/// Widens [`num_of`] with booleans (`true` = 1, `false` = 0) because
/// `ORCA_CONFIG_REFERENCE.md` writes `coBool` defaults as `1`/`0`. Ranges keep
/// using [`num_of`]: `min`/`max` are never boolean.
fn default_num_of(v: &toml::Value) -> Option<f64> {
    match v {
        toml::Value::Boolean(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => num_of(v),
    }
}

fn fmt_range(min: Option<&toml::Value>, max: Option<&toml::Value>) -> String {
    match (min.and_then(num_of), max.and_then(num_of)) {
        (Some(lo), Some(hi)) => format!("[{}, {}]", fmt_float(lo), fmt_float(hi)),
        (Some(lo), None) => format!(">= {}", fmt_float(lo)),
        (None, Some(hi)) => format!("<= {}", fmt_float(hi)),
        (None, None) => "—".to_string(),
    }
}

/// Parse all module manifests into key rows (sorted by module, then key).
fn module_rows(ws: &Path) -> Result<Vec<KeyRow>, String> {
    let dir = ws.join("modules/core-modules");
    let mut module_dirs: Vec<_> = fs::read_dir(&dir)
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    module_dirs.sort();

    let mut rows = Vec::new();
    for mdir in module_dirs {
        let stem = mdir.file_name().unwrap().to_string_lossy().to_string();
        let manifest = mdir.join(format!("{stem}.toml"));
        if !manifest.exists() {
            continue;
        }
        let text = fs::read_to_string(&manifest)
            .map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
        let val: toml::Value = toml::from_str(&text)
            .map_err(|e| format!("parse error in {}: {e}", manifest.display()))?;
        let schema = match val
            .get("config")
            .and_then(|c| c.get("schema"))
            .and_then(|s| s.as_table())
        {
            Some(t) => t,
            None => continue,
        };
        let mut keys: Vec<_> = schema.iter().collect();
        keys.sort_by(|a, b| a.0.cmp(b.0));
        for (key, spec) in keys {
            let spec = match spec.as_table() {
                Some(t) => t,
                None => continue,
            };
            let ty = spec
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("?")
                .to_string();
            let default = spec
                .get("default")
                .and_then(fmt_scalar)
                .unwrap_or_else(|| "—".to_string());
            let default_num = spec.get("default").and_then(default_num_of);
            let range = fmt_range(spec.get("min"), spec.get("max"));
            let values = spec.get("values").and_then(|v| v.as_array()).map(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_str())
                    .collect::<Vec<_>>()
                    .join("|")
            });
            let base_key = spec
                .get("base_key")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            rows.push(KeyRow {
                key: key.clone(),
                ty,
                default,
                default_num,
                range,
                values,
                owner: stem.clone(),
                base_key,
            });
        }
    }
    Ok(rows)
}

/// Infer a display type from a TOML scalar default.
fn infer_type(v: &toml::Value) -> &'static str {
    match v {
        toml::Value::Integer(_) => "int",
        toml::Value::Float(_) => "float",
        toml::Value::Boolean(_) => "bool",
        toml::Value::String(_) => "string",
        // List-valued host rows (`[host_runtime.post_process]`): the element
        // type is not recoverable from the TOML shape alone, so the row reads
        // `list` rather than the declared wire type.
        toml::Value::Array(_) => "list",
        _ => "?",
    }
}

/// Parse one `[<table>]` of `docs/config/host-keys.toml` into key rows.
fn host_table_rows(val: &toml::Value, table: &str, owner: &str) -> Result<Vec<KeyRow>, String> {
    let entries = match val.get(table).and_then(|t| t.as_table()) {
        Some(t) => t,
        None => return Ok(Vec::new()),
    };
    let mut keys: Vec<_> = entries.iter().collect();
    keys.sort_by(|a, b| a.0.cmp(b.0));
    let mut rows = Vec::new();
    for (key, spec) in keys {
        let spec = spec
            .as_table()
            .ok_or_else(|| format!("[{table}.{key}] must be a table"))?;
        let default_v = spec
            .get("default")
            .ok_or_else(|| format!("[{table}.{key}] missing default"))?;
        let mut range = spec
            .get("range")
            .and_then(|v| v.as_str())
            .unwrap_or("—")
            .to_string();
        if let Some(note) = spec.get("note").and_then(|v| v.as_str()) {
            range = format!("{range} ({note})");
        }
        // A per-entry `owner` overrides the table default (keys in one table can
        // come from different consumer structs).
        let entry_owner = spec
            .get("owner")
            .and_then(|v| v.as_str())
            .unwrap_or(owner)
            .to_string();
        rows.push(KeyRow {
            key: key.clone(),
            ty: spec
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| infer_type(default_v))
                .to_string(),
            default: fmt_scalar(default_v).unwrap_or_else(|| "—".to_string()),
            default_num: default_num_of(default_v),
            range,
            values: None,
            owner: entry_owner,
            base_key: spec
                .get("base_key")
                .and_then(|v| v.as_str())
                .map(str::to_owned),
        });
    }
    Ok(rows)
}

/// Parse all host-registered keys from `docs/config/host-keys.toml`.
fn host_rows(ws: &Path) -> Result<Vec<KeyRow>, String> {
    let path = ws.join("docs/config/host-keys.toml");
    let text =
        fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let val: toml::Value =
        toml::from_str(&text).map_err(|e| format!("parse error in {}: {e}", path.display()))?;
    let mut rows = host_table_rows(&val, "speeds", "feedrate.rs::FeedrateConfig")?;
    rows.extend(host_table_rows(
        &val,
        "resolved_config",
        "resolved_config.rs::ResolvedConfig",
    )?);
    rows.extend(host_table_rows(&val, "host_runtime", "host config source")?);
    if rows.is_empty() {
        return Err(
            "host-keys.toml produced no rows ([speeds]/[resolved_config]/[host_runtime])"
                .to_string(),
        );
    }
    Ok(rows)
}

/// Parse the OrcaSlicer reference's 8-column tables into key -> numeric default.
///
/// A missing or zero-key snapshot is an error, not an empty map: rendering the
/// no-deviation sentence from "no reference data" is indistinguishable from
/// "every default matches upstream", which is exactly the false green this
/// fallible signature removes.
fn orca_defaults(ws: &Path) -> Result<BTreeMap<String, f64>, String> {
    let path = ws.join(ORCA_REFERENCE_PATH);
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("{ORCA_REFERENCE_PATH}: unable to read reference: {e}"))?;
    let mut map = BTreeMap::new();
    for line in text.lines() {
        // Rows look like: | "key" | UI label | coFloat | 60 | mm | mode | desc | ✅ |
        if !line.starts_with("| \"") {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() < 6 {
            continue;
        }
        let ty = parts[3].trim();
        if !ty.starts_with("co") {
            continue; // skip the secondary 3-column tables
        }
        let key = parts[1].trim().trim_matches('"').to_string();
        if let Ok(n) = parts[4].trim().parse::<f64>() {
            map.entry(key).or_insert(n); // first (canonical) table wins
        }
    }
    if map.is_empty() {
        return Err(format!(
            "{ORCA_REFERENCE_PATH}: parsed zero co* reference rows; a missing or non-numeric \
             reference is not \"no deviations\""
        ));
    }
    Ok(map)
}

fn render_table(rows: &[KeyRow], with_owner: bool, owner_header: &str) -> String {
    let mut s = String::new();
    if with_owner {
        s.push_str(&format!(
            "| Key | Type | Default | Range | Base key | {owner_header} |\n"
        ));
        s.push_str("|---|---|---|---|---|---|\n");
        for r in rows {
            let range = r
                .values
                .as_deref()
                .map(|values| format!("{} (values: {values})", r.range))
                .unwrap_or_else(|| r.range.clone());
            let base = r
                .base_key
                .as_deref()
                .map(|b| format!("base `{b}`"))
                .unwrap_or_else(|| "—".to_string());
            s.push_str(&format!(
                "| `{}` | {} | `{}` | {} | {} | `{}` |\n",
                r.key, r.ty, r.default, range, base, r.owner
            ));
        }
    } else {
        s.push_str("| Key | Type | Default | Range |\n");
        s.push_str("|---|---|---|---|\n");
        for r in rows {
            let range = r
                .values
                .as_deref()
                .map(|values| format!("{} (values: {values})", r.range))
                .unwrap_or_else(|| r.range.clone());
            s.push_str(&format!(
                "| `{}` | {} | `{}` | {} |\n",
                r.key, r.ty, r.default, range
            ));
        }
    }
    s
}

fn render_deviations(all: &[&KeyRow], orca: &BTreeMap<String, f64>) -> String {
    // (key, owner, ours, theirs) — owner disambiguates the same key name defined
    // by more than one source with different defaults (e.g. `inner_wall_speed`
    // is 45 in the perimeter modules and 60 in host FeedrateConfig).
    let mut rows: Vec<(String, String, String, String)> = Vec::new();
    for r in all {
        if let (Some(ours), Some(theirs)) = (r.default_num, orca.get(&r.key)) {
            if (ours - theirs).abs() > 1e-9 {
                rows.push((
                    r.key.clone(),
                    r.owner.clone(),
                    r.default.clone(),
                    fmt_float(*theirs),
                ));
            }
        }
    }
    rows.sort();
    rows.dedup();
    if rows.is_empty() {
        return "_No numeric default deviates from the OrcaSlicer reference._\n".to_string();
    }
    let mut s = String::new();
    s.push_str("| Key | Owner | Pinch 'n Print default | OrcaSlicer default |\n");
    s.push_str("|---|---|---|---|\n");
    for (k, owner, ours, theirs) in rows {
        s.push_str(&format!("| `{k}` | `{owner}` | `{ours}` | `{theirs}` |\n"));
    }
    s
}

/// Replace content between `begin`/`end` markers (inclusive of the block body).
fn splice(content: &str, begin: &str, end: &str, body: &str) -> Result<String, String> {
    let b = content
        .find(begin)
        .ok_or_else(|| format!("missing marker `{begin}` in doc 15"))?;
    let e = content
        .find(end)
        .ok_or_else(|| format!("missing marker `{end}` in doc 15"))?;
    if e < b {
        return Err(format!("marker `{end}` precedes `{begin}` in doc 15"));
    }
    Ok(format!(
        "{}{begin}\n{body}{end}{}",
        &content[..b],
        &content[e + end.len()..]
    ))
}

pub fn run(ws: &Path, check_only: bool) -> i32 {
    let doc_path = ws.join("docs/15_config_keys_reference.md");
    let doc = match fs::read_to_string(&doc_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!(
                "xtask gen-config-docs: cannot read {}: {e}",
                doc_path.display()
            );
            return 2;
        }
    };

    let modules = match module_rows(ws) {
        Ok(r) => r,
        Err(m) => {
            eprintln!("xtask gen-config-docs: {m}");
            return 2;
        }
    };
    let hosts = match host_rows(ws) {
        Ok(r) => r,
        Err(m) => {
            eprintln!("xtask gen-config-docs: {m}");
            return 2;
        }
    };
    let orca = match orca_defaults(ws) {
        Ok(map) => map,
        Err(e) => {
            eprintln!("xtask gen-config-docs: {e}");
            return 2;
        }
    };

    let all: Vec<&KeyRow> = modules.iter().chain(hosts.iter()).collect();

    let updated = {
        let mut d = doc.clone();
        let steps = [
            (MOD_BEGIN, MOD_END, render_table(&modules, true, "Module")),
            (SPD_BEGIN, SPD_END, render_table(&hosts, true, "Source")),
            (DEV_BEGIN, DEV_END, render_deviations(&all, &orca)),
        ];
        for (b, e, body) in steps {
            d = match splice(&d, b, e, &body) {
                Ok(s) => s,
                Err(m) => {
                    eprintln!("xtask gen-config-docs: {m}");
                    return 2;
                }
            };
        }
        d
    };

    let summary = format!(
        "{} module keys, {} host keys, {} Orca deviation(s)",
        modules.len(),
        hosts.len(),
        all.iter()
            .filter(|r| r
                .default_num
                .zip(orca.get(&r.key))
                .map(|(o, t)| (o - t).abs() > 1e-9)
                .unwrap_or(false))
            .count()
    );

    if check_only {
        if updated == doc {
            println!("OK: doc 15 generated sections current ({summary}).");
            0
        } else {
            eprintln!(
                "::error::docs/15_config_keys_reference.md generated sections are stale. \
                 Run `cargo xtask gen-config-docs` to regenerate."
            );
            1
        }
    } else if updated == doc {
        println!("doc 15 generated sections already current ({summary}).");
        0
    } else if let Err(e) = fs::write(&doc_path, updated) {
        eprintln!(
            "xtask gen-config-docs: cannot write {}: {e}",
            doc_path.display()
        );
        2
    } else {
        println!("Regenerated doc 15 sections ({summary}).");
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Fixture root with cleanup. Never gated on existence: a missing fixture
    /// must fail the test, not skip it.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock before unix epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "pnp-xtask-genconfigdocs-{tag}-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temporary test directory");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// One Orca reference row `orca_defaults` parses: `| "key" | label | coType |
    /// number | unit | mode | desc | … |`, matching `outer_wall_speed`'s 60.0.
    const MATCHING_ORCA_ROW: &str =
        "| \"outer_wall_speed\" | Outer wall speed | coFloat | 60 | mm/s | comAdvanced | … | ✅ |\n";

    fn matching_orca_map() -> BTreeMap<String, f64> {
        [("outer_wall_speed".to_string(), 60.0)]
            .into_iter()
            .collect()
    }

    /// Write every input `run` reads before the Orca arm, then build doc 15 with
    /// the module's own `splice` + `render_table` + `render_deviations` so all
    /// three generated blocks are byte-identical to what `run` recomputes.
    /// `reference` is the file content (`None` leaves it absent) and `orca` is
    /// the map used to render the deviation block.
    fn fixture(reference: Option<&str>, orca: &BTreeMap<String, f64>) -> TempDir {
        let temp = TempDir::new("fixture");
        fs::create_dir_all(temp.0.join("modules/core-modules")).expect("create module root");
        let config_dir = temp.0.join("docs/config");
        fs::create_dir_all(&config_dir).expect("create docs/config");
        fs::write(
            config_dir.join("host-keys.toml"),
            "[speeds]\nouter_wall_speed = { default = 60.0, range = \">= 0\" }\n",
        )
        .expect("write host keys");
        if let Some(content) = reference {
            fs::write(temp.0.join("docs/ORCA_CONFIG_REFERENCE.md"), content)
                .expect("write orca reference");
        }

        let modules = module_rows(&temp.0).expect("fixture module rows");
        let hosts = host_rows(&temp.0).expect("fixture host rows");
        let all: Vec<&KeyRow> = modules.iter().chain(hosts.iter()).collect();
        let doc =
            format!("{MOD_BEGIN}\n{MOD_END}\n\n{SPD_BEGIN}\n{SPD_END}\n\n{DEV_BEGIN}\n{DEV_END}\n");
        let doc = splice(
            &doc,
            MOD_BEGIN,
            MOD_END,
            &render_table(&modules, true, "Module"),
        )
        .expect("splice module block");
        let doc = splice(
            &doc,
            SPD_BEGIN,
            SPD_END,
            &render_table(&hosts, true, "Source"),
        )
        .expect("splice host block");
        let doc = splice(&doc, DEV_BEGIN, DEV_END, &render_deviations(&all, orca))
            .expect("splice deviation block");
        fs::write(temp.0.join("docs/15_config_keys_reference.md"), doc).expect("write doc 15");
        temp
    }

    /// AC-10: a missing reference snapshot must not render as "no deviations".
    /// The positive control — the same fixture with one matching `coFloat` row —
    /// proves every earlier `run` arm is satisfied, so exit 2 can only be the
    /// Orca arm.
    #[test]
    fn gen_config_docs_refuses_to_pass_on_a_missing_orca_reference() {
        let temp = fixture(None, &BTreeMap::new());
        let error = orca_defaults(&temp.0)
            .expect_err("an absent Orca reference must be an error, not an empty map");
        assert!(
            error.contains("docs/ORCA_CONFIG_REFERENCE.md"),
            "the error must name the reference file: {error}"
        );
        assert_eq!(
            run(&temp.0, true),
            2,
            "a missing Orca reference must refuse in --check mode"
        );

        let control = fixture(Some(MATCHING_ORCA_ROW), &matching_orca_map());
        assert_eq!(
            run(&control.0, true),
            0,
            "the same fixture with one matching reference row must be current"
        );
    }

    /// AC-N3: a present but zero-key reference map is a shape drift, not a
    /// result — it must not collapse into the no-deviation sentinel.
    #[test]
    fn gen_config_docs_distinguishes_absent_reference_from_no_deviations() {
        let non_co_reference =
            "| \"layer_height\" | Layer height | int | 0.2 | mm | comAdvanced | … | ✅ |\n";
        let temp = fixture(Some(non_co_reference), &BTreeMap::new());
        let error = orca_defaults(&temp.0)
            .expect_err("a reference with no co* rows parses to zero keys and must be an error");
        assert!(
            error.contains("docs/ORCA_CONFIG_REFERENCE.md"),
            "the error must name the reference file: {error}"
        );
        assert_eq!(
            run(&temp.0, true),
            2,
            "a reference with no co* rows parses to zero keys and must refuse"
        );
    }

    #[test]
    fn float_formatting_keeps_decimal_for_whole_numbers() {
        assert_eq!(fmt_float(60.0), "60.0");
        assert_eq!(fmt_float(37.5), "37.5");
        assert_eq!(fmt_float(0.0125), "0.0125");
    }

    #[test]
    fn range_formatting() {
        let lo = toml::Value::Float(0.0);
        let hi = toml::Value::Float(1.0);
        assert_eq!(fmt_range(Some(&lo), Some(&hi)), "[0.0, 1.0]");
        assert_eq!(fmt_range(Some(&lo), None), ">= 0.0");
        assert_eq!(fmt_range(None, None), "—");
    }

    #[test]
    fn splice_replaces_block() {
        let doc = format!("a\n{MOD_BEGIN}\nold\n{MOD_END}\nb\n");
        let out = splice(&doc, MOD_BEGIN, MOD_END, "NEW\n").unwrap();
        assert!(out.contains(&format!("{MOD_BEGIN}\nNEW\n{MOD_END}")));
        assert!(!out.contains("old"));
    }

    #[test]
    fn deviations_flag_numeric_mismatch() {
        let rows = [KeyRow {
            key: "top_shell_layers".into(),
            ty: "int".into(),
            default: "3".into(),
            default_num: Some(3.0),
            range: "—".into(),
            values: None,
            owner: "host".into(),
            base_key: None,
        }];
        let refs: Vec<&KeyRow> = rows.iter().collect();
        let mut orca = BTreeMap::new();
        orca.insert("top_shell_layers".to_string(), 4.0);
        let table = render_deviations(&refs, &orca);
        assert!(table.contains("top_shell_layers"));
        assert!(table.contains("`3`"));
        assert!(table.contains("`4.0`"));
    }

    /// Regression (ticket 100): boolean defaults were invisible to the
    /// deviation gate because `num_of` returned `None` for them, so an
    /// on-by-default Pinch key never reported against an off-by-default Orca
    /// key. `default_num_of` maps `true`/`false` to 1/0 so they compare.
    #[test]
    fn deviations_flag_boolean_mismatch() {
        assert_eq!(default_num_of(&toml::Value::Boolean(true)), Some(1.0));
        assert_eq!(default_num_of(&toml::Value::Boolean(false)), Some(0.0));
        assert_eq!(num_of(&toml::Value::Boolean(true)), None);

        let rows = [KeyRow {
            key: "enable_prime_tower".into(),
            ty: "bool".into(),
            default: "true".into(),
            default_num: default_num_of(&toml::Value::Boolean(true)),
            range: "—".into(),
            values: None,
            owner: "wipe-tower".into(),
            base_key: None,
        }];
        let refs: Vec<&KeyRow> = rows.iter().collect();
        let mut orca = BTreeMap::new();
        orca.insert("enable_prime_tower".to_string(), 0.0);
        let table = render_deviations(&refs, &orca);
        assert!(table.contains("enable_prime_tower"));

        // ...and an agreeing boolean must render the real no-deviation body,
        // not an empty string (AC-11's exact-sentinel pin).
        let mut orca_agrees = BTreeMap::new();
        orca_agrees.insert("enable_prime_tower".to_string(), 1.0);
        assert_eq!(
            render_deviations(&refs, &orca_agrees),
            "_No numeric default deviates from the OrcaSlicer reference._\n"
        );
    }

    #[test]
    fn render_table_preserves_base_key() {
        let rows = [
            KeyRow {
                key: "support_line_width".into(),
                ty: "float_or_percent".into(),
                default: "0.0".into(),
                default_num: Some(0.0),
                range: ">= 0.0".into(),
                values: None,
                owner: "tree-support-planner".into(),
                base_key: Some("nozzle_diameter".into()),
            },
            KeyRow {
                key: "layer_height".into(),
                ty: "float".into(),
                default: "0.2".into(),
                default_num: Some(0.2),
                range: "—".into(),
                values: None,
                owner: "host".into(),
                base_key: None,
            },
        ];
        let table = render_table(&rows, true, "Module");
        assert!(table.contains("| Base key |"), "header must carry Base key");
        let support_line = table
            .lines()
            .find(|l| l.contains("`support_line_width`"))
            .expect("support row present");
        assert!(
            support_line.contains("base `nozzle_diameter`"),
            "populated base_key must render, got: {support_line}"
        );
        let plain_line = table
            .lines()
            .find(|l| l.contains("`layer_height`"))
            .expect("plain row present");
        assert!(
            plain_line.contains("| — |"),
            "absent base_key must render as —, got: {plain_line}"
        );
    }
}
