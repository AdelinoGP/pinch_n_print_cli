//! Registry-backed host-services properties owned by the host:
//! `H-SIMPLIFY-PARITY`.

#![allow(missing_docs)]

mod property_host_services_common;

#[test]
fn proptest_simplify_polygon_parity() {
    if let Err(error) = property_host_services_common::parity::run_property() {
        panic!("H-SIMPLIFY-PARITY failed: {error}");
    }
}

#[test]
fn simplify_polygon_parity_controls_reject_wrong_branches() {
    if let Err(error) = property_host_services_common::parity::controls_reject_wrong_branches() {
        panic!("H-SIMPLIFY-PARITY control failed: {error}");
    }
}
