use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::EffectSettings;

const MAX_PACK_BYTES: usize = 256 * 1024;
const MAX_PRESETS: usize = 100;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EffectPack {
    pub format_version: u32,
    pub id: String,
    pub name: String,
    pub author: String,
    pub effects: Vec<EffectPreset>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EffectPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default = "default_category")]
    pub category: String,
    /// What people type to find it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub settings: EffectSettings,
}

pub(crate) fn default_category() -> String {
    "Looks".to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackError {
    TooLarge,
    InvalidJson(String),
    UnsupportedVersion(u32),
    InvalidIdentifier,
    InvalidText,
    InvalidPresetCount,
    DuplicatePresetId(String),
    InvalidSettings,
}

impl EffectPack {
    pub fn parse(json: &str) -> Result<Self, PackError> {
        if json.len() > MAX_PACK_BYTES {
            return Err(PackError::TooLarge);
        }
        let pack: Self = serde_json::from_str(json)
            .map_err(|error| PackError::InvalidJson(error.to_string()))?;
        pack.validate()?;
        Ok(pack)
    }

    pub fn to_json(&self) -> Result<String, PackError> {
        self.validate()?;
        serde_json::to_string_pretty(self)
            .map_err(|error| PackError::InvalidJson(error.to_string()))
    }

    pub fn validate(&self) -> Result<(), PackError> {
        if self.format_version != 1 {
            return Err(PackError::UnsupportedVersion(self.format_version));
        }
        if !valid_identifier(&self.id) {
            return Err(PackError::InvalidIdentifier);
        }
        if !valid_text(&self.name, 96) || !valid_text(&self.author, 96) {
            return Err(PackError::InvalidText);
        }
        if self.effects.is_empty() || self.effects.len() > MAX_PRESETS {
            return Err(PackError::InvalidPresetCount);
        }

        let mut ids = HashSet::with_capacity(self.effects.len());
        for effect in &self.effects {
            if !valid_identifier(&effect.id) {
                return Err(PackError::InvalidIdentifier);
            }
            if !valid_text(&effect.name, 96) || !valid_text(&effect.description, 512) {
                return Err(PackError::InvalidText);
            }
            if !valid_text(&effect.category, 48) {
                return Err(PackError::InvalidText);
            }
            if !crate::pack2::valid_tags(&effect.tags) {
                return Err(PackError::InvalidText);
            }
            if !ids.insert(effect.id.as_str()) {
                return Err(PackError::DuplicatePresetId(effect.id.clone()));
            }
            effect.settings.validate()?;
        }
        Ok(())
    }
}

pub(crate) fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 48
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

pub(crate) fn valid_text(value: &str, max_bytes: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max_bytes && !value.chars().any(char::is_control)
}
