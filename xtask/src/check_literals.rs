use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::visit::Visit;
use syn::{
    Attribute, ExprStruct, Fields, File, ImplItem, Item, ItemImpl, ItemStruct, Meta, Token, Type,
    Visibility,
};
use walkdir::WalkDir;

pub(crate) struct Violation {
    file: String,
    line: usize,
    type_name: String,
}

#[derive(Clone, Copy)]
enum ScanMode {
    WholeFile,
    CfgTestOnly,
}

struct LiteralVisitor<'a> {
    file_label: &'a str,
    lines: Vec<&'a str>,
    mode: ScanMode,
    watch: &'a BTreeSet<String>,
    impl_targets: Vec<String>,
    cfg_test_depth: usize,
    violations: Vec<Violation>,
}

/// True when the item exists only in a test build: some `#[cfg]` attribute
/// carries a predicate that cannot hold unless `test` is set.
fn attrs_are_test_gated(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<Meta>()
                .map(|meta| meta_is_test_only(&meta))
                .unwrap_or(false)
    })
}

/// The `#[cfg]` predicate lattice: `test` is test-only; `all(..)` is test-only
/// when any nested predicate is; `any(..)` only when every nested predicate is
/// (and there is at least one); `cfg_attr` and name-value forms never are.
fn meta_is_test_only(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path.is_ident("test"),
        Meta::List(list) if list.path.is_ident("all") || list.path.is_ident("any") => {
            let Ok(nested) = list
                .parse_args_with(syn::punctuated::Punctuated::<Meta, Token![,]>::parse_terminated)
            else {
                return false;
            };
            if list.path.is_ident("all") {
                nested.iter().any(meta_is_test_only)
            } else {
                !nested.is_empty() && nested.iter().all(meta_is_test_only)
            }
        }
        Meta::List(_) | Meta::NameValue(_) => false,
    }
}

impl<'a> LiteralVisitor<'a> {
    fn in_scope(&self) -> bool {
        matches!(self.mode, ScanMode::WholeFile) || self.cfg_test_depth > 0
    }

    fn scan_macro_tokens(&mut self, tokens: TokenStream) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        for index in 0..tokens.len() {
            let TokenTree::Ident(ident) = &tokens[index] else {
                if let TokenTree::Group(group) = &tokens[index] {
                    self.scan_macro_tokens(group.stream());
                }
                continue;
            };

            if let Some(TokenTree::Group(group)) = tokens.get(index + 1) {
                if group.delimiter() == Delimiter::Brace {
                    let type_name = if ident == "Self" {
                        self.impl_targets.last().cloned()
                    } else {
                        Some(ident.to_string())
                    };
                    let has_top_level_rest = tokens_have_top_level_rest(group.stream());
                    if self.in_scope()
                        && !has_top_level_rest
                        && type_name
                            .as_deref()
                            .is_some_and(|name| self.watch.contains(name))
                    {
                        let line = ident.span().start().line;
                        if !has_waiver(&self.lines, line) {
                            self.violations.push(Violation {
                                file: self.file_label.to_owned(),
                                line,
                                type_name: type_name.expect("watched macro type name"),
                            });
                        }
                    }
                }
            }

            if let TokenTree::Group(group) = &tokens[index] {
                self.scan_macro_tokens(group.stream());
            }
        }
    }
}

impl<'ast> Visit<'ast> for LiteralVisitor<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        let is_cfg_test = matches!(self.mode, ScanMode::CfgTestOnly)
            && match item {
                Item::Const(item) => attrs_are_test_gated(&item.attrs),
                Item::Enum(item) => attrs_are_test_gated(&item.attrs),
                Item::ExternCrate(item) => attrs_are_test_gated(&item.attrs),
                Item::Fn(item) => attrs_are_test_gated(&item.attrs),
                Item::ForeignMod(item) => attrs_are_test_gated(&item.attrs),
                Item::Impl(item) => attrs_are_test_gated(&item.attrs),
                Item::Macro(item) => attrs_are_test_gated(&item.attrs),
                Item::Mod(item) => attrs_are_test_gated(&item.attrs),
                Item::Static(item) => attrs_are_test_gated(&item.attrs),
                Item::Struct(item) => attrs_are_test_gated(&item.attrs),
                Item::Trait(item) => attrs_are_test_gated(&item.attrs),
                Item::TraitAlias(item) => attrs_are_test_gated(&item.attrs),
                Item::Type(item) => attrs_are_test_gated(&item.attrs),
                Item::Union(item) => attrs_are_test_gated(&item.attrs),
                Item::Use(item) => attrs_are_test_gated(&item.attrs),
                _ => false,
            };
        if is_cfg_test {
            self.cfg_test_depth += 1;
        }
        syn::visit::visit_item(self, item);
        if is_cfg_test {
            self.cfg_test_depth -= 1;
        }
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let is_cfg_test = matches!(self.mode, ScanMode::CfgTestOnly)
            && match item {
                ImplItem::Const(item) => attrs_are_test_gated(&item.attrs),
                ImplItem::Fn(item) => attrs_are_test_gated(&item.attrs),
                ImplItem::Type(item) => attrs_are_test_gated(&item.attrs),
                ImplItem::Macro(item) => attrs_are_test_gated(&item.attrs),
                _ => false,
            };
        if is_cfg_test {
            self.cfg_test_depth += 1;
        }
        syn::visit::visit_impl_item(self, item);
        if is_cfg_test {
            self.cfg_test_depth -= 1;
        }
    }

    fn visit_item_impl(&mut self, item: &'ast ItemImpl) {
        let target = match &*item.self_ty {
            Type::Path(type_path) => type_path
                .path
                .segments
                .last()
                .map(|segment| segment.ident.to_string()),
            _ => None,
        };
        let pushed = target.is_some();
        if let Some(target) = target {
            self.impl_targets.push(target);
        }
        syn::visit::visit_item_impl(self, item);
        if pushed {
            self.impl_targets.pop();
        }
    }

    fn visit_expr_struct(&mut self, expr: &'ast ExprStruct) {
        if self.in_scope() && expr.qself.is_none() && expr.rest.is_none() {
            let segment = expr.path.segments.last();
            let type_name = segment.map(|segment| segment.ident.to_string());
            let resolved = (type_name.as_deref() == Some("Self"))
                .then(|| self.impl_targets.last().cloned())
                .flatten()
                .or(type_name.clone());
            if let Some(type_name) = resolved {
                let line = expr.brace_token.span.open().start().line;
                if self.watch.contains(&type_name) && !has_waiver(&self.lines, line) {
                    self.violations.push(Violation {
                        file: self.file_label.to_owned(),
                        line,
                        type_name,
                    });
                }
            }
        }
        syn::visit::visit_expr_struct(self, expr);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.scan_macro_tokens(mac.tokens.clone());
    }
}

fn tokens_have_top_level_rest(tokens: TokenStream) -> bool {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    tokens.windows(2).any(|pair| {
        matches!((&pair[0], &pair[1]), (TokenTree::Punct(first), TokenTree::Punct(second))
            if first.as_char() == '.' && second.as_char() == '.')
    })
}

fn has_waiver(lines: &[&str], line_1based: usize) -> bool {
    let end = line_1based
        .saturating_sub(1)
        .min(lines.len().saturating_sub(1));
    let start = end.saturating_sub(1);
    (start..=end).any(|index| {
        lines[index]
            .split_once("// exhaustive:")
            .is_some_and(|(_, reason)| !reason.trim().is_empty())
    })
}

fn scan_source(
    file_label: &str,
    src: &str,
    mode: ScanMode,
    watch: &BTreeSet<String>,
) -> Result<Vec<Violation>, String> {
    // An unparseable file contributes no findings, so the caller must be able
    // to tell "read, found nothing" from "could not read". The label rides in
    // the payload so the caller can print one line per unreadable file.
    let file = syn::parse_file(src).map_err(|error| format!("{file_label}: {error}"))?;
    let mut visitor = LiteralVisitor {
        file_label,
        lines: src.lines().collect(),
        mode,
        watch,
        impl_targets: Vec::new(),
        cfg_test_depth: 0,
        violations: Vec::new(),
    };
    visitor.visit_file(&file);
    Ok(visitor.violations)
}

struct WatchlistVisitor {
    names: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for WatchlistVisitor {
    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        if matches!(item.vis, Visibility::Public(_))
            && matches!(&item.fields, Fields::Named(fields) if fields.named.len() >= 5)
        {
            self.names.insert(item.ident.to_string());
        }
        syn::visit::visit_item_struct(self, item);
    }
}

fn collect_watchlist(file: &File) -> BTreeSet<String> {
    let mut visitor = WatchlistVisitor {
        names: BTreeSet::new(),
    };
    visitor.visit_file(file);
    visitor.names
}

fn watchlist_from_source(source: &str) -> Result<BTreeSet<String>, syn::Error> {
    syn::parse_file(source).map(|file| collect_watchlist(&file))
}

fn derive_watchlist(ws: &Path) -> BTreeSet<String> {
    let mut watchlist = BTreeSet::new();
    let crates = ws.join("crates");
    let entries = match fs::read_dir(&crates) {
        Ok(entries) => entries,
        Err(error) => {
            eprintln!("xtask: cannot read {}: {error}", crates.display());
            return watchlist;
        }
    };

    for entry in entries.flatten() {
        let src = entry.path().join("src");
        if !src.is_dir() {
            continue;
        }
        for file in WalkDir::new(src).into_iter().filter_map(Result::ok) {
            if !file.file_type().is_file()
                || file.path().extension().and_then(|ext| ext.to_str()) != Some("rs")
            {
                continue;
            }
            let path = file.path();
            match fs::read_to_string(path) {
                Ok(source) => match watchlist_from_source(&source) {
                    Ok(names) => watchlist.extend(names),
                    Err(error) => eprintln!("xtask: cannot parse {}: {error}", path.display()),
                },
                Err(error) => eprintln!("xtask: cannot read {}: {error}", path.display()),
            }
        }
    }
    watchlist
}

fn normalized_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn matches_filter(relative: &Path, filter: &str) -> bool {
    let relative = normalized_path(relative);
    let filter = filter.replace('\\', "/").trim_matches('/').to_owned();
    relative == filter || relative.starts_with(&(filter + "/"))
}

fn collect_enforced_files(ws: &Path, filters: &[String]) -> Vec<(PathBuf, ScanMode)> {
    let mut files = Vec::new();
    let mut collect_scope = |root: PathBuf, mode: ScanMode| {
        if !root.is_dir() {
            return;
        }
        for entry in WalkDir::new(root).into_iter().filter_map(Result::ok) {
            let path = entry.path();
            if !entry.file_type().is_file()
                || path.extension().and_then(|ext| ext.to_str()) != Some("rs")
            {
                continue;
            }
            let relative = path.strip_prefix(ws).unwrap_or(path);
            if filters.is_empty()
                || filters
                    .iter()
                    .any(|filter| matches_filter(relative, filter))
            {
                files.push((path.to_path_buf(), mode));
            }
        }
    };

    let crates = ws.join("crates");
    if let Ok(entries) = fs::read_dir(&crates) {
        for entry in entries.flatten() {
            let crate_dir = entry.path();
            collect_scope(crate_dir.join("tests"), ScanMode::WholeFile);
            collect_scope(crate_dir.join("benches"), ScanMode::WholeFile);
            collect_scope(crate_dir.join("src"), ScanMode::CfgTestOnly);
        }
    }

    let modules = ws.join("modules/core-modules");
    if let Ok(entries) = fs::read_dir(modules) {
        for entry in entries.flatten() {
            collect_scope(entry.path().join("tests"), ScanMode::WholeFile);
        }
    }

    files.sort_by_key(|(path, _)| normalized_path(path));
    files
}

pub(crate) fn run(ws: &Path, report: bool, path_filters: &[String]) -> i32 {
    run_with(ws, report, path_filters, &mut std::io::stdout())
}

/// `run` against an injected report writer. The gate's verdict and its evidence
/// share one channel, so a caller (or a unit test) can read exactly what the
/// gate reported without capturing stdio.
fn run_with(ws: &Path, report: bool, path_filters: &[String], out: &mut dyn std::io::Write) -> i32 {
    let watchlist = derive_watchlist(ws);
    let files = collect_enforced_files(ws, path_filters);
    if files.is_empty() {
        // A scan that saw nothing proves nothing; exit 0 here would be the
        // false green of a poisoned workspace root (perf-vs-orca ticket 71).
        let scope = if path_filters.is_empty() {
            String::from("no path filters")
        } else {
            format!("path filters {}", path_filters.join(", "))
        };
        eprintln!(
            "check-literals: error: scan collected zero files from workspace root {} ({scope}); \
             refusing to pass. If this root or path is not the checkout you meant, this xtask \
             binary may have been built in another checkout — purge its cached build units \
             (target/debug/xtask.exe, deps/xtask-*, .fingerprint/xtask-*) and rebuild.",
            ws.display()
        );
        return 1;
    }
    let mut violations = Vec::new();
    let mut unparseable: Vec<String> = Vec::new();
    for (path, mode) in &files {
        let relative = path.strip_prefix(ws).unwrap_or(path);
        let label = normalized_path(relative);
        match fs::read_to_string(path) {
            Ok(source) => match scan_source(&label, &source, *mode, &watchlist) {
                Ok(found) => violations.extend(found),
                Err(line) => unparseable.push(line),
            },
            Err(error) => eprintln!("xtask: cannot read {}: {error}", label),
        }
    }
    // A parse failure means the scan is incomplete, so neither the findings nor
    // a "0 violation(s)" summary would be an opinion about the tree. Refuse
    // before either is printed, and before the report-mode fallthrough.
    if !unparseable.is_empty() {
        for line in &unparseable {
            let _ = writeln!(out, "check-literals: error: cannot parse {line}");
        }
        return 1;
    }
    violations.sort_by(|left, right| left.file.cmp(&right.file).then(left.line.cmp(&right.line)));
    for violation in &violations {
        let _ = writeln!(
            out,
            "{}:{}: exhaustive literal of watched type `{}`",
            violation.file, violation.line, violation.type_name
        );
    }
    let files_with_violations = violations
        .iter()
        .map(|violation| violation.file.as_str())
        .collect::<BTreeSet<_>>()
        .len();
    let _ = writeln!(
        out,
        "check-literals: {} violation(s) in {} file(s) (watchlist: {} types)",
        violations.len(),
        files_with_violations,
        watchlist.len()
    );
    if violations.is_empty() || report {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{matches_filter, run, run_with, scan_source, watchlist_from_source, ScanMode};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock before unix epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "pnp-xtask-checkliterals-{tag}-{}-{nonce}",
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

    fn minimal_clean_workspace() -> TempDir {
        let temp = TempDir::new("fixture");
        let src = temp.0.join("crates").join("demo").join("src");
        let tests = temp.0.join("crates").join("demo").join("tests");
        fs::create_dir_all(&src).expect("create src dir");
        fs::create_dir_all(&tests).expect("create tests dir");
        fs::write(
            src.join("demo.rs"),
            "pub struct Watched {\n    a: u8, b: u8, c: u8, d: u8, e: u8,\n}\n",
        )
        .expect("write watched-type sample");
        fs::write(
            tests.join("demo.rs"),
            "#[test]\nfn adds() {\n    let two = 2;\n    assert_eq!(two + two, 4);\n}\n",
        )
        .expect("write clean test sample");
        temp
    }

    #[test]
    fn refuses_to_pass_when_enforced_scan_is_empty() {
        // No crates/ tree at all: the pre-guard behavior was exit 0 with
        // "0 violations / watchlist: 0 types" — the false green (ticket 71).
        let temp = TempDir::new("empty");
        assert_eq!(run(&temp.0, false, &[]), 1);
    }

    #[test]
    fn refuses_to_pass_when_path_filters_match_nothing() {
        let temp = minimal_clean_workspace();
        assert_eq!(run(&temp.0, false, &["crates/demo/nothing".to_string()]), 1);
    }

    #[test]
    fn minimal_clean_workspace_still_passes() {
        let temp = minimal_clean_workspace();
        assert_eq!(run(&temp.0, false, &[]), 0);
    }

    /// A workspace whose only enforced file is invalid Rust. It lives under
    /// `crates/<x>/tests/` (WholeFile scope) on purpose: `derive_watchlist`
    /// also parses `crates/*/src` and silently skips parse errors there, so a
    /// `src/` fixture would plant a second, out-of-scope unparseable file.
    fn unparseable_workspace() -> TempDir {
        let temp = TempDir::new("unparseable");
        let tests = temp.0.join("crates").join("demo").join("tests");
        fs::create_dir_all(&tests).expect("create tests dir");
        fs::write(tests.join("broken.rs"), "fn broken( {\n").expect("write unparseable sample");
        temp
    }

    /// AC-5: a file the scanner cannot parse contributes no findings — it must
    /// fail the gate instead of shrinking the scan silently.
    #[test]
    fn check_literals_refuses_to_pass_on_an_unparseable_file() {
        let temp = unparseable_workspace();
        let mut sink: Vec<u8> = Vec::new();
        let code = run_with(&temp.0, false, &[], &mut sink);
        let text = String::from_utf8(sink).expect("utf8 sink");
        assert_eq!(
            code, 1,
            "an unparseable enforced file must fail the gate: {text}"
        );
        assert_eq!(
            text.lines().count(),
            1,
            "exactly one refusal line, got {text:?}"
        );
        assert!(
            text.starts_with("check-literals: error: cannot parse crates/demo/tests/broken.rs: "),
            "the refusal must name the file: {text}"
        );
        assert!(
            !text.contains("0 violation(s)"),
            "a refusal must not report a clean summary: {text}"
        );
    }

    /// AC-N2 (check-literals half): `--report` changes the exit code for
    /// findings, not for a scan that could not read its input.
    #[test]
    fn report_mode_does_not_hide_an_unparseable_file() {
        let temp = unparseable_workspace();
        let mut sink: Vec<u8> = Vec::new();
        let code = run_with(&temp.0, true, &[], &mut sink);
        let text = String::from_utf8(sink).expect("utf8 sink");
        assert_eq!(
            code, 1,
            "report mode must not hide an unparseable file: {text}"
        );
        assert!(
            text.contains("check-literals: error: cannot parse crates/demo/tests/broken.rs: "),
            "report mode must still name the unparseable file: {text}"
        );
    }

    #[test]
    fn watchlist_includes_pub_ge5_named_structs_only() {
        let source = r#"
            pub struct Watched {
                a: u8,
                b: u8,
                c: u8,
                d: u8,
                e: u8,
            }

            pub(crate) struct CrateVisible {
                a: u8,
                b: u8,
                c: u8,
                d: u8,
                e: u8,
                f: u8,
            }

            pub struct Tuple(u8, u8, u8, u8, u8, u8);

            pub struct TooSmall {
                a: u8,
                b: u8,
                c: u8,
                d: u8,
            }

            mod nested {
                pub struct NestedWatched {
                    a: u8,
                    b: u8,
                    c: u8,
                    d: u8,
                    e: u8,
                }
            }
        "#;

        let watchlist = watchlist_from_source(source).expect("fixture should parse");

        assert!(watchlist.contains("Watched"));
        assert!(watchlist.contains("NestedWatched"));
        assert!(!watchlist.contains("CrateVisible"));
        assert!(!watchlist.contains("Tuple"));
        assert!(!watchlist.contains("TooSmall"));
    }

    fn watched() -> BTreeSet<String> {
        ["Watched".to_owned()].into_iter().collect()
    }

    #[test]
    fn scan_passes_fru_and_waivered_literals() {
        let source = r#"
            struct Watched { a: u8, b: u8 }
            fn check(base: Watched) {
                let _ = Watched { a: 1, ..base };
                let _ = Watched { a: 1, b: 2 }; // exhaustive: intentional fixture
                // exhaustive: another intentional fixture
                let _ = Watched { a: 1, b: 2 };
            }
            impl Watched {
                fn make(base: Watched) -> Self { Self { a: 1, ..base } }
            }
        "#;

        assert!(
            scan_source("fixture.rs", source, ScanMode::WholeFile, &watched())
                .expect("scan fixture parses")
                .is_empty()
        );
    }

    #[test]
    fn scan_flags_exhaustive_watched_literals() {
        let source = "fn check() {\n    let _ = Watched { a: 1, b: 2 };\n}\n";
        let violations = scan_source("fixture.rs", source, ScanMode::WholeFile, &watched())
            .expect("scan fixture parses");

        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].line, 2);
        assert_eq!(violations[0].type_name, "Watched");
    }

    #[test]
    fn scan_flags_self_in_impl_blocks() {
        let source = r#"
            struct Watched { a: u8, b: u8 }
            struct Unwatched { a: u8, b: u8 }
            impl Watched {
                fn make() -> Self { Self { a: 1, b: 2 } }
            }
            impl Unwatched {
                fn make() -> Self { Self { a: 1, b: 2 } }
            }
        "#;
        let violations = scan_source("fixture.rs", source, ScanMode::WholeFile, &watched())
            .expect("scan fixture parses");

        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].type_name, "Watched");
    }

    #[test]
    fn scan_ignores_enum_variants_and_non_test_src() {
        let source = r#"
            enum SomeEnum { Variant { a: u8, b: u8 } }
            fn enum_variant() { let _ = SomeEnum::Variant { a: 1, b: 2 }; }
            fn outside() { let _ = Watched { a: 1, b: 2 }; }
            #[cfg(test)]
            mod tests {
                fn check() { let _ = Watched { a: 1, b: 2 }; }
            }
        "#;
        let violations = scan_source("fixture.rs", source, ScanMode::CfgTestOnly, &watched())
            .expect("scan fixture parses");

        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].type_name, "Watched");
    }

    #[test]
    fn scan_flags_cfg_test_fn_and_impl_items() {
        let source = r#"#[cfg(test)]
fn helper() -> Watched {
    Watched { a: 1, b: 2 }
}
#[cfg(test)]
impl Watched {
    fn make() -> Self {
        Self { a: 1, b: 2 }
    }
}
fn production() -> Watched {
    Watched { a: 1, b: 2 }
}
"#;
        let violations = scan_source("fixture.rs", source, ScanMode::CfgTestOnly, &watched())
            .expect("fixture parses");
        assert_eq!(violations.len(), 2);
        assert_eq!(violations[0].line, 3);
        assert_eq!(violations[0].type_name, "Watched");
        assert_eq!(violations[1].line, 8);
        assert_eq!(violations[1].type_name, "Watched");
    }

    /// MR-004: `#[cfg(test)]` on an associated item inside an ungated `impl`
    /// is handled by `LiteralVisitor::visit_impl_item`, not `visit_item`.
    /// Falsifies the impl-item gate: the test-gated assoc fn's literal is
    /// flagged, while the ungated production assoc fn in the same impl is not.
    #[test]
    fn scan_flags_cfg_test_assoc_fn_inside_ungated_impl() {
        let source = r#"impl Watched {
    #[cfg(test)]
    fn make() -> Self {
        Self { a: 1, b: 2 }
    }
    fn production() -> Self {
        Self { a: 1, b: 2 }
    }
}
"#;
        let violations = scan_source("fixture.rs", source, ScanMode::CfgTestOnly, &watched())
            .expect("fixture parses");
        assert_eq!(violations.len(), 1, "expected one violation");
        assert_eq!(violations[0].line, 4);
        assert_eq!(violations[0].type_name, "Watched");
    }

    #[test]
    fn scan_treats_cfg_all_test_as_test_scope_and_any_or_not_test_as_production() {
        let source = r#"#[cfg(all(test, feature = "host-algos"))]
mod t {
    fn f() -> Watched { Watched { a: 1, b: 2 } }
}
#[cfg(any(test, feature = "test"))]
mod p {
    fn f() -> Watched { Watched { a: 1, b: 2 } }
}
#[cfg(all(not(target_arch = "wasm32"), not(test)))]
fn q() -> Watched { Watched { a: 1, b: 2 } }
"#;
        let violations = scan_source("fixture.rs", source, ScanMode::CfgTestOnly, &watched())
            .expect("fixture parses");
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].line, 3);
        assert_eq!(violations[0].type_name, "Watched");
    }

    #[test]
    fn scan_ignores_ungated_production_items() {
        let source = r#"pub fn make() -> Watched { Watched { a: 1, b: 2 } }
impl Watched { pub fn build() -> Self { Self { a: 1, b: 2 } } }
fn bare() -> Watched { Watched { a: 1, b: 2 } }
"#;
        let cfg_test = scan_source("fixture.rs", source, ScanMode::CfgTestOnly, &watched())
            .expect("fixture parses");
        assert_eq!(cfg_test.len(), 0, "gated scan must exempt production items");

        let whole_file = scan_source("fixture.rs", source, ScanMode::WholeFile, &watched())
            .expect("fixture parses");
        assert_eq!(
            whole_file.len(),
            3,
            "whole-file scan must see all three literals"
        );
        assert_eq!(whole_file[0].line, 1);
        assert_eq!(whole_file[1].line, 2);
        assert_eq!(whole_file[2].line, 3);
    }

    #[test]
    fn scan_requires_waiver_reason() {
        let source = "// exhaustive:   \nfn check() { let _ = Watched { a: 1, b: 2 }; }\n";
        let violations = scan_source("fixture.rs", source, ScanMode::WholeFile, &watched())
            .expect("scan fixture parses");

        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].line, 2);
    }

    #[test]
    fn scan_flags_macro_embedded_and_multisegment_literals() {
        let source = r#"fn check(base: Watched) {
    let _ = vec![Watched { a: 1, b: 2 }];
    assert_eq!(value, Watched { a: 1, b: 2 });
    let _ = slicer_ir::Watched { a: 1, b: 2 };
    let _ = vec![Watched { a: 1, ..base }];
}
"#;
        let violations = scan_source("fixture.rs", source, ScanMode::WholeFile, &watched())
            .expect("scan fixture parses");

        assert_eq!(violations.len(), 3);
        assert_eq!(violations[0].line, 2);
        assert_eq!(violations[1].line, 3);
        assert_eq!(violations[2].line, 4);
    }

    /// Locked blind spot: a top-level range `..` in a macro token tree is
    /// interpreted as struct-update rest, suppressing this exhaustive literal.
    #[test]
    fn scan_macro_range_blind_spot_documented() {
        let source = r#"fn check() {
    assert_eq!(value, Watched { field: 0..2 });
}
"#;
        let violations = scan_source("fixture.rs", source, ScanMode::WholeFile, &watched())
            .expect("scan fixture parses");

        assert_eq!(violations.len(), 0);
    }

    #[test]
    fn path_filter_is_component_aware_and_exempts_deeper_guest_tree() {
        assert!(matches_filter(
            std::path::Path::new("crates/slicer-ir/tests/foo.rs"),
            "crates/slicer-ir"
        ));
        assert!(!matches_filter(
            std::path::Path::new("crates/slicer-ir-extra/tests/foo.rs"),
            "crates/slicer-ir"
        ));
        assert!(!matches_filter(
            std::path::Path::new("crates/slicer-wasm-host/test-guests/foo/src/lib.rs"),
            "crates/slicer-wasm-host/src"
        ));
    }
}
