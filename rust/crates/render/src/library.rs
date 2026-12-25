//! The effects on offer: the built-in ones plus any loaded packs.

use std::{
    collections::HashMap,
    io::Read,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use open_camera_effect_core::{
    PackError,
    cube::{Cube, MAX_CUBE_BYTES},
    pack2::{Effect, Layer, PackV2},
};

use crate::art::MAX_ART_BYTES;

#[derive(Debug)]
pub enum LibraryError {
    Pack(PackError),
    Art(String),
}

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pack(error) => write!(f, "effect pack: {error:?}"),
            Self::Art(message) => write!(f, "effect art: {message}"),
        }
    }
}

impl std::error::Error for LibraryError {}

impl From<PackError> for LibraryError {
    fn from(error: PackError) -> Self {
        Self::Pack(error)
    }
}

/// Tells a renderer that what it keeps by name may be another file by now.
fn stamp() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Default)]
pub struct Library {
    pub(crate) stamp: u64,
    /// Colour tables by the name the layers use.
    luts: HashMap<String, Arc<Cube>>,
    effects: Vec<Effect>,
    /// Art by the name the layers use: file bytes.
    art: HashMap<String, Vec<u8>>,
}

impl Library {
    pub fn builtin() -> Self {
        let effects = [
            include_str!("../assets/effects.json"),
            include_str!("../assets/effects-style.json"),
            include_str!("../assets/effects-tag.json"),
        ]
        .into_iter()
        .flat_map(|json| PackV2::parse(json).expect("built-in pack").effects)
        .collect();
        let art = crate::builtin_art::ART
            .iter()
            .map(|(name, svg)| ((*name).to_owned(), svg.as_bytes().to_vec()))
            .collect();
        Self {
            stamp: stamp(),
            luts: HashMap::new(),
            effects,
            art,
        }
    }

    pub fn effects(&self) -> &[Effect] {
        &self.effects
    }

    pub fn get(&self, id: &str) -> Option<&Effect> {
        self.effects.iter().find(|e| e.id == id)
    }

    pub fn is_background(&self, id: &str) -> bool {
        self.get(id).is_some_and(Effect::is_background)
    }

    pub(crate) fn art(&self, name: &str) -> Option<&[u8]> {
        self.art.get(name).map(Vec::as_slice)
    }

    pub(crate) fn lut(&self, name: &str) -> Option<&Arc<Cube>> {
        self.luts.get(name)
    }

    /// Whether `name` is a picture this library already has.
    pub fn has_art(&self, name: &str) -> bool {
        self.art.contains_key(name)
    }

    /// Adds a version 1 or 2 pack and returns it. Art is read from `art_dir` (usually the pack's
    /// folder); names the built-in art already has are used as they are.
    /// An effect with an id that is already there replaces it.
    pub fn load_pack(
        &mut self,
        json: &str,
        art_dir: Option<&Path>,
    ) -> Result<PackV2, LibraryError> {
        self.add(PackV2::parse(json)?, art_dir)
    }

    /// Like [`Library::load_pack`], but an effect already there is kept, not replaced.
    pub fn load_own(&mut self, json: &str, dir: &Path) -> Result<PackV2, LibraryError> {
        let mut pack = PackV2::parse(json)?;
        pack.effects.retain(|e| self.get(&e.id).is_none());
        self.add(pack, Some(dir))
    }

    fn add(&mut self, mut pack: PackV2, art_dir: Option<&Path>) -> Result<PackV2, LibraryError> {
        let mut added = HashMap::new();
        let mut tables = HashMap::new();
        for effect in &mut pack.effects {
            for layer in &mut effect.layers {
                let Some(name) = layer.art().map(str::to_owned) else {
                    continue;
                };
                if self.art.contains_key(&name) && !art_dir.is_some_and(|d| d.join(&name).is_file())
                {
                    continue;
                }
                let dir = art_dir
                    .ok_or_else(|| LibraryError::Art(format!("{name}: the pack has no folder")))?;
                // A pack's own file is stored under the pack's id, so packs cannot
                // overwrite each other's art or the built-in one.
                let key = format!("{}/{name}", pack.id);
                let table = matches!(layer, Layer::Lut { .. });
                let most = if table {
                    MAX_CUBE_BYTES as u64
                } else {
                    MAX_ART_BYTES
                };
                let mut data = Vec::new();
                std::fs::File::open(dir.join(&name))
                    .and_then(|f| f.take(most + 1).read_to_end(&mut data))
                    .map_err(|e| LibraryError::Art(format!("{name}: {e}")))?;
                if data.len() as u64 > most {
                    return Err(LibraryError::Art(format!(
                        "{name}: over {} MiB",
                        most >> 20
                    )));
                }
                // Read through now, so a broken file is named at once and never drawn.
                if table {
                    let cube = Cube::parse(&data)
                        .map_err(|e| LibraryError::Art(format!("{name}: {e}")))?;
                    tables.insert(key.clone(), Arc::new(cube));
                } else {
                    crate::art::rasterize(&name, &data, 16).map_err(LibraryError::Art)?;
                    added.insert(key.clone(), data);
                }
                set_art(layer, key);
            }
        }
        self.art.extend(added);
        self.luts.extend(tables);
        self.stamp = stamp();
        for effect in &pack.effects {
            match self.effects.iter_mut().find(|e| e.id == effect.id) {
                Some(old) => *old = effect.clone(),
                None => self.effects.push(effect.clone()),
            }
        }
        Ok(pack)
    }
}

fn set_art(layer: &mut Layer, name: String) {
    match layer {
        Layer::Sprite { art, .. }
        | Layer::Paint { art, .. }
        | Layer::Particles { art, .. }
        | Layer::BackgroundImage { art }
        | Layer::Overlay { art, .. }
        | Layer::Lut { file: art, .. } => *art = name,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_effect_has_its_art_and_it_draws() {
        let library = Library::builtin();
        assert!(library.effects().len() >= 24);
        for effect in library.effects() {
            for layer in &effect.layers {
                if let Some(name) = layer.art() {
                    let data = library
                        .art(name)
                        .unwrap_or_else(|| panic!("{}: missing {name}", effect.id));
                    let art = crate::art::rasterize(name, data, 256).unwrap();
                    assert!(art.levels[0].iter().any(|v| *v != 0), "{name} is blank");
                }
            }
        }
    }

    #[test]
    fn every_built_in_effect_has_six_or_more_tags() {
        // The pack reader has already refused repeats and bad spellings.
        for effect in Library::builtin().effects() {
            let tags = &effect.tags;
            assert!(tags.len() >= 6, "{}: {tags:?}", effect.id);
            // What moves by itself or waits for a trigger says so, for the Face tab.
            if effect
                .layers
                .iter()
                .any(|l| matches!(l, Layer::Particles { .. }))
            {
                assert!(tags.iter().any(|t| t == "animated"), "{}", effect.id);
            }
            assert!(
                !tags.iter().any(|t| t == "effect" || t == "cool"),
                "{}: filler",
                effect.id
            );
        }
    }

    #[test]
    fn a_pack_cannot_reach_outside_its_folder() {
        let json = r#"{"format_version":2,"id":"p","name":"P","author":"a","effects":[
          {"id":"e","name":"E","description":"d",
           "layers":[{"type":"background_image","art":"missing.svg"}]}]}"#;
        assert!(Library::builtin().load_pack(json, None).is_err());
    }
}
