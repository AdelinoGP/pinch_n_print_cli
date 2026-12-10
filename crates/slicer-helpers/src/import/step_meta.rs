// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Format/STEP.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! STEP metadata that `truck-stepio` drops: the header schema and entity names.
//!
//! Naming follows canonical `getNamedSolids` (`STEP.cpp`): the product name
//! comes first, and solids split out of one product are numbered
//! `<name>-SOLID-<i>`. Canonical numbers an unnamed shape; here it falls back
//! to the solid's or shell's own label and otherwise stays unnamed.

use std::collections::{BTreeMap, HashMap, HashSet};

use truck_stepio::r#in::ruststep::ast::{EntityInstance, Name, Parameter, Record};

/// Rewrite each doubled apostrophe inside a string literal as `\X\27`.
///
/// `ruststep` ends a string at the first apostrophe, so a doubled one makes the
/// whole file unparseable. [`decode_step_string`] restores the apostrophe.
pub(crate) fn escape_apostrophes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let (mut in_string, mut in_comment) = (false, false);
    let mut previous = '\0';
    while let Some(c) = chars.next() {
        if in_comment {
            in_comment = !(previous == '*' && c == '/');
        } else if in_string {
            if c == '\'' {
                if chars.next_if_eq(&'\'').is_some() {
                    out.push_str(r"\X\27");
                    previous = c;
                    continue;
                }
                in_string = false;
            }
        } else if c == '\'' {
            in_string = true;
        } else if c == '*' && previous == '/' {
            in_comment = true;
            // The opening `*` must not also close the comment as `*/`.
            out.push(c);
            previous = '\0';
            continue;
        }
        out.push(c);
        previous = c;
    }
    out
}

/// ASN.1 object identifier arc of ISO 10303-442 (AP242).
const AP242_OBJECT_ID: &str = "10303 442";

/// The `FILE_SCHEMA` entries of the header that name a schema the importer
/// does not support. Only AP242 is recognised as unsupported.
pub(crate) fn unsupported_schemas(header: &[Record]) -> Vec<String> {
    header
        .iter()
        .filter(|record| record.name == "FILE_SCHEMA")
        .flat_map(|record| strings(&record.parameter))
        .map(|schema| decode_step_string(&schema))
        .filter(|schema| {
            let words = schema.split_whitespace().collect::<Vec<_>>().join(" ");
            words.to_ascii_uppercase().contains("AP242") || words.contains(AP242_OBJECT_ID)
        })
        .collect()
}

/// The name of each shell in `shell_ids`, in the same order.
pub(crate) fn shell_names(entities: &[EntityInstance], shell_ids: &[u64]) -> Vec<Option<String>> {
    let graph = Graph::new(entities);
    let owners: Vec<Owner> = shell_ids.iter().map(|&id| graph.owner(id)).collect();

    // How many imported shells each product name covers.
    let mut totals: HashMap<u64, usize> = HashMap::new();
    for product in owners.iter().filter_map(|o| o.product.as_ref()) {
        *totals.entry(product.0).or_default() += 1;
    }

    let mut seen: HashMap<u64, usize> = HashMap::new();
    owners
        .into_iter()
        .map(|owner| match owner.product {
            Some((id, name)) if totals[&id] > 1 => {
                let index = seen.entry(id).or_default();
                *index += 1;
                Some(format!("{name}-SOLID-{index}"))
            }
            Some((_, name)) => Some(name),
            None => owner.label,
        })
        .collect()
}

struct Owner {
    /// Product entity id and its non-empty name.
    product: Option<(u64, String)>,
    /// Non-empty label of the owning solid, else of the shell.
    label: Option<String>,
}

/// Simple entity records plus the reverse links needed to walk from a shell to
/// its product. Records are visited in id order, so a lookup that could match
/// more than one entity resolves to the lowest id.
#[derive(Default)]
struct Graph<'a> {
    records: BTreeMap<u64, &'a Record>,
    /// Shell id (or an `ORIENTED_*_SHELL` of it) to the solid built on it.
    solids: HashMap<u64, u64>,
    /// `ORIENTED_*_SHELL` ids of each shell.
    oriented: HashMap<u64, Vec<u64>>,
    /// Representation item to the shape representations listing it.
    holders: HashMap<u64, Vec<u64>>,
    /// Representation to the representations related to it.
    related: HashMap<u64, Vec<u64>>,
    /// Representation to the `SHAPE_DEFINITION_REPRESENTATION`s using it.
    definitions: HashMap<u64, Vec<u64>>,
}

impl<'a> Graph<'a> {
    fn new(entities: &'a [EntityInstance]) -> Self {
        let mut graph = Graph {
            records: entities
                .iter()
                .filter_map(|entity| match entity {
                    EntityInstance::Simple { id, record } => Some((*id, record)),
                    EntityInstance::Complex { .. } => None,
                })
                .collect(),
            ..Graph::default()
        };
        let ids: Vec<u64> = graph.records.keys().copied().collect();
        for id in ids {
            graph.index(id);
        }
        graph
    }

    fn index(&mut self, id: u64) {
        let name = self.records[&id].name.as_str();
        match name {
            "MANIFOLD_SOLID_BREP" | "FACETED_BREP" | "BREP_WITH_VOIDS" => {
                let mut shells: Vec<u64> = self.reference(id, 1).into_iter().collect();
                if name == "BREP_WITH_VOIDS" {
                    shells.extend(self.references(id, 2));
                }
                for shell in shells {
                    self.solids.entry(shell).or_insert(id);
                }
            }
            "SHELL_BASED_SURFACE_MODEL" => {
                for shell in self.references(id, 1) {
                    self.solids.entry(shell).or_insert(id);
                }
            }
            "SHAPE_DEFINITION_REPRESENTATION" => {
                if let Some(representation) = self.reference(id, 1) {
                    self.definitions.entry(representation).or_default().push(id);
                }
            }
            "SHAPE_REPRESENTATION_RELATIONSHIP" => {
                if let (Some(a), Some(b)) = (self.reference(id, 2), self.reference(id, 3)) {
                    self.related.entry(a).or_default().push(b);
                    self.related.entry(b).or_default().push(a);
                }
            }
            _ if name.ends_with("SHAPE_REPRESENTATION") => {
                for item in self.references(id, 1) {
                    self.holders.entry(item).or_default().push(id);
                }
            }
            _ if name.starts_with("ORIENTED_") && name.ends_with("_SHELL") => {
                if let Some(shell) = self.reference(id, 2) {
                    self.oriented.entry(shell).or_default().push(id);
                }
            }
            _ => {}
        }
    }

    fn arg(&self, id: u64, index: usize) -> Option<&'a Parameter> {
        match &self.records.get(&id)?.parameter {
            Parameter::List(args) => args.get(index),
            _ => None,
        }
    }

    fn reference(&self, id: u64, index: usize) -> Option<u64> {
        entity_ref(self.arg(id, index)?)
    }

    fn references(&self, id: u64, index: usize) -> Vec<u64> {
        match self.arg(id, index) {
            Some(Parameter::List(items)) => items.iter().filter_map(entity_ref).collect(),
            _ => Vec::new(),
        }
    }

    fn label(&self, id: u64, index: usize) -> Option<String> {
        let Parameter::String(raw) = self.arg(id, index)? else {
            return None;
        };
        let decoded = decode_step_string(raw);
        (!decoded.trim().is_empty()).then_some(decoded)
    }

    /// The solid or surface model built on `shell`, directly or oriented.
    fn solid_of(&self, shell: u64) -> Option<u64> {
        std::iter::once(&shell)
            .chain(self.oriented.get(&shell).into_iter().flatten())
            .find_map(|alias| self.solids.get(alias).copied())
    }

    /// The named product whose shape representation holds `item`.
    fn product_of(&self, item: u64) -> Option<(u64, String)> {
        let mut pending = self.holders.get(&item).cloned().unwrap_or_default();
        // A product may point at a plain representation that is only related
        // to the one holding the geometry.
        let mut visited = HashSet::new();
        while let Some(representation) = pending.pop() {
            if !visited.insert(representation) {
                continue;
            }
            for &definition in self.definitions.get(&representation).into_iter().flatten() {
                // PRODUCT_DEFINITION_SHAPE -> PRODUCT_DEFINITION ->
                // formation -> PRODUCT.
                let product = self
                    .reference(definition, 0)
                    .and_then(|shape| self.reference(shape, 2))
                    .and_then(|product_definition| self.reference(product_definition, 2))
                    .and_then(|formation| self.reference(formation, 2));
                if let Some(product) = product {
                    if let Some(name) = self.label(product, 1) {
                        return Some((product, name));
                    }
                }
            }
            pending.extend(self.related.get(&representation).into_iter().flatten());
        }
        None
    }

    fn owner(&self, shell: u64) -> Owner {
        let solid = self.solid_of(shell);
        Owner {
            product: self.product_of(solid.unwrap_or(shell)),
            label: solid
                .and_then(|id| self.label(id, 0))
                .or_else(|| self.label(shell, 0)),
        }
    }
}

fn entity_ref(parameter: &Parameter) -> Option<u64> {
    match parameter {
        Parameter::Ref(Name::Entity(id)) => Some(*id),
        _ => None,
    }
}

/// Every string in `parameter`, descending into lists.
fn strings(parameter: &Parameter) -> Vec<String> {
    match parameter {
        Parameter::String(s) => vec![s.clone()],
        Parameter::List(items) => items.iter().flat_map(strings).collect(),
        _ => Vec::new(),
    }
}

/// Decode the ISO 10303-21 string escapes `\\`, `\S\c`, `\X\hh`,
/// `\X2\...\X0\` and `\X4\...\X0\`. Anything else is kept verbatim.
fn decode_step_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match decode_escape(rest) {
            Some((text, used)) => {
                out.push_str(&text);
                rest = &rest[used..];
            }
            None => {
                out.push('\\');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Decode the escape at the start of `s`: the text and the bytes consumed.
fn decode_escape(s: &str) -> Option<(String, usize)> {
    if s.starts_with(r"\\") {
        return Some(('\\'.to_string(), 2));
    }
    if let Some(body) = s.strip_prefix(r"\S\") {
        let c = body.chars().next().filter(char::is_ascii)?;
        return Some((char::from(c as u8 | 0x80).to_string(), 3 + 1));
    }
    if let Some(body) = s.strip_prefix(r"\X\") {
        let byte = u8::from_str_radix(body.get(..2)?, 16).ok()?;
        return Some((char::from(byte).to_string(), 3 + 2));
    }
    let (body, width) = match (s.strip_prefix(r"\X2\"), s.strip_prefix(r"\X4\")) {
        (Some(body), _) => (body, 4),
        (_, Some(body)) => (body, 8),
        _ => return None,
    };
    let end = body.find(r"\X0\")?;
    let hex = &body[..end];
    if !hex.is_ascii() || hex.len() % width != 0 {
        return None;
    }
    let units = hex
        .as_bytes()
        .chunks(width)
        .map(|chunk| u32::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok())
        .collect::<Option<Vec<u32>>>()?;
    let text = if width == 4 {
        let utf16: Vec<u16> = units.iter().map(|&u| u as u16).collect();
        String::from_utf16(&utf16).ok()?
    } else {
        units
            .iter()
            .map(|&u| char::from_u32(u))
            .collect::<Option<String>>()?
    };
    Some((text, 4 + end + 4))
}
