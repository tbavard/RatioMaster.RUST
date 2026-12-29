//! The list of emulated clients.

use std::path::Path;

use serde_json::Value;

use super::profile::ClientProfile;

/// The latest qBittorrent: the most common client on trackers today.
pub const DEFAULT_CLIENT_NAME: &str = "qBittorrent 5.3.1";

/// The built-in catalog, also the starting point for a user-edited copy.
pub const EMBEDDED_JSON: &str = include_str!("../../data/clients.json");

#[derive(Debug, Clone)]
pub struct ClientFamily {
    pub name: String,
    versions: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct ClientCatalog {
    profiles: Vec<ClientProfile>,
    families: Vec<ClientFamily>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CatalogError(pub String);

impl ClientCatalog {
    pub fn new(profiles: Vec<ClientProfile>) -> Result<Self, CatalogError> {
        if profiles.is_empty() {
            return Err(CatalogError("The catalog needs at least one client.".into()));
        }
        let mut families: Vec<ClientFamily> = Vec::new();
        for (index, profile) in profiles.iter().enumerate() {
            let family = profile.family_name();
            match families.iter_mut().find(|f| f.name.eq_ignore_ascii_case(family)) {
                Some(existing) => existing.versions.push(index),
                None => families.push(ClientFamily {
                    name: family.to_owned(),
                    versions: vec![index],
                }),
            }
        }
        Ok(Self { profiles, families })
    }

    #[must_use]
    pub fn load_default() -> Self {
        Self::load(EMBEDDED_JSON).expect("the embedded clients.json is valid")
    }

    /// Reads a catalog: comments and trailing commas are allowed and property names ignore case.
    pub fn load(json: &str) -> Result<Self, CatalogError> {
        let options = jsonc_parser::ParseOptions {
            allow_comments: true,
            allow_trailing_commas: true,
            allow_loose_object_property_names: false,
            allow_missing_commas: false,
            allow_single_quoted_strings: false,
            allow_hexadecimal_numbers: false,
            allow_unary_plus_numbers: false,
            allow_bare_decimal_point_numbers: false,
            allow_non_finite_numbers: false,
            allow_extended_string_escapes: false,
        };
        let value: Value =
            jsonc_parser::parse_to_serde_value(json, &options).map_err(|e| CatalogError(e.to_string()))?;
        let Value::Array(items) = lowercase_keys(value) else {
            return Err(CatalogError("The client list must be a JSON array.".into()));
        };
        let mut profiles = Vec::with_capacity(items.len());
        for item in items {
            if !item.get("name").is_some_and(Value::is_string) {
                return Err(CatalogError("A client has no 'Name'.".into()));
            }
            let profile: ClientProfile = serde_json::from_value(item).map_err(|e| CatalogError(e.to_string()))?;
            profiles.push(profile);
        }
        Self::new(profiles)
    }

    pub fn load_file(path: &Path) -> Result<Self, CatalogError> {
        let text = std::fs::read_to_string(path).map_err(|e| CatalogError(e.to_string()))?;
        Self::load(&text)
    }

    #[must_use]
    pub fn profiles(&self) -> &[ClientProfile] {
        &self.profiles
    }

    #[must_use]
    pub fn families(&self) -> &[ClientFamily] {
        &self.families
    }

    /// The versions of a family in file order; the first one is the latest.
    pub fn versions<'a>(&'a self, family: &'a ClientFamily) -> impl Iterator<Item = &'a ClientProfile> {
        family.versions.iter().map(|&i| &self.profiles[i])
    }

    /// The profile with this name, ignoring case; the last one wins when names repeat.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ClientProfile> {
        self.profiles.iter().rev().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// The profile with this name. A removed version gets the latest version of the same client,
    /// and an unknown client gets the default one.
    #[must_use]
    pub fn get_or_default(&self, name: &str) -> &ClientProfile {
        if let Some(profile) = self.get(name) {
            return profile;
        }
        let same_client = self
            .families
            .iter()
            .filter(|family| !family.versions.is_empty() && starts_with_ignore_case(name, &format!("{} ", family.name)))
            .max_by_key(|family| family.name.len());
        if let Some(family) = same_client {
            return &self.profiles[family.versions[0]];
        }
        self.get(DEFAULT_CLIENT_NAME).unwrap_or(&self.profiles[0])
    }

    #[must_use]
    pub fn find_family(&self, name: &str) -> Option<&ClientFamily> {
        self.families.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    }
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len()
        && text.is_char_boundary(prefix.len())
        && text[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn lowercase_keys(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (k.to_lowercase(), lowercase_keys(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(lowercase_keys).collect()),
        other => other,
    }
}
