//! Canonical `PaintSemantic` key registry and paint-value wire normalization
//! (packet 14, paint-semantic-ssot).
//!
//! `BUILTIN_PAINT_SEMANTIC_KEYS` is the single owner of the built-in
//! snake_case spellings: every mapping site in the tree routes through
//! [`PaintSemantic::key`], [`PaintSemantic::from_builtin_key`] or
//! [`PaintSemantic::is_builtin_key`], and [`PaintSemantic::custom`] is the only
//! sanctioned `Custom` constructor — it rejects a name that collides with a
//! built-in key, so a community semantic can never impersonate a built-in.
//! [`degrade_paint_value`] is the single owner of the intentional host→guest
//! `PaintValue::Custom` → `ToolIndex(0)` degradation (INV-03): the WIT
//! `paint-value` variant has no `custom` case.
//!
//! There is deliberately no `Display` impl for `PaintSemantic`: `key()` is the
//! only formatter, so a second spelling surface cannot grow.

use std::fmt;

use serde::{Deserialize, Deserializer};

use crate::slice_ir::{PaintSemantic, PaintValue};

/// Canonical snake_case key for every built-in `PaintSemantic`, in declaration
/// order. The single source of truth for the paint namespace.
pub const BUILTIN_PAINT_SEMANTIC_KEYS: &[(&str, PaintSemantic)] = &[
    ("material", PaintSemantic::Material),
    ("fuzzy_skin", PaintSemantic::FuzzySkin),
    ("support_enforcer", PaintSemantic::SupportEnforcer),
    ("support_blocker", PaintSemantic::SupportBlocker),
];

impl PaintSemantic {
    /// Canonical snake_case key. Built-ins return their registry key;
    /// `Custom(name)` returns the name verbatim. Borrows from `self`, so a
    /// caller never allocates and never needs `Box::leak`.
    pub fn key(&self) -> &str {
        match self {
            Self::Custom(name) => {
                debug_assert!(
                    !Self::is_builtin_key(name),
                    "PaintSemantic::Custom({name:?}) collides with a built-in \
                     registry key; build community semantics with \
                     PaintSemantic::custom"
                );
                name.as_str()
            }
            builtin => BUILTIN_PAINT_SEMANTIC_KEYS
                .iter()
                .find_map(|row| (row.1 == *builtin).then_some(row.0))
                .expect("BUILTIN_PAINT_SEMANTIC_KEYS covers every built-in PaintSemantic"),
        }
    }

    /// Registry key -> variant. `None` for a community name and for any
    /// non-canonical spelling (hyphenated, PascalCase, upper case), so a
    /// misspelling can never silently resolve to a built-in.
    pub fn from_builtin_key(key: &str) -> Option<PaintSemantic> {
        BUILTIN_PAINT_SEMANTIC_KEYS
            .iter()
            .find_map(|row| (row.0 == key).then_some(row.1.clone()))
    }

    /// `true` when `name` equals a built-in registry key.
    pub fn is_builtin_key(name: &str) -> bool {
        BUILTIN_PAINT_SEMANTIC_KEYS.iter().any(|row| row.0 == name)
    }

    /// The only sanctioned `Custom` constructor. Rejects a name equal to a
    /// built-in registry key with [`CustomSemanticError`].
    pub fn custom(name: impl Into<String>) -> Result<PaintSemantic, CustomSemanticError> {
        let name = name.into();
        match BUILTIN_PAINT_SEMANTIC_KEYS
            .iter()
            .find(|row| row.0 == name.as_str())
        {
            Some(row) => Err(CustomSemanticError {
                name,
                collides_with: row.0,
            }),
            None => Ok(Self::Custom(name)),
        }
    }
}

/// Rejection returned by [`PaintSemantic::custom`] when a community name
/// collides with a built-in registry key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomSemanticError {
    /// The rejected name, echoed verbatim.
    pub name: String,
    /// The built-in registry key the name collides with.
    pub collides_with: &'static str,
}

impl fmt::Display for CustomSemanticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "paint semantic name {:?} collides with the built-in key {:?}",
            self.name, self.collides_with
        )
    }
}

impl std::error::Error for CustomSemanticError {}

/// Serde mirror of [`PaintSemantic`] used only by the manual [`Deserialize`]
/// impl below. Variant names and order are identical to `PaintSemantic`, so
/// the wire format is unchanged; [`TryFrom`] then routes the `Custom` arm
/// through [`PaintSemantic::custom`], so a decoded name that collides with a
/// built-in registry key is rejected instead of aliasing the built-in.
#[derive(Deserialize)]
enum PaintSemanticRepr {
    Material,
    FuzzySkin,
    SupportEnforcer,
    SupportBlocker,
    Custom(String),
}

impl TryFrom<PaintSemanticRepr> for PaintSemantic {
    type Error = CustomSemanticError;

    fn try_from(repr: PaintSemanticRepr) -> Result<Self, Self::Error> {
        match repr {
            PaintSemanticRepr::Material => Ok(PaintSemantic::Material),
            PaintSemanticRepr::FuzzySkin => Ok(PaintSemantic::FuzzySkin),
            PaintSemanticRepr::SupportEnforcer => Ok(PaintSemantic::SupportEnforcer),
            PaintSemanticRepr::SupportBlocker => Ok(PaintSemantic::SupportBlocker),
            PaintSemanticRepr::Custom(name) => PaintSemantic::custom(name),
        }
    }
}

impl<'de> Deserialize<'de> for PaintSemantic {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let repr = PaintSemanticRepr::deserialize(deserializer)?;
        PaintSemantic::try_from(repr).map_err(serde::de::Error::custom)
    }
}

/// Host-to-guest degradation: `PaintValue::Custom` has no WIT counterpart and
/// becomes `ToolIndex(0)`. The single owner of the rule for both legs; every
/// other variant passes through unchanged.
pub fn degrade_paint_value(value: &PaintValue) -> PaintValue {
    match value {
        PaintValue::Custom(_) => PaintValue::ToolIndex(0),
        other => other.clone(),
    }
}
