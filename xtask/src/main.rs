mod build_guests;
mod build_wasm;
mod check_deviations;
mod check_fmt;
mod check_literals;
mod check_test_quality;
mod compact_specs;
mod dist;
mod editions;
mod gen_config_docs;
mod guest_namespaces;
// The registry/context boundary is wired into the command in packet Step 6.
#[allow(dead_code)]
mod properties;
mod rustc_driver;
mod sync_agents;
mod test;
mod wit_verify;

#[cfg(test)]
mod property_closure_tests;
#[cfg(test)]
mod rustc_driver_tests;

use std::env;
use std::process::ExitCode;

const USAGE: &str = "\
xtask — workspace build helpers for Pinch 'n Print

USAGE:
    cargo xtask <SUBCOMMAND> [OPTIONS]

SUBCOMMANDS:
    build-guests          Rebuild only the core-module / test-guest WASM
                          components the freshness check reports stale.
    build-guests --force  Unconditionally rebuild every discovered guest, ignoring freshness.
    build-guests --check  Exit 1 if any guest artifact is stale or guest lockfiles diverge.
    build-guests --accelerated
                          Build guests with the controlled accelerated compiler policy in an
                          isolated artifact/cache namespace.
    build-guests --accelerated --check
                          Check freshness of accelerated artifacts only.
    build-guests --sync-locks
                          Remove and regenerate every guest Cargo.lock in one pass so all
                          guests resolve a single version per crate.
    build-guests --list   Print every discovered guest (crate name, manifest, expected artifact path).
    build-wasm            Build pnp-wasm for wasm32-unknown-unknown (nightly
                          +atomics,+bulk-memory,+mutable-globals + -Z build-std=
                          panic_abort,std + wasm-bindgen-rayon threads) and package
                          wasm-bindgen --target web output into target/pnp-wasm-pkg.
    build-wasm --scad     Enable the optional in-memory SCAD feature.
    build-wasm --debug    Build the debug profile instead of release.
    build-wasm --single-threaded
                          Stable non-atomics build without wasm-bindgen-rayon.
    build-wasm --no-bindgen
                          Stop after the cargo build (skip wasm-bindgen packaging).
    build-wasm --out DIR  Package into DIR instead of target/pnp-wasm-pkg.
    check-deviations          Regenerate doc 07 Open Deviation Map + doc 15 config tables.
    check-deviations --check  Exit 1 if doc 07 or doc 15 generated sections are stale.
    fmt                     Format every workspace member, one `cargo fmt -p`
                          invocation each. This is the Windows-safe form of
                          `cargo fmt --all`, which exceeds the Windows
                          command-line limit on this workspace.
    check-fmt               Exit 1 if any workspace member needs formatting.
    check-literals          Enforce exhaustive watched-type literal policy.
    check-literals --report Report watched-type literal violations without failing.
    check-literals [PATHS...]  Restrict literal checking to workspace-relative paths.
    check-test-quality      False-green gate over test code (R1–R8, docs/22).
                            Enforce mode: exit 1 on unwaived findings
                            (ADR-0065); `--report` forces exit 0.
                            [PATHS...] restrict scope.
    gen-config-docs           Regenerate the generated tables in docs/15 from manifests + host-keys.toml.
    gen-config-docs --check   Exit 1 if doc 15's generated tables are stale.
    dist                  Build pnp_cli + core-module WASMs and stage them under
                          target/dist/<edition>/ (default edition: developer).
    dist --accelerated    Build with the controlled compiler policy and stage under
                          target/dist-accelerated/<edition>/.
    dist --edition <NAME> Stage the named edition from dist/editions.toml.
    dist --scad           Enable the optional `scad` feature on `pnp-cli` (opt-in; `--no-scad` disables).
    dist --extra-feature <NAME>
                          Enable an additional non-`integrated-*` `pnp-cli` feature (repeatable).
    dist --plan           Print the resolved plan (TSV) without building.
    dist --debug          Same as `dist`, but stages the debug-profile binary.
    compact-specs         Collapse each docs/spec_packets/_OLD packet into a single
                          design-only <NN_slug>.md, then delete the source dir.
    compact-specs --dry-run  Write digests but keep the source dirs (preview).
    sync-agents           Materialize the gitignored .claude/ mirror (skills,
                          agents, CLAUDE.md) from the canonical .agents/ home.
    sync-agents --check   Lint the canonical home: no .claude/ references in
                          .agents/** or live docs; every skill frontmatter has
                          name + description with name matching its directory.
    test [ARGS...]        Run the check-literals preflight, then `cargo xtask build-guests --check`
                          (rebuild if stale), then `cargo test ARGS...` with output tee'd to
                          target/test-output.log. Use for whole-suite /
                          regression-diagnosis runs. Narrow single-test runs
                          should still use plain `cargo test` directly.
    test --accelerated    Use the controlled compiler policy and debug profile for the test run.
    test --properties     Run registered properties (test-properties.toml): select
                          with --tier routine|extended (default routine), repeatable
                          --property ID, --seed U64, --with-scad (exit 2 with
                          no_eligible_scad_properties until a SCAD record exists).
                          Conflicts with --accelerated, --summary-from, cargo/libtest
                          args. See docs/testing/properties.md.
    test --summary [ARGS]  Same as `test`, but prints a compact LLM-friendly
                          digest (summary lines + failure detail + verdict)
                          instead of streaming every per-test `ok` line.
                          Full output is still written to the log file.
    test --summary-from F  Skip the test run; just parse file F (or
                          target/test-output.log if F is `-`) and print the
                          digest. No freshness gate (no test run). The exit
                          code follows the log's own verdict: 0 green, 1 red
                          (2 when the file is missing).

OPTIONS:
    -h, --help            Print this message.
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("-h") | Some("--help") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("build-guests") => {
            let flag = build_guests::parse_build_guests_flag(&args[1..]);
            match &flag {
                build_guests::BuildGuestsFlag::List => {
                    let ws = build_guests::workspace_root();
                    match build_guests::list_command(&ws) {
                        Ok(code) => ExitCode::from(code as u8),
                        Err(e) => {
                            eprintln!("xtask: list_command error: {e}");
                            ExitCode::from(1)
                        }
                    }
                }
                build_guests::BuildGuestsFlag::Default => {
                    let ws = build_guests::workspace_root();
                    std::process::exit(build_guests::build_command(&ws, false));
                }
                build_guests::BuildGuestsFlag::Force => {
                    let ws = build_guests::workspace_root();
                    std::process::exit(build_guests::build_command(&ws, true));
                }
                build_guests::BuildGuestsFlag::Accelerated => {
                    let ws = build_guests::workspace_root();
                    std::process::exit(build_guests::accelerated_build_command(&ws, false));
                }
                build_guests::BuildGuestsFlag::AcceleratedForce => {
                    let ws = build_guests::workspace_root();
                    std::process::exit(build_guests::accelerated_build_command(&ws, true));
                }
                build_guests::BuildGuestsFlag::AcceleratedCheck => {
                    let ws = build_guests::workspace_root();
                    std::process::exit(build_guests::accelerated_check_command(&ws).code);
                }
                build_guests::BuildGuestsFlag::Check => {
                    let ws = build_guests::workspace_root();
                    std::process::exit(build_guests::check_command(&ws).code);
                }
                build_guests::BuildGuestsFlag::SyncLocks => {
                    let ws = build_guests::workspace_root();
                    std::process::exit(build_guests::sync_locks_command(&ws));
                }
                build_guests::BuildGuestsFlag::Unknown(other) => {
                    eprintln!(
                        "xtask: unknown flag or invalid combination '{other}' for build-guests\n"
                    );
                    eprintln!("{USAGE}");
                    let code = build_guests::build_guests_flag_exit_code(&flag).unwrap_or(2);
                    ExitCode::from(code as u8)
                }
            }
        }
        Some("build-wasm") => match build_wasm::parse_args(&args[1..]) {
            Ok(parsed) => {
                let ws = build_guests::workspace_root();
                ExitCode::from(build_wasm::build_wasm_command(&ws, &parsed))
            }
            Err(error) => {
                eprintln!("xtask: {error}\n");
                eprintln!("{USAGE}");
                ExitCode::from(2)
            }
        },
        Some("fmt") | Some("check-fmt") => {
            if args.len() > 1 {
                eprintln!(
                    "xtask: unknown flag '{}' for {}
",
                    args[1], args[0]
                );
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
            let apply = args[0] == "fmt";
            let ws = build_guests::workspace_root();
            ExitCode::from(check_fmt::run(&ws, apply) as u8)
        }
        Some("check-deviations") => {
            let flag = args.get(1).map(String::as_str);
            let ws = build_guests::workspace_root();
            let check_only = matches!(flag, Some("--check"));
            if let Some(f) = flag {
                if f != "--check" {
                    eprintln!("xtask: unknown flag '{f}' for check-deviations\n");
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            }
            let mut code = check_deviations::run(&ws, check_only);
            if code == 0 {
                code = gen_config_docs::run(&ws, check_only);
            }
            ExitCode::from(code as u8)
        }
        Some("check-literals") => {
            let mut report = false;
            let mut filters = Vec::new();
            for arg in &args[1..] {
                if arg == "--report" {
                    report = true;
                } else if arg.starts_with("--") {
                    eprintln!("xtask: unknown flag '{arg}' for check-literals\n");
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                } else {
                    filters.push(arg.clone());
                }
            }
            let ws = build_guests::workspace_root();
            ExitCode::from(check_literals::run(&ws, report, &filters) as u8)
        }
        Some("check-test-quality") => {
            let mut report = false;
            let mut filters = Vec::new();
            for arg in &args[1..] {
                if arg == "--report" {
                    report = true;
                } else if arg.starts_with("--") {
                    eprintln!("xtask: unknown flag '{arg}' for check-test-quality\n");
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                } else {
                    filters.push(arg.clone());
                }
            }
            let ws = build_guests::workspace_root();
            ExitCode::from(check_test_quality::run(&ws, report, &filters) as u8)
        }
        Some("dist") => match dist::parse_dist_args(&args[1..]) {
            Ok(parsed) => {
                let ws = build_guests::workspace_root();
                ExitCode::from(dist::dist_command(&ws, &parsed) as u8)
            }
            Err(e) => {
                eprintln!("xtask: {e}\n");
                eprintln!("{USAGE}");
                ExitCode::from(2)
            }
        },
        Some("gen-config-docs") => {
            let flag = args.get(1).map(String::as_str);
            match flag {
                None => {
                    let ws = build_guests::workspace_root();
                    ExitCode::from(gen_config_docs::run(&ws, false) as u8)
                }
                Some("--check") => {
                    let ws = build_guests::workspace_root();
                    ExitCode::from(gen_config_docs::run(&ws, true) as u8)
                }
                Some(other) => {
                    eprintln!("xtask: unknown flag '{other}' for gen-config-docs\n");
                    eprintln!("{USAGE}");
                    ExitCode::from(2)
                }
            }
        }
        Some("compact-specs") => {
            let flag = args.get(1).map(String::as_str);
            let ws = build_guests::workspace_root();
            match flag {
                None => ExitCode::from(compact_specs::run(&ws, false) as u8),
                Some("--dry-run") => ExitCode::from(compact_specs::run(&ws, true) as u8),
                Some(other) => {
                    eprintln!("xtask: unknown flag '{other}' for compact-specs\n");
                    eprintln!("{USAGE}");
                    ExitCode::from(2)
                }
            }
        }
        Some("sync-agents") => {
            let flag = args.get(1).map(String::as_str);
            let ws = build_guests::workspace_root();
            match flag {
                None => ExitCode::from(sync_agents::run(&ws, false) as u8),
                Some("--check") => ExitCode::from(sync_agents::run(&ws, true) as u8),
                Some(other) => {
                    eprintln!("xtask: unknown flag '{other}' for sync-agents\n");
                    eprintln!("{USAGE}");
                    ExitCode::from(2)
                }
            }
        }
        Some("test") => {
            let ws = build_guests::workspace_root();
            let passthrough: Vec<String> = args[1..].to_vec();
            ExitCode::from(test::test_command(&ws, &passthrough) as u8)
        }
        Some("rustc-shim") => ExitCode::from(rustc_driver::run_shim_mode(&args[1..]) as u8),
        Some(other) => {
            eprintln!("xtask: unknown subcommand '{other}'\n");
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
