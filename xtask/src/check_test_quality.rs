//! `cargo xtask check-test-quality` — the false-green gate of `docs/22_test_quality.md`.
//!
//! Flags the mechanically detectable false-green test patterns (R1–R8) over
//! whole-file scopes: crate `tests/`, `benches/` and `src/` (the last scanned
//! whole-file, not just its inline `#[cfg(test)]` modules), every
//! `modules/core-modules/<module>/` tree, and `xtask/src/`. `vendor/**` and
//! `crates/*/test-guests/**` are excluded: the former is third-party source and
//! the latter holds no `#[test]` fn or `#[cfg(test)]` module. A legitimate weak
//! form is exempted by an inline `// test-quality: <reason>` waiver whose reason
//! names the protected surface, contract, or gate. Enforce mode (ADR-0065):
//! any finding fails the command; `--report` downgrades findings to exit 0.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Span, TokenTree};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{Expr, ExprField, ItemFn, Member, PathArguments, Stmt, Token};
use walkdir::WalkDir;

#[derive(Debug)]
pub(crate) struct Violation {
    file: String,
    line: usize,
    rule: &'static str,
    detail: String,
}

/// Single promotion point for enforce mode (ADR-0065), flipped by the
/// remediation program's final wave (row #28).
pub(crate) const TEST_QUALITY_ENFORCED: bool = true;

/// Waiver marker. A line containing `// test-quality: <non-empty reason>`
/// waives a violation on the line itself or the preceding line, mirroring
/// `check_literals`' `// exhaustive:` convention.
const WAIVER_MARK: &str = "// test-quality:";

struct TestVisitor<'a> {
    file_label: &'a str,
    lines: Vec<&'a str>,
    violations: Vec<Violation>,
    /// Stack of enclosing `fn` bodies. Whole-file scans cover crate test
    /// directories; helpers called from tests live here too, so a bare-return
    /// guard must be judged in the context of the fn that reaches it.
    fn_stack: Vec<FnContext>,
}

/// Per-`fn` state for the R3 fixture-skip rule. A silent-exit guard is an R3
/// finding when it sits in a `#[test]` fn and its condition mentions a fixture
/// lookup. The presence or absence of assertions elsewhere in the fn is not an
/// input: the canonical false green this rule catches asserts *after* the
/// guard, so the assertion count and the finding are independent.
#[derive(Default)]
struct FnContext {
    is_test: bool,
    /// `(line, condition-mentions-fixture)` for silent-exit guards (`if` arms
    /// and `let … else` diverge blocks), resolved when the fn closes.
    silent_exits: Vec<(usize, bool)>,
}
impl<'a> TestVisitor<'a> {
    fn push(&mut self, line: usize, rule: &'static str, detail: String) {
        self.violations.push(Violation {
            file: self.file_label.to_owned(),
            line,
            rule,
            detail,
        });
    }

    fn flag_if_unwaived(&mut self, line: usize, rule: &'static str, detail: String) {
        if !has_waiver(&self.lines, line) {
            self.push(line, rule, detail);
        }
    }

    /// Recursively scan macro token streams. `assert!`-family macros hide
    /// their contents from the AST (self-comparisons, sleeps, nested calls),
    /// so token-level inspection mirrors `check_literals::scan_macro_tokens`.
    fn scan_macro_tokens(&mut self, tokens: proc_macro2::TokenStream) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        self.scan_tokens(&tokens);
        for token in &tokens {
            if let TokenTree::Group(group) = token {
                self.scan_macro_tokens(group.stream());
            }
        }
    }

    /// Token-level pattern scan over one flat token slice.
    fn scan_tokens(&mut self, tokens: &[TokenTree]) {
        for index in 0..tokens.len() {
            match &tokens[index] {
                // R8: `thread :: sleep` token triple.
                TokenTree::Ident(ident)
                    if ident == "sleep"
                        && index >= 2
                        && matches!(&tokens[index - 1], TokenTree::Punct(p) if p.as_char() == ':')
                        && matches!(&tokens[index - 2], TokenTree::Ident(i) if i == "thread") =>
                {
                    self.flag_if_unwaived(
                        ident.span().start().line,
                        "R8",
                        "std::thread::sleep in test code (use a gated/bench target or an explicit join)".to_owned(),
                    );
                }
                // R1: self-comparison `x == x` — `==` lexes as two `=`
                // puncts, so the window is 4 tokens: ident, =, =, ident.
                // Suppressed when the right ident is preceded by `.`: a field
                // access (`.object_id == object_id`) compares a field to a
                // local of the same name, which is meaningful, not decorative.
                TokenTree::Ident(left)
                    if index + 3 < tokens.len()
                        && token_is_eq(&tokens[index + 1])
                        && matches!(&tokens[index + 2], TokenTree::Punct(p) if p.as_char() == '=')
                        && matches!(&tokens[index + 3], TokenTree::Ident(right) if right == left)
                        && (index == 0
                            || !matches!(&tokens[index - 1], TokenTree::Punct(p) if p.as_char() == '.')) =>
                {
                    self.flag_if_unwaived(
                        left.span().start().line,
                        "R1",
                        format!("self-comparison `{left} == {left}`"),
                    );
                }
                _ => {}
            }
        }
    }
}

fn token_text_is_true_lit(lit: &proc_macro2::Literal) -> bool {
    lit.to_string() == "true"
}

/// The path compared with itself when both operands of an `assert_eq!` are the
/// same plain path. Calls, method calls, fields, literals and generic paths are
/// deliberately not matched: `assert_eq!(run_once(), run_once())` is a
/// determinism pin. Unparseable argument lists are ignored.
fn self_compared_path(mac: &syn::Macro) -> Option<String> {
    let args = mac
        .parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated)
        .ok()?;
    let mut args = args.iter();
    let plain = |expr: &Expr| -> Option<Vec<String>> {
        let Expr::Path(path) = expr else {
            return None;
        };
        if path.qself.is_some() {
            return None;
        }
        path.path
            .segments
            .iter()
            .map(|s| matches!(s.arguments, PathArguments::None).then(|| s.ident.to_string()))
            .collect()
    };
    let left = plain(args.next()?)?;
    let right = plain(args.next()?)?;
    (left == right).then(|| left.join("::"))
}

/// Same as checking a macro's raw argument tokens for a single `true`
/// (`assert!(true)` → tokens = `true`).
fn group_is_single_true_stream(tokens: &proc_macro2::TokenStream) -> bool {
    let tokens: Vec<TokenTree> = tokens.clone().into_iter().collect();
    match tokens.as_slice() {
        [TokenTree::Ident(ident)] => ident == "true",
        [TokenTree::Literal(lit)] => token_text_is_true_lit(lit),
        _ => false,
    }
}

fn token_is_eq(token: &TokenTree) -> bool {
    // `==` lexes as two adjacent `=` puncts: joint-spacing first, glued to a
    // second `=` (which itself carries Alone spacing).
    matches!(token, TokenTree::Punct(p) if p.as_char() == '=' && p.spacing() == proc_macro2::Spacing::Joint)
}

impl<'ast> Visit<'ast> for TestVisitor<'_> {
    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        let is_test = item.attrs.iter().any(|attr| attr.path().is_ident("test"));
        self.fn_stack.push(FnContext {
            is_test,
            silent_exits: Vec::new(),
        });
        syn::visit::visit_item_fn(self, item);
        if let Some(ctx) = self.fn_stack.pop() {
            self.resolve_fn_context(ctx);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        match stmt {
            // R3: silent-exit `if` arm inside a `#[test]` fn; resolved at fn
            // close against the fixture mention and the waiver (docs/22 §2.6).
            Stmt::Expr(Expr::If(iff), None) => {
                if silent_exit_arm(&iff.then_branch) {
                    let line = iff.span().start().line;
                    let mentions = self.cond_mentions_fixture(iff.span());
                    if let Some(ctx) = self.fn_stack.last_mut() {
                        ctx.silent_exits.push((line, mentions));
                    }
                }
            }
            // R3: the same silent-exit predicate applied to a `let … else`
            // diverge block; reported at the `let`'s first line so a waiver on
            // a preceding line sits inside has_waiver's two-line window.
            Stmt::Local(local) => {
                let is_silent = local
                    .init
                    .as_ref()
                    .and_then(|init| init.diverge.as_ref())
                    .and_then(|(_, diverge)| match &**diverge {
                        Expr::Block(block) => Some(&block.block),
                        _ => None,
                    })
                    .is_some_and(silent_exit_arm);
                if is_silent {
                    let line = local.span().start().line;
                    let mention_span = local
                        .init
                        .as_ref()
                        .map(|init| init.expr.span())
                        .unwrap_or_else(|| local.span());
                    let mentions = self.cond_mentions_fixture(mention_span);
                    if let Some(ctx) = self.fn_stack.last_mut() {
                        ctx.silent_exits.push((line, mentions));
                    }
                }
            }
            // R8: sleep inside any crate test-scope code.
            Stmt::Expr(expr, _) => {
                if let Some(line) = find_sleep_call(expr) {
                    self.flag_if_unwaived(
                        line,
                        "R8",
                        "std::thread::sleep in test code (use a gated/bench target or an explicit join)".to_owned(),
                    );
                }
            }
            _ => {}
        }
        syn::visit::visit_stmt(self, stmt);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        // R1: `assert!(true)` — the macro path carries the name; the tokens
        // carry the argument. This form has no legitimate test meaning
        // (docs/22 §2.8).
        let name = mac
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        if name.starts_with("assert") && group_is_single_true_stream(&mac.tokens) {
            self.flag_if_unwaived(mac.span().start().line, "R1", "assert!(true)".to_owned());
        }
        // R1: `assert_eq!(X, X)` has no `==` token for the scan below to see.
        if name == "assert_eq" || name == "debug_assert_eq" {
            if let Some(path) = self_compared_path(mac) {
                self.flag_if_unwaived(
                    mac.span().start().line,
                    "R1",
                    format!("self-comparison `{path}` in {name}!"),
                );
            }
        }
        // Nested macros (e.g. a macro that itself expands to assertions) get
        // the token-level patterns (thread::sleep, self-comparison).
        self.scan_macro_tokens(mac.tokens.clone());
        syn::visit::visit_macro(self, mac);
    }

    fn visit_expr_binary(&mut self, bin: &'ast syn::ExprBinary) {
        if matches!(bin.op, syn::BinOp::Eq(_)) && expr_same_local(&bin.left, &bin.right) {
            self.flag_if_unwaived(
                bin.span().start().line,
                "R1",
                "self-comparison of the same local".to_owned(),
            );
        }
        syn::visit::visit_expr_binary(self, bin);
    }
}

/// An `if` arm that skips without saying anything a runner would see as
/// failure: a bare `return` preceded by nothing but print/log macros, or a
/// `continue` that logs first. A `continue` with no log is not matched: that is
/// the ordinary loop filter of a directory walk.
fn silent_exit_arm(block: &syn::Block) -> bool {
    let Some((last, before)) = block.stmts.split_last() else {
        return false;
    };
    let exits = match last {
        Stmt::Expr(Expr::Return(ret), _) => ret.expr.is_none(),
        Stmt::Expr(Expr::Continue(_), _) => !before.is_empty(),
        _ => false,
    };
    exits && before.iter().all(is_log_stmt)
}

fn is_log_stmt(stmt: &Stmt) -> bool {
    let path = match stmt {
        Stmt::Macro(mac) => &mac.mac.path,
        Stmt::Expr(Expr::Macro(mac), _) => &mac.mac.path,
        _ => return false,
    };
    path.segments.last().is_some_and(|segment| {
        matches!(
            segment.ident.to_string().as_str(),
            "eprintln" | "eprint" | "println" | "print" | "warn" | "info" | "debug" | "trace"
        )
    })
}

impl TestVisitor<'_> {
    /// Resolve R3 silent-exit guards when the enclosing fn closes: any
    /// silent-exit guard on a fixture-lookup condition inside a `#[test]` fn
    /// is a silent skip — the guard decides, before any coverage, whether the
    /// test runs, so a missing fixture reports green forever (docs/22 §2.6,
    /// CONTEXT.md **Loud skip**). A helper fn with the same guard is outside
    /// the rule's syntactic reach: absence-of-output guards like
    /// `assert_no_bundle_written` are ordinary negative-path control flow,
    /// not fixture gating.
    fn resolve_fn_context(&mut self, ctx: FnContext) {
        if !ctx.is_test {
            return;
        }
        for (line, mentions) in ctx.silent_exits {
            if mentions && !has_waiver(&self.lines, line) {
                self.push(
                    line,
                    "R3",
                    "silent fixture skip (if-arm or `let ... else` diverge block ending in bare `return`, or log then `continue`)"
                        .to_owned(),
                );
            }
        }
    }
}

impl TestVisitor<'_> {
    /// The fixture condition is recognized from the source text of the guard
    /// header (the parse tree's condition tokens are not re-rendered cheaply).
    /// The window is the span's start line and the line after it (1-based
    /// `L..=L+1`), never the line before — every in-tree calibration depends on
    /// that direction. Words: the fixture-lookup calls this codebase actually
    /// uses for optional fixtures.
    fn cond_mentions_fixture(&self, span: Span) -> bool {
        let start = span.start().line;
        let window: String = self
            .lines
            .get(start.saturating_sub(1)..=(start).min(self.lines.len().saturating_sub(1)))
            .map(|slice| slice.join(" ").to_ascii_lowercase())
            .unwrap_or_default();
        [
            "exists",
            "is_file",
            "fixture",
            "metadata",
            "try_open",
            "read_to_string",
        ]
        .iter()
        .any(|word| window.contains(word))
    }
}

/// Find a `std::thread::sleep(...)` / `thread::sleep(...)` call inside an
/// expression tree; return the first call's line. `sleep` is an associated
/// function, so this is an `Expr::Call` with a `...::sleep` path — never an
/// `ExprMethodCall`.
fn find_sleep_call(expr: &Expr) -> Option<usize> {
    struct SleepFinder(Option<usize>);
    impl<'ast> Visit<'ast> for SleepFinder {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            let is_thread_sleep = matches!(&*call.func, Expr::Path(p)
                if p.qself.is_none()
                    && p.path.segments.len() >= 2
                    && p.path.segments.last().is_some_and(|s| s.ident == "sleep")
                    && p.path.segments.iter().any(|s| s.ident == "thread"));
            if is_thread_sleep && self.0.is_none() {
                self.0 = Some(call.span().start().line);
            }
            syn::visit::visit_expr_call(self, call);
        }
    }
    let mut finder = SleepFinder(None);
    syn::visit::Visit::visit_expr(&mut finder, expr);
    finder.0
}

fn expr_same_local(left: &Expr, right: &Expr) -> bool {
    fn local_name(expr: &Expr) -> Option<String> {
        match expr {
            Expr::Path(p) if p.qself.is_none() => p.path.get_ident().map(|i| i.to_string()),
            Expr::Field(ExprField { base, member, .. }) => {
                let index = match member {
                    Member::Unnamed(u) => u.index.to_string(),
                    _ => return None,
                };
                Some(format!("{}#{}", local_name(base)?, index))
            }
            _ => None,
        }
    }
    match (local_name(left), local_name(right)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn has_waiver(lines: &[&str], line_1based: usize) -> bool {
    if lines.is_empty() {
        return false;
    }
    let end = line_1based.saturating_sub(1).min(lines.len() - 1);
    let start = end.saturating_sub(1);
    (start..=end).any(|index| {
        lines[index]
            .split_once(WAIVER_MARK)
            .is_some_and(|(_, reason)| !reason.trim().is_empty())
    })
}

struct TestFnCollector {
    names: Vec<(String, usize)>,
}

impl<'ast> Visit<'ast> for TestFnCollector {
    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        if item.attrs.iter().any(|attr| attr.path().is_ident("test")) {
            self.names.push((
                item.sig.ident.to_string(),
                item.sig.ident.span().start().line,
            ));
        }
        syn::visit::visit_item_fn(self, item);
    }
}

fn normalized_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn matches_filter(relative: &Path, filter: &str) -> bool {
    let relative = normalized_path(relative);
    let filter = filter.replace('\\', "/").trim_matches('/').to_owned();
    relative == filter || relative.starts_with(&(filter + "/"))
}

/// Whole-file scope: crate `tests/`, `benches/` and `src/`, every
/// `modules/core-modules/<module>/` tree (skipping `target/`), and `xtask/src/`.
/// `vendor/**` and `crates/*/test-guests/**` are deliberately outside.
fn collect_enforced_files(ws: &Path, filters: &[String]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut collect_scope = |root: PathBuf| {
        if !root.is_dir() {
            return;
        }
        for entry in WalkDir::new(root)
            .into_iter()
            .filter_entry(|entry| entry.file_name() != std::ffi::OsStr::new("target"))
            .filter_map(Result::ok)
        {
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
                files.push(path.to_path_buf());
            }
        }
    };

    let crates = ws.join("crates");
    if let Ok(entries) = fs::read_dir(&crates) {
        for entry in entries.flatten() {
            let crate_dir = entry.path();
            collect_scope(crate_dir.join("tests"));
            collect_scope(crate_dir.join("benches"));
            collect_scope(crate_dir.join("src"));
        }
    }

    let modules = ws.join("modules/core-modules");
    if let Ok(entries) = fs::read_dir(modules) {
        for entry in entries.flatten() {
            collect_scope(entry.path());
        }
    }

    collect_scope(ws.join("xtask/src"));

    files.sort_by_key(|p| normalized_path(p));
    files
}

fn scan_source(file_label: &str, src: &str) -> Result<Vec<Violation>, String> {
    // An unparseable file contributes no findings, so the caller must be able
    // to tell "read, found nothing" from "could not read". The label rides in
    // the payload so the caller can print one line per unreadable file.
    let file = syn::parse_file(src).map_err(|error| format!("{file_label}: {error}"))?;
    let lines: Vec<&str> = src.lines().collect();

    let mut visitor = TestVisitor {
        file_label,
        lines,
        violations: Vec::new(),
        fn_stack: Vec::new(),
    };
    visitor.visit_file(&file);

    let mut collector = TestFnCollector { names: Vec::new() };
    collector.visit_file(&file);

    // R6: duplicate test-fn name within one file (a file registered in two
    // targets is a Cargo-level fact; same-name-twice-in-one-file is the
    // syntactic proxy that cannot false-positive on module trees).
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut duplicates: Vec<(usize, String)> = Vec::new();
    for (name, line) in &collector.names {
        if !seen.insert(name.clone()) {
            duplicates.push((*line, name.clone()));
        }
    }
    for (line, name) in duplicates {
        visitor.flag_if_unwaived(
            line,
            "R6",
            format!("duplicate test-fn name `{name}` in one file"),
        );
    }

    visitor.violations.sort_by_key(|v| (v.line, v.rule));
    Ok(visitor.violations)
}

/// Why a scan produced no verdict. `NoFiles` is the poisoned-root case; the
/// `Debug` derive is load-bearing, because the existing self-tests call
/// `scan_violations(..).expect(..)` and `Result::expect` requires `E: Debug`.
#[derive(Debug, PartialEq, Eq)]
enum ScanFailure {
    NoFiles,
    Unparseable(Vec<String>),
}

/// Scan every collected file. `Err(ScanFailure::NoFiles)` means the scan
/// collected zero files: a poisoned workspace root or a path filter that
/// matches nothing. `Err(ScanFailure::Unparseable(..))` means at least one
/// enforced file could not be parsed, so the scan is incomplete. The caller
/// turns both into a loud refusal; neither is ever a green result.
fn scan_violations(ws: &Path, path_filters: &[String]) -> Result<Vec<Violation>, ScanFailure> {
    let files = collect_enforced_files(ws, path_filters);
    if files.is_empty() {
        return Err(ScanFailure::NoFiles);
    }
    let mut violations = Vec::new();
    let mut unparseable: Vec<String> = Vec::new();
    for path in &files {
        let relative = path.strip_prefix(ws).unwrap_or(path);
        let label = normalized_path(relative);
        match fs::read_to_string(path) {
            Ok(source) => match scan_source(&label, &source) {
                Ok(found) => violations.extend(found),
                Err(line) => unparseable.push(line),
            },
            Err(error) => eprintln!("xtask: cannot read {}: {error}", label),
        }
    }
    // A parse failure means the scan is incomplete, so neither the findings nor
    // a finding-count summary would be an opinion about the tree.
    if !unparseable.is_empty() {
        return Err(ScanFailure::Unparseable(unparseable));
    }
    violations.sort_by(|l, r| l.file.cmp(&r.file).then(l.line.cmp(&r.line)));
    Ok(violations)
}

pub(crate) fn run(ws: &Path, report: bool, path_filters: &[String]) -> i32 {
    run_with(ws, report, path_filters, &mut std::io::stdout())
}

/// `run` against an injected report writer. The gate's verdict and its evidence
/// share one channel, so a caller (or a unit test) can read exactly what the
/// gate reported without capturing stdio.
fn run_with(ws: &Path, report: bool, path_filters: &[String], out: &mut dyn std::io::Write) -> i32 {
    match scan_violations(ws, path_filters) {
        Ok(violations) => {
            for violation in &violations {
                let _ = writeln!(
                    out,
                    "{}:{}: {} {}",
                    violation.file, violation.line, violation.rule, violation.detail
                );
            }
            let files_with = violations
                .iter()
                .map(|v| v.file.as_str())
                .collect::<BTreeSet<_>>()
                .len();
            let _ = writeln!(
                out,
                "check-test-quality: {} finding(s) in {} file(s) [{} mode]",
                violations.len(),
                files_with,
                if TEST_QUALITY_ENFORCED {
                    "enforce"
                } else {
                    "report"
                }
            );
            if violations.is_empty() || report || !TEST_QUALITY_ENFORCED {
                0
            } else {
                1
            }
        }
        Err(ScanFailure::NoFiles) => {
            // A scan that saw nothing proves nothing; exit 0 here would be the
            // false green of a poisoned workspace root (perf-vs-orca ticket 71).
            // This guard fires in report mode too: report mode downgrades real
            // findings, never a missing scan.
            let scope = if path_filters.is_empty() {
                String::from("no path filters")
            } else {
                format!("path filters {}", path_filters.join(", "))
            };
            eprintln!(
                "check-test-quality: error: scan collected zero files from workspace root {} ({scope}); \
                 refusing to pass. If this root or path is not the checkout you meant, this xtask \
                 binary may have been built in another checkout — purge its cached build units \
                 (target/debug/xtask.exe, deps/xtask-*, .fingerprint/xtask-*) and rebuild.",
                ws.display()
            );
            1
        }
        Err(ScanFailure::Unparseable(lines)) => {
            // A parse failure means the scan is incomplete, so a finding count
            // would not be an opinion about the tree. Refuse before the
            // report/enforce fallthrough.
            for line in &lines {
                let _ = writeln!(out, "check-test-quality: error: cannot parse {line}");
            }
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{matches_filter, run, run_with, scan_source, scan_violations, ScanFailure};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock before unix epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "pnp-xtask-checktestquality-{tag}-{}-{nonce}",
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
        let tests = temp.0.join("crates").join("demo").join("tests");
        fs::create_dir_all(&tests).expect("create tests dir");
        fs::write(
            tests.join("demo.rs"),
            "#[test]\nfn adds() {\n    let two = 2;\n    assert_eq!(two + two, 4);\n}\n",
        )
        .expect("write clean test sample");
        temp
    }

    /// Write one unwaived `assert!(true)` at a workspace-relative path, creating
    /// the parent directories the scope walk needs.
    fn write_unwaived_assert(ws: &Path, relative: &str) {
        let path = ws.join(relative);
        fs::create_dir_all(path.parent().expect("fixture has a parent"))
            .expect("create fixture directory");
        fs::write(path, "#[test]\nfn scratch() { assert!(true); }\n").expect("write fixture");
    }

    #[test]
    fn refuses_to_pass_when_enforced_scan_is_empty_even_in_report_mode() {
        // No crates/ tree at all: the pre-guard behavior was exit 0 with
        // "0 findings" — the false green (ticket 71). Report mode downgrades
        // findings, never a missing scan.
        let temp = TempDir::new("empty");
        assert_eq!(run(&temp.0, true, &[]), 1);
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

    /// A workspace whose only enforced file is invalid Rust.
    fn unparseable_workspace() -> TempDir {
        let temp = TempDir::new("unparseable");
        let tests = temp.0.join("crates").join("demo").join("tests");
        fs::create_dir_all(&tests).expect("create tests dir");
        fs::write(tests.join("broken.rs"), "fn broken( {\n").expect("write unparseable sample");
        temp
    }

    /// AC-6: a file the scanner cannot parse contributes no findings — the scan
    /// must report `Unparseable` and the gate must fail, in both channels.
    #[test]
    fn check_test_quality_refuses_to_pass_on_an_unparseable_file() {
        let temp = unparseable_workspace();
        let failure = scan_violations(&temp.0, &[])
            .expect_err("an unparseable enforced file must fail the scan");
        let ScanFailure::Unparseable(lines) = failure else {
            panic!("expected ScanFailure::Unparseable, got {failure:?}");
        };
        assert_eq!(
            lines.len(),
            1,
            "one payload entry per unreadable file: {lines:?}"
        );
        assert!(
            lines[0].starts_with("crates/demo/tests/broken.rs: "),
            "the payload must carry `<label>: <error>`, got {:?}",
            lines[0]
        );

        let mut sink: Vec<u8> = Vec::new();
        let code = run_with(&temp.0, false, &[], &mut sink);
        let text = String::from_utf8(sink).expect("utf8 sink");
        assert_eq!(
            code, 1,
            "an unparseable enforced file must fail the gate: {text}"
        );
        let refusals: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("cannot parse"))
            .collect();
        assert_eq!(refusals.len(), 1, "exactly one refusal line: {text}");
        assert!(
            refusals[0].starts_with(
                "check-test-quality: error: cannot parse crates/demo/tests/broken.rs: "
            ),
            "the refusal must name the file: {text}"
        );
        assert!(
            text.contains(&lines[0]),
            "the sink must carry the same `<label>: <error>` payload as the scan: {text}"
        );
        assert!(
            !text.contains("finding(s)"),
            "a refusal must not report a finding summary: {text}"
        );
    }

    /// AC-N2 (check-test-quality half): `--report` downgrades findings, never a
    /// scan that could not read its input.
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
            text.contains("check-test-quality: error: cannot parse crates/demo/tests/broken.rs: "),
            "report mode must still name the unparseable file: {text}"
        );
    }

    #[test]
    fn scans_core_module_src_and_wit_guest_trees() {
        let temp = minimal_clean_workspace();
        write_unwaived_assert(&temp.0, "modules/core-modules/demo/src/lib.rs");
        write_unwaived_assert(&temp.0, "modules/core-modules/demo/wit-guest/src/lib.rs");

        let violations = scan_violations(&temp.0, &[]).expect("scope must collect files");
        assert_eq!(
            violations.len(),
            2,
            "module src and wit-guest trees must both be scanned: {violations:?}"
        );
        assert_eq!(run(&temp.0, false, &[]), 1);
    }

    #[test]
    fn scans_xtask_src_tree() {
        let temp = minimal_clean_workspace();
        write_unwaived_assert(&temp.0, "xtask/src/demo.rs");

        let violations = scan_violations(&temp.0, &[]).expect("scope must collect files");
        assert_eq!(
            violations.len(),
            1,
            "xtask/src must be scanned: {violations:?}"
        );
        assert_eq!(run(&temp.0, false, &[]), 1);
    }

    #[test]
    fn does_not_scan_vendor_tree() {
        let temp = minimal_clean_workspace();
        write_unwaived_assert(&temp.0, "vendor/demo/src/lib.rs");

        let violations = scan_violations(&temp.0, &[]).expect("clean fixture must be collected");
        assert!(
            violations.is_empty(),
            "vendor/** is outside the gate's scope: {violations:?}"
        );
        assert_eq!(run(&temp.0, false, &[]), 0);
    }

    #[test]
    fn enforce_mode_fails_on_unwaived_finding_and_report_mode_does_not() {
        let temp = minimal_clean_workspace();
        write_unwaived_assert(&temp.0, "crates/demo/tests/scratch.rs");

        assert_eq!(
            run(&temp.0, false, &[]),
            1,
            "enforce mode must fail on an unwaived finding"
        );
        assert_eq!(
            run(&temp.0, true, &[]),
            0,
            "report mode must downgrade the same finding to exit 0"
        );
    }

    #[test]
    fn flags_decorative_assert_true() {
        let src = r#"
            #[test]
            fn t() { assert!(true); }
        "#;
        let violations = scan_source("fixture.rs", src).expect("scan fixture parses");
        assert!(
            violations
                .iter()
                .any(|v| v.rule == "R1" && v.detail.contains("assert!(true)")),
            "expected R1, got {violations:?}"
        );
    }

    #[test]
    fn flags_self_comparison() {
        let src = r#"
            #[test]
            fn t() { let x = make(); assert!(x == x); }
        "#;
        let violations = scan_source("fixture.rs", src).expect("scan fixture parses");
        assert!(
            violations.iter().any(|v| v.rule == "R1"),
            "got {violations:?}"
        );
    }

    #[test]
    fn flags_silent_fixture_skip() {
        let src = r#"
            #[test]
            fn t() {
                if !fixture_path().exists() { return; }
                assert_eq!(run(fixture_path()), 1);
            }
        "#;
        let violations = scan_source("fixture.rs", src).expect("scan fixture parses");
        assert!(
            violations.iter().any(|v| v.rule == "R3"),
            "got {violations:?}"
        );
    }

    fn r3_lines(src: &str) -> Vec<usize> {
        scan_source("fixture.rs", src)
            .expect("scan fixture parses")
            .iter()
            .filter(|v| v.rule == "R3")
            .map(|v| v.line)
            .collect()
    }

    #[test]
    fn flags_logged_fixture_skip_return() {
        let src = r#"#[test]
fn t() {
    if !path.exists() {
        eprintln!("SKIP: {} not found", path.display());
        return;
    }
    assert_eq!(run(path), 1);
}
"#;
        assert_eq!(r3_lines(src), vec![3]);
    }

    #[test]
    fn flags_fixture_skip_continue() {
        let src = r#"#[test]
fn t() {
    for path in fixtures {
        if !path.exists() {
            eprintln!("SKIP: {} not found", path.display());
            continue;
        }
        assert_eq!(run(path), 1);
    }
}
"#;
        assert_eq!(r3_lines(src), vec![4]);
    }

    #[test]
    fn does_not_flag_loud_or_unrelated_early_exits() {
        // A loud arm, an arm doing real work, and a loop filter that has
        // nothing to do with a fixture are all ordinary control flow.
        let src = r#"#[test]
fn t() {
    if !path.exists() {
        panic!("fixture missing");
    }
    if !path.exists() {
        assert!(fallback_allowed());
        return;
    }
    if !path.exists() {
        generate(&path);
        return;
    }
    for tag in tags {
        if tag.is_empty() {
            println!("blank tag");
            continue;
        }
        assert!(tag.is_ascii());
    }
    for entry in entries {
        if !entry.join("Cargo.toml").exists() {
            continue;
        }
        assert!(has_manifest(entry));
    }
}
"#;
        assert_eq!(r3_lines(src), Vec::<usize>::new());
    }

    #[test]
    fn r3_fires_regardless_of_whether_the_fn_asserts() {
        // AC-7: the canonical false green asserts *after* the guard, so the
        // finding cannot depend on whether the enclosing fn asserts at all.
        // The no-assert fn pins the other direction: a per-fn assertion flag
        // cannot satisfy both fixtures.
        let asserting = r#"#[test]
fn t() {
    if !path.exists() { return; }
    assert_eq!(run(&fixture), 1);
}
"#;
        let non_asserting = r#"#[test]
fn t() {
    if !path.exists() { return; }
    println!("did not run the fixture");
}
"#;
        assert_eq!(r3_lines(asserting), vec![3]);
        assert_eq!(r3_lines(non_asserting), vec![3]);
    }

    #[test]
    fn flags_silent_fixture_skip_in_let_else() {
        let bare_return = r#"#[test]
fn t() {
    let Some(fixture) = load_fixture() else {
        eprintln!("SKIP: no fixture");
        return;
    };
    assert_eq!(run(&fixture), 1);
}
"#;
        assert_eq!(r3_lines(bare_return), vec![3]);

        let logged_continue = r#"#[test]
fn t() {
    for fixture in fixtures {
        let Some(fixture) = load_fixture() else {
            eprintln!("SKIP: no fixture");
            continue;
        };
        assert_eq!(run(&fixture), 1);
    }
}
"#;
        assert_eq!(r3_lines(logged_continue), vec![4]);
    }

    /// MR-007: the R3 detail must name both guard forms, because the same
    /// finding is emitted for an `if` arm and a `let ... else` diverge block.
    #[test]
    fn r3_detail_names_both_if_arm_and_let_else() {
        let src = r#"#[test]
fn t() {
    if !path.exists() { return; }
    let Some(fixture) = load_fixture() else { return; };
    assert_eq!(run(&fixture), 1);
}
"#;
        let violations = scan_source("fixture.rs", src).expect("scan fixture parses");
        let details: Vec<&str> = violations
            .iter()
            .filter(|v| v.rule == "R3")
            .map(|v| v.detail.as_str())
            .collect();
        assert_eq!(
            details.len(),
            2,
            "both guards must be R3 findings: {violations:?}"
        );
        for detail in details {
            assert!(
                detail.contains("if-arm") && detail.contains("`let ... else`"),
                "R3 detail must name both guard forms, got: {detail}"
            );
        }
    }

    #[test]
    fn let_else_finding_honours_the_two_line_waiver() {
        let waived = r#"#[test]
fn t() {
    // test-quality: intentional env-gated skip — FIXTURE_ROOT dispatch
    let Some(fixture) = load_fixture() else { return; };
    assert_eq!(run(&fixture), 1);
}
"#;
        assert_eq!(r3_lines(waived), Vec::<usize>::new());

        let distant_waiver = r#"// test-quality: intentional env-gated skip — FIXTURE_ROOT dispatch
#[test]
fn t() {
    let Some(fixture) = load_fixture() else { return; };
    assert_eq!(run(&fixture), 1);
}
"#;
        assert_eq!(r3_lines(distant_waiver), vec![4]);
    }

    #[test]
    fn does_not_flag_loud_or_unrelated_let_else_arms() {
        // Each negative names load_fixture() on the `let` line so the window's
        // fixture-mention test is true; only silent_exit_arm (or, for the
        // helper fn, the is_test gate) keeps it clean.
        let src = r#"#[test]
fn t() {
    let Some(x) = load_fixture() else { panic!("fixture missing") };
    let Some(p) = load_fixture() else { generate(&p); return; };
    for item in items {
        let Some(x) = load_fixture() else { continue; };
        assert_eq!(x, item);
    }
    let Some(x) = load_fixture() else { return Err(missing) };
    assert_eq!(x, 1);
}

fn helper() {
    let Some(fixture) = load_fixture() else { return; };
    assert_eq!(run(&fixture), 1);
}
"#;
        assert_eq!(r3_lines(src), Vec::<usize>::new());
    }

    #[test]
    fn flags_thread_sleep_in_test() {
        let src = r#"
            #[test]
            fn t() { std::thread::sleep(std::time::Duration::from_millis(1)); }
        "#;
        let violations = scan_source("fixture.rs", src).expect("scan fixture parses");
        assert!(
            violations.iter().any(|v| v.rule == "R8"),
            "got {violations:?}"
        );
    }

    #[test]
    fn flags_duplicate_test_names_in_file() {
        let src = r#"
            #[test] fn same() { assert_eq!(1, 1); }
            #[test] fn same() { assert_eq!(2, 2); }
        "#;
        let violations = scan_source("fixture.rs", src).expect("scan fixture parses");
        assert!(
            violations.iter().any(|v| v.rule == "R6"),
            "got {violations:?}"
        );
    }

    #[test]
    fn does_not_flag_real_assertions() {
        let src = r#"
            #[test]
            fn t() {
                let v = produce();
                assert_eq!(v.len(), 3, "three segments expected");
                assert!(v.iter().all(|x| *x > 0));
            }
        "#;
        assert!(scan_source("fixture.rs", src)
            .expect("scan fixture parses")
            .is_empty());
    }

    #[test]
    fn waiver_requires_reason() {
        let src = r#"
            #[test]
            fn t() { assert!(true); } // test-quality:
        "#;
        let violations = scan_source("fixture.rs", src).expect("scan fixture parses");
        assert!(
            violations.iter().any(|v| v.rule == "R1"),
            "got {violations:?}"
        );
    }

    #[test]
    fn waiver_on_preceding_line_applies() {
        let src = r#"
            #[test]
            fn t() {
                // test-quality: compile witness — sole compile check of prelude::Everything
                let _ = prelude::Everything;
            }
        "#;
        let violations = scan_source("fixture.rs", src).expect("scan fixture parses");
        assert!(violations.iter().all(|v| v.rule != "R1"));
        // The bare-expression body still triggers R4-free scan: no assert-like
        // statement exists but this waiver covers the witness form; R4 is a
        // per-fn rule and the witness marker line is the waiver carrier.
    }

    #[test]
    fn flags_assert_eq_path_self_comparison() {
        for body in [
            "assert_eq!(StepLengthUnit::Inch, StepLengthUnit::Inch);",
            "assert_eq!(x, x);",
            "debug_assert_eq!(x, x, \"with a message {}\", 1);",
        ] {
            let src = format!("#[test]\nfn t() {{ {body} }}");
            let violations = scan_source("fixture.rs", &src).expect("scan fixture parses");
            assert!(
                violations.iter().any(|v| v.rule == "R1"),
                "{body}: got {violations:?}"
            );
        }
    }

    #[test]
    fn does_not_flag_assert_eq_calls_or_distinct_paths() {
        for body in [
            "assert_eq!(StepLengthUnit::Inch, StepLengthUnit::Metre);",
            "assert_eq!(run_once(), run_once());",
            "assert_eq!(a.x, b.x);",
            "assert_eq!(Vec::<u8>::EMPTY, Vec::<u16>::EMPTY);",
            "assert_ne!(x, x);",
        ] {
            let src = format!("#[test]\nfn t() {{ {body} }}");
            let violations = scan_source("fixture.rs", &src).expect("scan fixture parses");
            assert!(
                violations.iter().all(|v| v.rule != "R1"),
                "{body}: got {violations:?}"
            );
        }
    }

    #[test]
    fn path_filter_is_component_aware() {
        assert!(matches_filter(
            std::path::Path::new("crates/slicer-ir/tests/foo.rs"),
            "crates/slicer-ir"
        ));
        assert!(!matches_filter(
            std::path::Path::new("crates/slicer-ir-extra/tests/foo.rs"),
            "crates/slicer-ir"
        ));
    }
}
