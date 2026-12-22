//! Packet 15 — AC-5 and AC-N3: the preparation configuration verdict is an
//! SDK state machine (`PreparationConfiguration`), so the implicit-then-explicit
//! rule is unit-testable without compiling a guest.
//!
//! An explicit `configure-preparation` verdict replaces a provisional implicit
//! one and is reused thereafter; an explicit failure is terminal for that
//! configuration and is never masked by the implicit default.

use slicer_sdk::error::ModuleError;
use slicer_sdk::preparation::PreparationConfiguration;

#[test]
fn implicit_default_verdict_yields_to_the_first_explicit_configuration() {
    let mut configuration = PreparationConfiguration::default();

    let implicit = configuration.defaulted(|| Err(ModuleError::fatal(1, "empty config")));
    assert_eq!(
        implicit,
        Err(ModuleError::fatal(1, "empty config")),
        "the implicit empty-configuration verdict is served while unset"
    );

    let explicit = configuration.configure(|| Ok(()));
    assert_eq!(
        explicit,
        Ok(()),
        "the first explicit verdict replaces the provisional implicit one"
    );

    let reused = configuration
        .defaulted(|| panic!("an explicit verdict must be reused, not re-run"));
    assert_eq!(reused, Ok(()));

    let reused = configuration
        .configure(|| panic!("an explicit verdict must be reused, not re-run"));
    assert_eq!(reused, Ok(()));
}

#[test]
fn explicit_failure_is_not_replaced_by_the_implicit_default() {
    let mut configuration = PreparationConfiguration::default();

    assert_eq!(configuration.defaulted(|| Ok(())), Ok(()));

    let explicit = configuration.configure(|| Err(ModuleError::fatal(7, "bad")));
    assert_eq!(
        explicit,
        Err(ModuleError::fatal(7, "bad")),
        "the explicit verdict is served even when it fails"
    );

    let reused = configuration.defaulted(|| Ok(()));
    assert_eq!(
        reused,
        Err(ModuleError::fatal(7, "bad")),
        "an explicit failure is terminal for that configuration, never masked by the implicit default"
    );
}
