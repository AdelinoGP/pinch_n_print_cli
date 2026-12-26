//! `pnp_cli plugin` subcommands (UpstreamSyncMap ticket 11, P3.6).

use std::io::{Read, Write};
use std::path::PathBuf;

use slicer_scheduler::{assemble_search_roots, load_modules_from_roots, ModuleProvenance};
use slicer_wasm_host::{call_plugin_page_data, PLUGIN_PAGE_MAX_REQUEST_BYTES};

/// Load the declared external plugin module, validate the requested page, and
/// invoke `slicer:plugin-pages/pages.page-data`, returning the plugin's exact
/// JSON response string.
pub fn fetch_plugin_page_data(
    module_dir: &[PathBuf],
    no_default_module_paths: bool,
    module_id: &str,
    page_id: &str,
    request: &str,
) -> Result<String, String> {
    if request.len() > PLUGIN_PAGE_MAX_REQUEST_BYTES {
        return Err(format!(
            "request payload is {} bytes, exceeding the {}-byte cap",
            request.len(),
            PLUGIN_PAGE_MAX_REQUEST_BYTES
        ));
    }

    let search_roots = assemble_search_roots(module_dir, no_default_module_paths);
    let report = load_modules_from_roots(&search_roots).map_err(|e| {
        format!(
            "failed to load plugin modules from {}: {}",
            e.path.display(),
            e.message
        )
    })?;

    let module = match report.modules.iter().find(|m| m.id() == module_id) {
        Some(module) => module,
        None => {
            // Packet 09 step 3 (AC-3): a module that failed ingestion and was
            // skipped names its own reason instead of the not-found fallback,
            // so an operator can fix the manifest from the message alone.
            if let Some(skipped) = report
                .skipped
                .iter()
                .find(|s| s.module_id.as_deref() == Some(module_id))
            {
                let field = skipped.reason.field.as_deref().unwrap_or("manifest");
                return Err(format!(
                    "plugin module '{module_id}' was skipped during manifest ingestion: {} ({field}): {}",
                    skipped.path.display(),
                    skipped.reason.message
                ));
            }
            return Err(format!(
                "plugin module '{module_id}' not found in search paths"
            ));
        }
    };

    if module.provenance() != ModuleProvenance::External {
        return Err(format!(
            "module '{module_id}' is not an external Wasm plugin"
        ));
    }

    if !module.pages().iter().any(|p| p.name == page_id) {
        return Err(format!(
            "page '{page_id}' is not declared in [[pages]] for module '{module_id}'"
        ));
    }

    call_plugin_page_data(module.id(), module.wasm_path(), page_id, request)
        .map_err(|e| e.to_string())
}

/// Execute `pnp_cli plugin page-data`.
///
/// Contract (P3.6):
/// - stdout is the module's exact JSON string (no wrapper, no log lines).
/// - exit 0 on success; exit 1 on any error with one diagnostic line on stderr.
/// - `--page` is validated against the manifest's `[[pages]]` before the module
///   is instantiated.
/// - request > 64 KiB or response > 1 MiB is an error, not a truncation.
pub fn run_plugin_page_data(
    module_dir: &[PathBuf],
    no_default_module_paths: bool,
    module_id: &str,
    page_id: &str,
    request: &str,
) -> Result<(), String> {
    let owned_request: String;
    let effective_request: &str = if request == "-" {
        let mut buf = Vec::new();
        let mut limited = std::io::stdin()
            .lock()
            .take((PLUGIN_PAGE_MAX_REQUEST_BYTES + 1) as u64);
        limited
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed to read request from stdin: {e}"))?;
        if buf.len() > PLUGIN_PAGE_MAX_REQUEST_BYTES {
            return Err(format!(
                "request payload is at least {} bytes, exceeding the {}-byte cap",
                buf.len(),
                PLUGIN_PAGE_MAX_REQUEST_BYTES
            ));
        }
        owned_request =
            String::from_utf8(buf).map_err(|e| format!("stdin request is not valid UTF-8: {e}"))?;
        &owned_request
    } else {
        request
    };

    let response = fetch_plugin_page_data(
        module_dir,
        no_default_module_paths,
        module_id,
        page_id,
        effective_request,
    )?;

    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(response.as_bytes())
        .map_err(|e| format!("failed to write stdout: {e}"))?;
    stdout
        .flush()
        .map_err(|e| format!("failed to flush stdout: {e}"))?;
    Ok(())
}
