//! Embedded compact generic starter profiles (`starter-profiles` feature).

use super::{PnpProfile, PnpProfileRegistry, ProfileError};

/// Raw canonical JSON array containing exactly 16 generic starter profiles.
pub const STARTER_PROFILES_JSON: &str = include_str!("starter-profiles.json");

/// Return the raw embedded starter corpus JSON.
#[must_use]
pub const fn starter_profiles_json() -> &'static str {
    STARTER_PROFILES_JSON
}

/// Parse and validate the embedded 16-profile starter corpus.
///
/// The returned documents retain their inheritance links so callers can inspect
/// or diff both bases and children. Use [`PnpProfileRegistry::resolve`] to flatten
/// any selected profile.
pub fn starter_profiles() -> Result<Vec<PnpProfile>, ProfileError> {
    let profiles: Vec<PnpProfile> = serde_json::from_str(STARTER_PROFILES_JSON)?;
    PnpProfileRegistry::from_profiles(profiles.iter().cloned())?;
    Ok(profiles)
}
