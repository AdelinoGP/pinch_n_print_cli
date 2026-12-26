//! AC-3: `SliceRegionView::should_emit(InternalSolidInfill)` depends on
//! `claim:internal-solid-fill` and nothing else.

use slicer_ir::ExtrusionRole;
use slicer_sdk::views::SliceRegionView;

fn view_with(claims: &[&str]) -> SliceRegionView {
    let mut view = SliceRegionView::default();
    view.set_held_claims(claims.iter().map(|claim| (*claim).to_string()).collect());
    view
}

#[test]
fn internal_solid_fill_claim_emits_internal_solid_infill() {
    let view = view_with(&["claim:internal-solid-fill"]);
    assert!(
        view.should_emit(ExtrusionRole::InternalSolidInfill),
        "a module holding claim:internal-solid-fill must emit InternalSolidInfill"
    );
}

#[test]
fn top_and_bottom_fill_claims_do_not_emit_internal_solid_infill() {
    let view = view_with(&["claim:top-fill", "claim:bottom-fill"]);
    assert!(
        !view.should_emit(ExtrusionRole::InternalSolidInfill),
        "holding only the top and bottom claims must not emit InternalSolidInfill"
    );
}

#[test]
fn empty_held_claims_suppress_internal_solid_infill() {
    let view = view_with(&[]);
    assert!(
        !view.should_emit(ExtrusionRole::InternalSolidInfill),
        "empty held_claims must suppress InternalSolidInfill"
    );
}

#[test]
fn top_solid_infill_still_requires_only_the_top_fill_claim() {
    assert!(view_with(&["claim:top-fill"]).should_emit(ExtrusionRole::TopSolidInfill));
    assert!(!view_with(&["claim:internal-solid-fill"]).should_emit(ExtrusionRole::TopSolidInfill));
    assert!(view_with(&["claim:top-fill", "claim:bottom-fill"])
        .should_emit(ExtrusionRole::BottomSolidInfill));
    assert!(!view_with(&[]).should_emit(ExtrusionRole::TopSolidInfill));
}
