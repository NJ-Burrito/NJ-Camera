//! A person's own files. Each is a folder in the data folder holding a `pack.json` and what it
//! names, so that they load the same way as any pack. A broken one is skipped and named.

use open_camera_effect_core::{
    cube::{Cube, MAX_CUBE_BYTES},
    pack2::{Effect, Layer, PackV2, ParamSpec},
};
use open_camera_render::{Library, picture_size};
use std::{
    fs,
    io::{Cursor, Read},
    path::Path,
};

/// How many can be kept: each is read at every start.
const MOST: usize = 64;
const MAX_PACK: u64 = 512 * 1024;
/// A pack's art, or a picture as drawn.
const MAX_ART: u64 = 4 * 1024 * 1024;
const MAX_PACK_ART: usize = 64 * 1024 * 1024;
const MAX_PHOTO: u64 = 30 * 1024 * 1024;
const MAX_PIXELS: u64 = 40_000_000;

/// What a picture is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wear {
    Background,
    Hat,
    Glasses,
    Face,
}

impl Wear {
    pub fn name(self) -> &'static str {
        ["Background", "Hat", "Glasses", "On the face"][self as usize]
    }
}

/// One thing the person added.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    pub folder: String,
    pub name: String,
    pub effects: Vec<String>,
}

fn extension(file: &Path) -> String {
    file.extension()
        .map_or_else(String::new, |e| e.to_string_lossy().to_ascii_lowercase())
}

/// What the file can be. Empty for a colour table or a pack, where there is nothing to ask.
pub fn choices(file: &Path) -> Result<&'static [Wear], String> {
    use Wear::{Background, Face, Glasses, Hat};
    match extension(file).as_str() {
        "cube" | "json" => Ok(&[]),
        "png" => Ok(&[Background, Hat, Glasses, Face]),
        "jpg" | "jpeg" => Ok(&[Background]),
        "svg" => Ok(&[Hat, Glasses, Face]),
        _ => Err(
            "it is not a kind that can be added; choose a .cube, .png, .jpg, .svg or \
                  effect pack .json file"
                .into(),
        ),
    }
}

fn read(file: &Path, most: u64) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    fs::File::open(file)
        .and_then(|f| {
            if f.metadata()?.is_file() {
                f.take(most + 1).read_to_end(&mut data)
            } else {
                Err(std::io::Error::other("it is not a file"))
            }
        })
        .map_err(|e| format!("it cannot be read ({e}); check that it is still there"))?;
    if data.len() as u64 > most {
        return Err(format!(
            "it is larger than {} MB; make it smaller",
            most >> 20
        ));
    }
    Ok(data)
}

/// Loads every folder into `library`. Returns what is there and, in words, what was skipped.
pub fn load(library: &mut Library, dir: &Path) -> (Vec<Own>, Vec<String>) {
    let (mut own, mut problems) = (Vec::new(), Vec::new());
    let Ok(entries) = fs::read_dir(dir) else {
        return (own, problems);
    };
    let mut folders: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    folders.sort();
    if folders.len() > MOST {
        problems.push(format!("only {MOST} of your files are loaded; remove some"));
    }
    for folder in folders.into_iter().take(MOST) {
        let at = dir.join(&folder);
        let loaded = read(&at.join("pack.json"), MAX_PACK)
            .and_then(|b| String::from_utf8(b).map_err(|_| "pack.json is not text".into()))
            .and_then(|json| {
                // A file that trips a decoder must not stop the program from starting.
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    library.load_own(&json, &at).map_err(|e| e.to_string())
                }))
                .unwrap_or_else(|_| Err("it could not be read".into()))
            });
        match loaded {
            Ok(pack) if !pack.effects.is_empty() => own.push(Own {
                folder,
                name: pack.name,
                effects: pack.effects.into_iter().map(|e| e.id).collect(),
            }),
            Ok(_) => problems.push(format!("{folder}: its effects are already there")),
            Err(e) => problems.push(format!("{folder}: {e}")),
        }
    }
    (own, problems)
}

/// The file's name as it is shown: no control characters, not too long.
fn shown_name(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let mut name = String::new();
    for c in stem.chars().filter(|c| !c.is_control()) {
        if name.len() + c.len_utf8() > 90 {
            break;
        }
        name.push(c);
    }
    let name = name.trim();
    if name.is_empty() { "My file" } else { name }.to_owned()
}

/// A folder name and effect id that is free: plain letters only, so it cannot leave the folder
/// or be a name Windows keeps for itself.
fn free_id(name: &str, dir: &Path, library: &Library) -> String {
    let plain: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let words: Vec<&str> = plain.split('-').filter(|w| !w.is_empty()).collect();
    let mut base = words.join("-");
    base.truncate(32);
    let base = match base.trim_end_matches('-') {
        "" => "own-file".to_owned(),
        b => format!("own-{b}"),
    };
    (1..)
        .map(|n| {
            if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|id| !dir.join(id).exists() && library.get(id).is_none())
        .expect("some number is free")
}

/// Words to search by, from what it is and what the file is called.
fn tags(kind: &[&str], name: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    let lower = name.to_lowercase();
    let words = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| (2..=24).contains(&w.chars().count()));
    for tag in kind.iter().copied().chain(["mine", "own"]).chain(words) {
        if tags.len() < 16 && !tags.iter().any(|t| t == tag) {
            tags.push(tag.to_owned());
        }
    }
    tags
}

/// A photo or drawing as a PNG the renderer takes: turned upright and no larger than needed.
fn png(file: &Path, see_through: bool) -> Result<Vec<u8>, String> {
    use image::{DynamicImage, ImageDecoder, ImageReader};
    if fs::metadata(file).is_ok_and(|m| m.len() > MAX_PHOTO) {
        return Err("it is larger than 30 MB; save a smaller copy".into());
    }
    let broken = |e: &dyn std::fmt::Display| {
        format!("it is not a picture that can be read ({e}); save it again as PNG or JPG")
    };
    let mut decoder = ImageReader::open(file)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|e| broken(&e))?
        .into_decoder()
        .map_err(|e| broken(&e))?;
    let (w, h) = decoder.dimensions();
    // Checked before the pixels are given memory.
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(format!(
            "it is {w} by {h} pixels; save a copy of 40 megapixels or less"
        ));
    }
    let turn = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|e| broken(&e))?;
    picture.apply_orientation(turn);
    let mut side = 1920;
    while side >= 120 {
        let small = if picture.width().max(picture.height()) > side {
            picture.resize(side, side, image::imageops::FilterType::Triangle)
        } else {
            picture.clone()
        };
        let small = if see_through {
            DynamicImage::ImageRgba8(small.to_rgba8())
        } else {
            DynamicImage::ImageRgb8(small.to_rgb8())
        };
        let mut out = Cursor::new(Vec::new());
        small
            .write_to(&mut out, image::ImageFormat::Png)
            .map_err(|e| broken(&e))?;
        if out.get_ref().len() as u64 <= MAX_ART {
            return Ok(out.into_inner());
        }
        side = side * 3 / 4;
    }
    Err("it cannot be made small enough; choose a simpler picture".into())
}

fn param(name: &str, min: f32, max: f32, default: f32) -> ParamSpec {
    ParamSpec {
        name: name.into(),
        min,
        max,
        default,
        step: 0.05,
    }
}

/// A picture worn on the face: where it hangs and how wide, in face widths.
fn sprite(art: &str, wear: Wear, size: (u32, u32)) -> Layer {
    let shape = (size.1 as f32 / size.0.max(1) as f32).clamp(0.05, 2.5);
    let (landmark, widest, bend) = match wear {
        Wear::Hat => (10, 1.5, 40.0),
        Wear::Glasses => (168, 1.1, 28.0),
        _ => (4, 1.0, 40.0),
    };
    // A tall picture is made narrower, so that it does not cover everything.
    let width = f32::min(widest, 1.6 / shape);
    let offset = match wear {
        // Sits on the head: its lower edge a little below the top of the forehead.
        Wear::Hat => [0.0, width * shape * 0.35, -0.1],
        Wear::Glasses => [0.0, -0.035, 0.09],
        _ => [0.0, 0.0, 0.05],
    };
    Layer::Sprite {
        art: art.into(),
        landmark,
        offset,
        size: [width, width * shape],
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        bend,
        flip: false,
    }
}

type Files = Vec<(String, Vec<u8>)>;

/// The pack and the files a person's file becomes. Everything is read and checked here, before
/// anything is written.
fn prepare(
    file: &Path,
    wear: Option<Wear>,
    name: &str,
    id: &str,
    library: &Library,
) -> Result<(PackV2, Files), String> {
    let allowed = choices(file)?;
    let one = |category: &str, kind: &[&str], params, layer, files| {
        let effect = Effect {
            id: id.to_owned(),
            name: name.to_owned(),
            description: format!("Your own file, {category}."),
            category: category.to_owned(),
            tags: tags(kind, name),
            params,
            layers: vec![layer],
        };
        let pack = PackV2 {
            format_version: 2,
            id: id.to_owned(),
            name: name.to_owned(),
            author: "Me".into(),
            effects: vec![effect],
            looks: Vec::new(),
        };
        Ok((pack, files))
    };
    let worn = || {
        vec![
            param("size", 0.4, 2.0, 1.0),
            param("height", -0.6, 0.6, 0.0),
        ]
    };
    match (extension(file).as_str(), wear) {
        ("cube", _) => {
            let data = read(file, MAX_CUBE_BYTES as u64)?;
            Cube::parse(&data)?;
            one(
                "Colour",
                &["lut", "colour", "grade", "filter", "table"],
                vec![param("amount", 0.0, 1.0, 1.0)],
                Layer::Lut {
                    file: "table.cube".into(),
                    amount: 1.0,
                },
                vec![("table.cube".into(), data)],
            )
        }
        ("json", _) => prepare_pack(file, name, id, library),
        (_, None) => Err("say what it is: a background or something to wear".into()),
        (_, Some(wear)) if !allowed.contains(&wear) => Err(format!(
            "it cannot be used as {}; a background needs PNG or JPG, a thing to wear PNG or SVG",
            wear.name()
        )),
        (_, Some(Wear::Background)) => {
            let data = png(file, false)?;
            one(
                "Room",
                &["background", "backdrop", "room", "scene", "call"],
                Vec::new(),
                Layer::BackgroundImage {
                    art: "picture.png".into(),
                },
                vec![("picture.png".into(), data)],
            )
        }
        (kind, Some(wear)) => {
            let (art, data) = if kind == "svg" {
                let data = read(file, MAX_ART)?;
                if data.windows(6).any(|w| w == b"<image") {
                    return Err("it has a picture inside; export it as PNG instead".into());
                }
                ("picture.svg", data)
            } else {
                ("picture.png", png(file, true)?)
            };
            let size = picture_size(art, &data)?;
            let (category, words): (&str, &[&str]) = match wear {
                Wear::Hat => ("Head", &["hat", "headwear", "head", "cap", "wear"]),
                Wear::Glasses => ("Face", &["glasses", "eyewear", "specs", "face", "wear"]),
                _ => ("Face", &["mask", "sticker", "face", "paint", "wear"]),
            };
            one(
                category,
                words,
                worn(),
                sprite(art, wear, size),
                vec![(art.into(), data)],
            )
        }
    }
}

fn prepare_pack(
    file: &Path,
    name: &str,
    id: &str,
    library: &Library,
) -> Result<(PackV2, Files), String> {
    let json = String::from_utf8(read(file, MAX_PACK)?).map_err(|_| "it is not a text file")?;
    let mut pack = PackV2::parse(&json).map_err(|e| {
        format!("it is not an effect pack that can be read ({e:?}); ask its maker for a new copy")
    })?;
    let any = !pack.effects.is_empty();
    pack.effects.retain(|e| library.get(&e.id).is_none());
    if pack.effects.is_empty() {
        return Err(if any {
            "its effects are already here".into()
        } else {
            "it has no effects in it".into()
        });
    }
    // Its own id, so that two packs with one id keep their art apart. Looks are not kept.
    pack.id = id.to_owned();
    pack.looks.clear();
    let from = file.parent().unwrap_or(Path::new("."));
    let mut files: Files = Vec::new();
    let mut total = 0;
    for effect in &mut pack.effects {
        if effect.tags.is_empty() {
            effect.tags = tags(&["pack"], name);
        }
        for layer in &effect.layers {
            // The names were checked by `parse`: plain file names, no folders.
            let Some(art) = layer.art() else {
                continue;
            };
            if files.iter().any(|(n, _)| n == art) {
                continue;
            }
            let at = from.join(art);
            if !at.is_file() {
                if library.has_art(art) {
                    continue;
                }
                return Err(format!(
                    "{art} is missing; put it in the same folder as the pack"
                ));
            }
            let named = |e: String| format!("{art}: {e}");
            let data = if matches!(layer, Layer::Lut { .. }) {
                let data = read(&at, MAX_CUBE_BYTES as u64).map_err(named)?;
                Cube::parse(&data).map_err(named)?;
                data
            } else {
                let data = read(&at, MAX_ART).map_err(named)?;
                picture_size(art, &data).map_err(named)?;
                data
            };
            total += data.len();
            if total > MAX_PACK_ART {
                return Err("its files are over 64 MB together".into());
            }
            files.push((art.to_owned(), data));
        }
    }
    Ok((pack, files))
}

/// Copies the file into `dir`. `library` is what is there now, so that no id is taken twice.
pub fn add(dir: &Path, file: &Path, wear: Option<Wear>, library: &Library) -> Result<Own, String> {
    let kept = fs::read_dir(dir).map_or(0, |d| d.flatten().filter(|e| e.path().is_dir()).count());
    if kept >= MOST {
        return Err(format!(
            "{MOST} of your files are kept already; remove one first"
        ));
    }
    let name = shown_name(file);
    let id = free_id(&name, dir, library);
    let (pack, files) = prepare(file, wear, &name, &id, library)?;
    let json = pack
        .to_json()
        .map_err(|e| format!("it cannot be kept ({e:?})"))?;
    let folder = dir.join(&id);
    let written = fs::create_dir_all(dir)
        .and_then(|()| fs::create_dir(&folder))
        .and_then(|()| {
            for (name, data) in &files {
                fs::write(folder.join(name), data)?;
            }
            // Last, so that a half-written folder does not load.
            fs::write(folder.join("pack.json"), json)
        });
    if let Err(e) = written {
        if folder.is_dir()
            && let Err(left) = crate::shell::recycle(&folder)
        {
            eprintln!("A half-copied file was left behind: {left}");
        }
        return Err(format!(
            "it could not be saved ({e}); check the free space on the disk"
        ));
    }
    Ok(Own {
        folder: id,
        name: pack.name,
        effects: pack.effects.into_iter().map(|e| e.id).collect(),
    })
}

/// Takes one folder away with `bin`, which is the Recycle Bin.
pub fn remove(
    dir: &Path,
    folder: &str,
    bin: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let plain = !folder.is_empty()
        && folder
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    let at = dir.join(folder);
    if !plain || !at.is_dir() {
        return Err("it is no longer there".into());
    }
    bin(&at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const CUBE: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

    /// A folder of its own, outside the person's data.
    fn folder(name: &str) -> PathBuf {
        // The time too: Windows gives a process an earlier one's number, and its files stay.
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let run = format!("{}-{now}", std::process::id());
        let dir = std::env::temp_dir().join(format!("oc-own-{name}-{run}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, data).unwrap();
        path
    }

    fn picture(dir: &Path, name: &str, width: u32, height: u32) -> PathBuf {
        let path = dir.join(name);
        image::RgbImage::from_pixel(width, height, image::Rgb([20, 120, 200]))
            .save(&path)
            .unwrap();
        path
    }

    #[test]
    fn each_kind_is_copied_tagged_and_found_again_at_the_next_start() {
        let (from, dir) = (folder("from"), folder("kept"));
        let mut library = Library::builtin();
        let drawing = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="red"/></svg>"#;
        let pack = br#"{"format_version":2,"id":"p","name":"Theirs","author":"a","effects":[
            {"id":"their-look","name":"Theirs","description":"d",
             "layers":[{"type":"background_image","art":"wall.png"}]}]}"#;
        picture(&from, "wall.png", 32, 16);
        let added = [
            (file(&from, "Warm Evening.cube", CUBE.as_bytes()), None),
            (
                picture(&from, "beach day.jpg", 3000, 1500),
                Some(Wear::Background),
            ),
            (file(&from, "red cap.svg", drawing), Some(Wear::Hat)),
            (picture(&from, "specs.png", 64, 24), Some(Wear::Glasses)),
            (picture(&from, "وجه.png", 16, 16), Some(Wear::Face)),
            (file(&from, "friends.json", pack), None),
        ]
        .map(|(file, wear)| {
            let own = add(&dir, &file, wear, &library).unwrap();
            // What the app does next: load again, so that no id is taken twice.
            library = Library::builtin();
            assert!(load(&mut library, &dir).1.is_empty());
            own
        });
        let mut library = Library::builtin();
        let (own, problems) = load(&mut library, &dir);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(own.len(), added.len());
        for added in &added {
            assert!(own.contains(added), "{added:?}");
            let effect = library.get(&added.effects[0]).unwrap();
            assert!(effect.tags.len() >= 3, "{:?}", effect.tags);
        }
        let tags = &library.get("own-warm-evening").unwrap().tags;
        assert!(
            ["lut", "warm", "evening"]
                .iter()
                .all(|t| tags.iter().any(|x| x == t))
        );
        assert_eq!(library.get(&added[4].effects[0]).unwrap().name, "وجه");
        assert!(library.is_background(&added[1].effects[0]));
        // The large photo was made smaller.
        let small = image::image_dimensions(dir.join("own-beach-day/picture.png")).unwrap();
        assert_eq!(small, (1920, 960));
        // The same file twice is two things.
        let again = add(&dir, &from.join("Warm Evening.cube"), None, &library).unwrap();
        assert_eq!(again.folder, "own-warm-evening-2");
    }

    #[test]
    fn hostile_files_are_refused_in_words_and_nothing_is_written() {
        let (from, dir) = (folder("bad-from"), folder("bad-kept").join("own"));
        let library = Library::builtin();
        let huge_png = [
            b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(),
            &[0, 1, 0, 0, 0, 1, 0, 0, 8, 6, 0, 0, 0, 0, 0, 0, 0],
        ]
        .concat();
        let pack = |art: &str| {
            format!(
                r#"{{"format_version":2,"id":"p","name":"P","author":"a","effects":[
                {{"id":"x","name":"X","description":"d",
                  "layers":[{{"type":"background_image","art":"{art}"}}]}}]}}"#
            )
        };
        let cases: [(&str, Vec<u8>, Option<Wear>, &str); 11] = [
            ("cut.cube", CUBE[..38].into(), None, "cut short"),
            (
                "big.cube",
                vec![b'#'; MAX_CUBE_BYTES + 1],
                None,
                "larger than 16 MB",
            ),
            (
                "photo.jpg",
                b"\xff\xd8\xff junk".to_vec(),
                Some(Wear::Background),
                "not a picture",
            ),
            ("bomb.png", huge_png, Some(Wear::Background), ""),
            ("cut.svg", b"<svg".to_vec(), Some(Wear::Hat), "picture.svg"),
            (
                "in.svg",
                b"<svg><image href='data:x'/></svg>".to_vec(),
                Some(Wear::Face),
                "inside",
            ),
            ("run.exe", b"MZ".to_vec(), None, "not a kind"),
            ("junk.json", b"{}".to_vec(), None, "not an effect pack"),
            (
                "out.json",
                pack("../cut.cube").into_bytes(),
                None,
                "not an effect pack",
            ),
            (
                "lost.json",
                pack("lost.png").into_bytes(),
                None,
                "lost.png is missing",
            ),
            (
                "flat.svg",
                b"<svg/>".to_vec(),
                Some(Wear::Background),
                "cannot be used",
            ),
        ];
        for (name, data, wear, says) in cases {
            let error = add(&dir, &file(&from, name, &data), wear, &library).unwrap_err();
            assert!(error.contains(says) && !error.is_empty(), "{name}: {error}");
        }
        assert!(add(&dir, &from.join("gone.cube"), None, &library).is_err());
        assert!(!dir.exists(), "a refused file left something behind");
    }

    #[test]
    fn a_broken_folder_is_named_and_the_rest_still_loads() {
        let (from, dir) = (folder("start-from"), folder("start-kept"));
        add(
            &dir,
            &file(&from, "good.cube", CUBE.as_bytes()),
            None,
            &Library::builtin(),
        )
        .unwrap();
        for (name, json) in [("empty", ""), ("junk", "not json")] {
            fs::create_dir_all(dir.join(name)).unwrap();
            file(&dir.join(name), "pack.json", json.as_bytes());
        }
        fs::create_dir_all(dir.join("bare")).unwrap();
        // A table that was cut after it was added.
        add(
            &dir,
            &file(&from, "later.cube", CUBE.as_bytes()),
            None,
            &Library::builtin(),
        )
        .unwrap();
        file(&dir.join("own-later"), "table.cube", &CUBE.as_bytes()[..32]);
        let mut library = Library::builtin();
        let (own, problems) = load(&mut library, &dir);
        assert_eq!(own.len(), 1, "{own:?}");
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(
            problems
                .iter()
                .any(|p| p.starts_with("own-later") && p.contains("cut short"))
        );
    }

    #[test]
    fn removing_takes_one_folder_through_the_bin_and_nothing_outside() {
        let dir = folder("remove");
        fs::create_dir_all(dir.join("own-a")).unwrap();
        for bad in ["", "..", ".", "a/b", "c:", "missing"] {
            assert!(remove(&dir, bad, |_| panic!("{bad}")).is_err());
        }
        let mut binned = None;
        remove(&dir, "own-a", |p| {
            binned = Some(p.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(binned, Some(dir.join("own-a")));
    }
}
