//! `cargo xtask sync-agents`
//!
//! `.agents/` is the canonical, harness-agnostic home for agent tooling
//! (skills, agent bodies, reference files) per the Agent Skills standard
//! (agentskills.io). Harnesses that do not read `.agents/` natively get a
//! generated mirror under their own directory:
//!
//! - default: materialize `.claude/skills/`, `.claude/agents/`, and
//!   `CLAUDE.md` from the canonical home. All three are gitignored; the
//!   mirror is disposable and regenerated on demand.
//! - `--check`: lint the canonical home — no `.claude/` path references in
//!   `.agents/**` or the live docs, every skill's frontmatter carries
//!   `name` + `description` with `name` matching its directory, every
//!   `.agents/agents/*.md` body carries valid frontmatter, and no leading
//!   frontmatter block repeats a key. CI runs this lint; the mirror itself
//!   is not committed, so there is nothing to compare against.

use std::fs;
use std::path::Path;

use walkdir::WalkDir;

/// Live surfaces that must never name a harness directory. Historical spec
/// packets and `docs/specs/*` plans are frozen and intentionally excluded.
const LIVE_DOCS: &[&str] = &[
    "AGENTS.md",
    "CONTEXT.md",
    "docs/00_project_overview.md",
    "docs/17_agent_debugging.md",
    "docs/19_visual_debug.md",
    "docs/21_data_defaults_and_fixtures.md",
    "docs/spec_packets/README.md",
];

/// Harness-specific strings that must not appear in the canonical home or
/// live docs. `.claude/` covers path references; `@.claude` covers the
/// Claude-Code `@`-import syntax (which other harnesses do not resolve).
const HARNESS_MARKERS: &[&str] = &[".claude/", "@.claude"];

pub fn run(ws: &Path, check_only: bool) -> i32 {
    if check_only {
        lint_canonical_home(ws)
    } else {
        sync(ws)
    }
}

// ---------------------------------------------------------------------------
// Sync: materialize the `.claude/` mirror from the canonical home.
// ---------------------------------------------------------------------------

fn sync(ws: &Path) -> i32 {
    let mut code = 0;
    if let Err(e) = sync_skills(ws) {
        eprintln!("sync-agents: skills sync failed: {e}");
        code = 1;
    }
    if let Err(e) = sync_memory(ws) {
        eprintln!("sync-agents: memory sync failed: {e}");
        code = 1;
    }
    if let Err(e) = sync_agents(ws) {
        eprintln!("sync-agents: agents sync failed: {e}");
        code = 1;
    }
    if code == 0 {
        println!("sync-agents: .claude/ mirror regenerated from .agents/");
    }
    code
}

fn sync_skills(ws: &Path) -> Result<(), String> {
    let src = ws.join(".agents/skills");
    let dst = ws.join(".claude/skills");
    replace_dir(&src, &dst)
}

fn sync_memory(ws: &Path) -> Result<(), String> {
    let src = ws.join("AGENTS.md");
    let dst = ws.join("CLAUDE.md");
    let content = fs::read_to_string(&src).map_err(|e| format!("read {}: {e}", src.display()))?;
    fs::write(&dst, content).map_err(|e| format!("write {}: {e}", dst.display()))
}

fn sync_agents(ws: &Path) -> Result<(), String> {
    let src_dir = ws.join(".agents/agents");
    let dst_dir = ws.join(".claude/agents");
    if !src_dir.exists() {
        // No canonical agents — nothing to mirror.
        if dst_dir.exists() {
            fs::remove_dir_all(&dst_dir)
                .map_err(|e| format!("remove {}: {e}", dst_dir.display()))?;
        }
        return Ok(());
    }
    if dst_dir.exists() {
        fs::remove_dir_all(&dst_dir).map_err(|e| format!("remove {}: {e}", dst_dir.display()))?;
    }
    fs::create_dir_all(&dst_dir).map_err(|e| format!("create {}: {e}", dst_dir.display()))?;

    for entry in WalkDir::new(&src_dir).max_depth(1).into_iter() {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let canonical =
            fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let fm = parse_frontmatter(&canonical)
            .ok_or_else(|| format!("{}: missing frontmatter", path.display()))?;
        let name = fm
            .get("name")
            .ok_or_else(|| format!("{}: frontmatter missing `name`", path.display()))?;
        let description = fm
            .get("description")
            .ok_or_else(|| format!("{}: frontmatter missing `description`", path.display()))?;

        // Thin adapter: harness metadata + a pointer to the canonical body.
        let adapter = format!(
            "---\nname: {name}\ndescription: {description}\ntools: Bash, Read, Grep, Glob\nmodel: sonnet\n---\n\n\
             # {name} subagent\n\n\
             Read `.agents/agents/{name}.md` and follow it.\n"
        );
        let dst = dst_dir.join(format!("{name}.md"));
        fs::write(&dst, adapter).map_err(|e| format!("write {}: {e}", dst.display()))?;
    }
    Ok(())
}

/// Remove `dst` if present, then copy `src` recursively into it.
fn replace_dir(src: &Path, dst: &Path) -> Result<(), String> {
    if dst.exists() {
        fs::remove_dir_all(dst).map_err(|e| format!("remove {}: {e}", dst.display()))?;
    }
    copy_dir_recursive(src, dst)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to)
                .map_err(|e| format!("copy {} -> {}: {e}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Check: lint the canonical home.
// ---------------------------------------------------------------------------

fn lint_canonical_home(ws: &Path) -> i32 {
    let violations = canonical_home_violations(ws);
    if violations.is_empty() {
        println!("sync-agents --check: canonical home clean");
        0
    } else {
        for v in &violations {
            eprintln!("sync-agents --check: {v}");
        }
        eprintln!("sync-agents --check: {} violation(s)", violations.len());
        1
    }
}

/// Collect every canonical-home lint finding. `lint_canonical_home` prints
/// these; tests read them directly.
fn canonical_home_violations(ws: &Path) -> Vec<String> {
    let mut violations = Vec::new();

    // 1. No harness markers anywhere under .agents/.
    for entry in WalkDir::new(ws.join(".agents")).into_iter() {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                violations.push(format!("walk .agents/: {e}"));
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let content = match fs::read_to_string(path) {
            Ok(c) => c,
            Err(e) => {
                violations.push(format!("read {}: {e}", path.display()));
                continue;
            }
        };
        for (line_no, line) in content.lines().enumerate() {
            for marker in HARNESS_MARKERS {
                if line.contains(marker) {
                    violations.push(format!(
                        "{}:{}: harness reference `{marker}` in canonical home",
                        path.display(),
                        line_no + 1
                    ));
                }
            }
        }
    }

    // 2. No harness markers in the live docs.
    for rel in LIVE_DOCS {
        let path = ws.join(rel);
        let content = match fs::read_to_string(&path) {
            Ok(c) => c,
            Err(e) => {
                violations.push(format!("read {}: {e}", path.display()));
                continue;
            }
        };
        for (line_no, line) in content.lines().enumerate() {
            for marker in HARNESS_MARKERS {
                if line.contains(marker) {
                    violations.push(format!(
                        "{}:{}: harness reference `{marker}` in live doc",
                        path.display(),
                        line_no + 1
                    ));
                }
            }
        }
    }

    // 3. Every skill has valid frontmatter and a name matching its directory.
    let skills_dir = ws.join(".agents/skills");
    if let Ok(entries) = fs::read_dir(&skills_dir) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let skill_file = dir.join("SKILL.md");
            let content = match fs::read_to_string(&skill_file) {
                Ok(c) => c,
                Err(e) => {
                    violations.push(format!("read {}: {e}", skill_file.display()));
                    continue;
                }
            };
            for (line, key) in duplicate_frontmatter_keys(&content) {
                violations.push(format!(
                    "{}:{line}: duplicate frontmatter key {key}",
                    skill_file.display()
                ));
            }
            let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            match parse_frontmatter(&content) {
                None => violations.push(format!("{}: missing frontmatter", skill_file.display())),
                Some(fm) => {
                    if !fm.contains_key("name") {
                        violations.push(format!(
                            "{}: frontmatter missing `name`",
                            skill_file.display()
                        ));
                    } else if fm.get("name").map(String::as_str) != Some(dir_name) {
                        violations.push(format!(
                            "{}: frontmatter `name` does not match directory `{dir_name}`",
                            skill_file.display()
                        ));
                    }
                    if !fm.contains_key("description") {
                        violations.push(format!(
                            "{}: frontmatter missing `description`",
                            skill_file.display()
                        ));
                    }
                }
            }
        }
    } else {
        violations.push(format!("read {}: not a directory", skills_dir.display()));
    }

    // 4. Every agent body carries the frontmatter `sync_agents` requires —
    //    `name` matching the file stem and `description` — and no duplicate
    //    keys, so the mirror cannot silently rename or drop a body.
    let agents_dir = ws.join(".agents/agents");
    if let Ok(entries) = fs::read_dir(&agents_dir) {
        let mut agent_files: Vec<std::path::PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("md"))
            .collect();
        agent_files.sort();
        for agent_file in agent_files {
            let content = match fs::read_to_string(&agent_file) {
                Ok(c) => c,
                Err(e) => {
                    violations.push(format!("read {}: {e}", agent_file.display()));
                    continue;
                }
            };
            for (line, key) in duplicate_frontmatter_keys(&content) {
                violations.push(format!(
                    "{}:{line}: duplicate frontmatter key {key}",
                    agent_file.display()
                ));
            }
            let stem = agent_file
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            match parse_frontmatter(&content) {
                None => violations.push(format!("{}: missing frontmatter", agent_file.display())),
                Some(fm) => {
                    if !fm.contains_key("name") {
                        violations.push(format!(
                            "{}: frontmatter missing `name`",
                            agent_file.display()
                        ));
                    } else if fm.get("name").map(String::as_str) != Some(stem) {
                        violations.push(format!(
                            "{}: frontmatter `name` does not match file stem `{stem}`",
                            agent_file.display()
                        ));
                    }
                    if !fm.contains_key("description") {
                        violations.push(format!(
                            "{}: frontmatter missing `description`",
                            agent_file.display()
                        ));
                    }
                }
            }
        }
    }
    // A missing `.agents/agents` directory is not a violation: like
    // `sync_agents`, an absent directory simply means there are no canonical
    // agent bodies to lint or mirror. The skills walk keeps its own
    // missing-directory arm because every skill lives under `.agents/skills`.

    violations
}

/// Parse a `SKILL.md`-style YAML frontmatter block into key -> value pairs.
/// Returns `None` if the file does not open with a `---` block. Values are
/// the raw remainder of the line after the key and colon, trimmed.
fn parse_frontmatter(content: &str) -> Option<std::collections::BTreeMap<String, String>> {
    let mut lines = content.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    let mut map = std::collections::BTreeMap::new();
    for line in lines {
        if line.trim() == "---" {
            return Some(map);
        }
        if let Some((key, value)) = line.split_once(':') {
            map.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    None
}

/// Find keys written more than once inside a leading YAML frontmatter block.
/// Returns `(file_line_number, key)` in file order, with the opening `---`
/// counted as line 1 (the same convention as the harness-marker lint). A file
/// without a leading `---` block yields no entries; `parse_frontmatter`
/// already reports that shape. Extraction mirrors `parse_frontmatter`:
/// `split_once(':')` with the key trimmed.
fn duplicate_frontmatter_keys(content: &str) -> Vec<(usize, String)> {
    let mut lines = content.lines().enumerate();
    let Some((_, first)) = lines.next() else {
        return Vec::new();
    };
    if first.trim() != "---" {
        return Vec::new();
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut duplicates = Vec::new();
    let mut closed = false;
    for (index, line) in lines {
        if line.trim() == "---" {
            closed = true;
            break;
        }
        if let Some((key, _value)) = line.split_once(':') {
            let key = key.trim().to_string();
            if !seen.insert(key.clone()) {
                duplicates.push((index + 1, key));
            }
        }
    }
    // An unclosed opening `---` has no frontmatter block: `parse_frontmatter`
    // reports `missing frontmatter`, and the markdown body must not be scanned
    // to EOF for keys that only look like frontmatter entries.
    if closed {
        duplicates
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock before unix epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "pnp-xtask-sync-agents-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temporary test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write(ws: &Path, rel: &str, content: &str) {
        let path = ws.join(rel);
        fs::create_dir_all(path.parent().expect("file has parent")).expect("create parent dir");
        fs::write(path, content).expect("write test file");
    }

    const SKILL: &str = "---\nname: demo\ndescription: A demo skill.\n---\n\n# Demo\n";

    #[test]
    fn parse_frontmatter_reads_name_and_description() {
        let fm = parse_frontmatter(SKILL).expect("frontmatter present");
        assert_eq!(fm.get("name").map(String::as_str), Some("demo"));
        assert_eq!(
            fm.get("description").map(String::as_str),
            Some("A demo skill.")
        );
    }

    #[test]
    fn parse_frontmatter_rejects_missing_block() {
        assert!(parse_frontmatter("# No frontmatter\n").is_none());
        assert!(parse_frontmatter("---\nname: demo\n").is_none()); // never closed
    }

    /// MR-017: an unclosed frontmatter block is reported as missing
    /// frontmatter; body lines after it must not be scanned for duplicate
    /// `key: value`-looking lines.
    #[test]
    fn duplicate_frontmatter_keys_ignores_unclosed_block_body() {
        let unclosed =
            "---\nname: demo\n\ndescription: unclosed\n\nNote: repeated body line\nNote: repeated body line\n";
        assert!(
            duplicate_frontmatter_keys(unclosed).is_empty(),
            "unclosed frontmatter must not scan the body for duplicates"
        );

        // Positive control: the same repeated key inside a closed block is
        // still reported with its file line number.
        let closed = "---\nname: demo\nNote: repeated\nNote: repeated\n---\n";
        assert_eq!(
            duplicate_frontmatter_keys(closed),
            vec![(4, "Note".to_string())]
        );
    }

    #[test]
    fn lint_flags_harness_reference_in_skill() {
        let tmp = TempDir::new();
        let ws = tmp.path();
        write(
            ws,
            ".agents/skills/demo/SKILL.md",
            "---\nname: demo\ndescription: A demo skill.\n---\n\nSee `.claude/skills/other/SKILL.md`.\n",
        );
        write(ws, "AGENTS.md", "# AGENTS.md\n");
        write(ws, "CONTEXT.md", "# Context\n");
        for rel in LIVE_DOCS.iter().skip(2) {
            write(ws, rel, "# doc\n");
        }
        fs::create_dir_all(ws.join(".agents/agents")).expect("create agents dir");
        let violations = canonical_home_violations(ws);
        assert!(
            violations
                .iter()
                .any(|v| v.contains("SKILL.md") && v.contains("harness reference")),
            "the harness reference itself must be the reported finding: {violations:?}"
        );
        assert_eq!(
            violations.len(),
            1,
            "no unrelated finding may prop up the fixture: {violations:?}"
        );
        let code = lint_canonical_home(ws);
        assert_eq!(code, 1, "harness reference in a skill must fail the lint");
    }

    #[test]
    fn lint_flags_name_mismatch_and_missing_description() {
        let tmp = TempDir::new();
        let ws = tmp.path();
        write(
            ws,
            ".agents/skills/demo/SKILL.md",
            "---\nname: other\n---\n\n# Demo\n",
        );
        write(ws, "AGENTS.md", "# AGENTS.md\n");
        write(ws, "CONTEXT.md", "# Context\n");
        for rel in LIVE_DOCS.iter().skip(2) {
            write(ws, rel, "# doc\n");
        }
        fs::create_dir_all(ws.join(".agents/agents")).expect("create agents dir");
        let violations = canonical_home_violations(ws);
        assert!(
            violations.iter().any(|v| v.contains("SKILL.md")
                && v.contains("`name`")
                && v.contains("does not match")),
            "the skill name mismatch must be reported: {violations:?}"
        );
        assert!(
            violations
                .iter()
                .any(|v| v.contains("SKILL.md") && v.contains("description")),
            "the missing skill description must be reported: {violations:?}"
        );
        assert_eq!(
            violations.len(),
            2,
            "only the two skill findings may be reported: {violations:?}"
        );
        let code = lint_canonical_home(ws);
        assert_eq!(code, 1, "name mismatch and missing description must fail");
    }

    #[test]
    fn lint_passes_clean_home() {
        let tmp = TempDir::new();
        let ws = tmp.path();
        write(ws, ".agents/skills/demo/SKILL.md", SKILL);
        write(
            ws,
            ".agents/agents/demo.md",
            "---\nname: demo\ndescription: A demo agent.\n---\n\nBody.\n",
        );
        write(ws, "AGENTS.md", "# AGENTS.md\n");
        write(ws, "CONTEXT.md", "# Context\n");
        for rel in LIVE_DOCS.iter().skip(2) {
            write(ws, rel, "# doc\n");
        }
        assert_eq!(lint_canonical_home(ws), 0);
    }

    /// Write the live docs and empty skills dir so a fixture's findings can only
    /// come from the tree under test.
    fn write_live_surface(ws: &Path) {
        write(ws, "AGENTS.md", "# AGENTS.md\n");
        write(ws, "CONTEXT.md", "# Context\n");
        for rel in LIVE_DOCS.iter().skip(2) {
            write(ws, rel, "# doc\n");
        }
        fs::create_dir_all(ws.join(".agents/skills")).expect("create skills dir");
    }

    /// AC-12: the canonical-home lint accepts nothing from `.agents/agents`
    /// that `sync_agents` would reject or silently rename.
    #[test]
    fn lint_flags_agent_frontmatter_gaps() {
        let tmp = TempDir::new();
        let ws = tmp.path();
        write_live_surface(ws);

        write(
            ws,
            ".agents/agents/demo.md",
            "---\nname: demo\n---\n\nBody.\n",
        );
        let missing = canonical_home_violations(ws);
        assert!(
            missing
                .iter()
                .any(|v| v.contains("demo.md") && v.contains("description")),
            "an agent missing `description` must be named: {missing:?}"
        );
        assert_eq!(
            lint_canonical_home(ws),
            1,
            "lint_canonical_home must return 1 in step with a non-empty list"
        );

        write(
            ws,
            ".agents/agents/demo.md",
            "---\nname: other\ndescription: A demo agent.\n---\n\nBody.\n",
        );
        let mismatch = canonical_home_violations(ws);
        assert!(
            mismatch.iter().any(|v| v.contains("demo.md")
                && v.contains("`name`")
                && v.contains("does not match")),
            "an agent whose `name` differs from the file stem must be named: {mismatch:?}"
        );
        assert_eq!(lint_canonical_home(ws), 1);

        write(
            ws,
            ".agents/agents/demo.md",
            "---\nname: demo\ndescription: A demo agent.\n---\n\nBody.\n",
        );
        let clean = canonical_home_violations(ws);
        assert!(
            clean.is_empty(),
            "a matching name plus description must produce no finding: {clean:?}"
        );
        assert_eq!(
            lint_canonical_home(ws),
            0,
            "lint_canonical_home must return 0 when the list is empty"
        );
    }

    /// AC-N1: a key written twice in one frontmatter block is a duplicate, in
    /// both the skills walk and the agents walk. File line numbers count the
    /// opening `---` as line 1, so the second `name:` below is line 3.
    #[test]
    fn lint_rejects_duplicate_frontmatter_keys() {
        let tmp = TempDir::new();
        let ws = tmp.path();
        write_live_surface(ws);

        let duplicate_skill =
            "---\nname: demo\nname: demo\ndescription: A demo skill.\n---\n\n# Demo\n";
        write(ws, ".agents/skills/demo/SKILL.md", duplicate_skill);
        let skill_findings = canonical_home_violations(ws);
        let skill_line = skill_findings
            .iter()
            .find(|v| v.contains("duplicate frontmatter key"))
            .unwrap_or_else(|| {
                panic!("a duplicate key in SKILL.md must be reported: {skill_findings:?}")
            });
        assert!(
            skill_line.contains("SKILL.md")
                && skill_line.contains(":3:")
                && skill_line.contains("name"),
            "the SKILL.md finding must carry the file, line 3 and key `name`: {skill_line}"
        );
        assert_eq!(lint_canonical_home(ws), 1);

        write(ws, ".agents/skills/demo/SKILL.md", SKILL);
        write(
            ws,
            ".agents/agents/demo.md",
            "---\nname: demo\nname: demo\ndescription: A demo agent.\n---\n\nBody.\n",
        );
        let agent_findings = canonical_home_violations(ws);
        let agent_line = agent_findings
            .iter()
            .find(|v| v.contains("duplicate frontmatter key"))
            .unwrap_or_else(|| {
                panic!("a duplicate key in an agent body must be reported: {agent_findings:?}")
            });
        assert!(
            agent_line.contains("demo.md")
                && agent_line.contains(":3:")
                && agent_line.contains("name"),
            "the agent finding must carry the file, line 3 and key `name`: {agent_line}"
        );
        assert_eq!(lint_canonical_home(ws), 1);
    }

    #[test]
    fn sync_materializes_mirror_and_thin_agent_adapter() {
        let tmp = TempDir::new();
        let ws = tmp.path();
        write(ws, ".agents/skills/demo/SKILL.md", SKILL);
        write(
            ws,
            ".agents/agents/demo.md",
            "---\nname: demo\ndescription: A demo agent.\n---\n\nCanonical body.\n",
        );
        write(ws, "AGENTS.md", "# AGENTS.md\n");

        assert_eq!(sync(ws), 0);

        let claude_md = fs::read_to_string(ws.join("CLAUDE.md")).expect("CLAUDE.md generated");
        assert_eq!(claude_md, "# AGENTS.md\n");

        let mirrored =
            fs::read_to_string(ws.join(".claude/skills/demo/SKILL.md")).expect("skill mirrored");
        assert_eq!(mirrored, SKILL);

        let adapter =
            fs::read_to_string(ws.join(".claude/agents/demo.md")).expect("agent adapter generated");
        assert!(adapter.contains("name: demo"), "adapter carries name");
        assert!(
            adapter.contains("Read `.agents/agents/demo.md` and follow it."),
            "adapter points at the canonical body"
        );
        assert!(
            !adapter.contains("Canonical body."),
            "adapter is thin — canonical body not duplicated"
        );
    }

    #[test]
    fn sync_drops_skills_removed_from_canonical_home() {
        let tmp = TempDir::new();
        let ws = tmp.path();
        write(ws, ".agents/skills/demo/SKILL.md", SKILL);
        write(ws, "AGENTS.md", "# AGENTS.md\n");
        assert_eq!(sync(ws), 0);
        assert!(ws.join(".claude/skills/demo/SKILL.md").exists());

        // Remove the skill from the canonical home; the mirror must drop it.
        fs::remove_dir_all(ws.join(".agents/skills/demo")).expect("remove canonical skill");
        assert_eq!(sync(ws), 0);
        assert!(
            !ws.join(".claude/skills/demo").exists(),
            "stale mirror entry must be removed"
        );
    }
}
