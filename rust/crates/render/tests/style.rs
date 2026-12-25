//! Styles and colour tables from files. These need a graphics adapter.

use std::{collections::HashSet, fmt::Write as _, path::PathBuf};

use open_camera_effect_core::{
    framing::Framing,
    pack2::{Stack, StackItem},
    picture::PictureSettings,
};
use open_camera_render::{Frame, Library, Renderer, Scene};

const W: u32 = 1280;
const H: u32 = 720;

fn styles(library: &Library) -> Vec<&open_camera_effect_core::pack2::Effect> {
    library
        .effects()
        .iter()
        .filter(|e| e.category == "Style")
        .collect()
}

/// Gradients, hard edges and a little noise.
fn picture(width: u32, height: u32) -> Vec<u8> {
    (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            let block = u32::from((x / 97 + y / 61) % 2 == 0) * 60;
            let noise = (i.wrapping_mul(2_654_435_761) >> 27) as u8;
            [
                (x * 200 / width) as u8 + noise,
                (y * 190 / height + block) as u8,
                (40 + block * 2 + x % 50) as u8,
            ]
        })
        .collect()
}

fn draw(
    renderer: &mut Renderer,
    library: &Library,
    rgb: &[u8],
    stack: Stack,
    time: f64,
) -> Vec<u8> {
    let frame = Frame {
        rgb,
        width: W,
        height: H,
    };
    let scene = Scene {
        faces: &[],
        mask: None,
        stack: &stack,
        framing: &Framing::default(),
        picture: &PictureSettings::default(),
        time,
    };
    renderer.render(library, &frame, &scene).unwrap();
    let (rgba, ..) = renderer.read_rgba().unwrap();
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect()
}

fn one(id: &str, strength: f32) -> Stack {
    let mut item = StackItem::new(id);
    item.strength = strength;
    Stack { items: vec![item] }
}

/// Parts of the picture's bytes that moved by more than 8.
fn changed(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let n = a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 8).count();
    n as f64 / a.len() as f64
}

#[test]
fn there_are_sixteen_styles_with_names_and_six_good_tags() {
    let library = Library::builtin();
    let styles = styles(&library);
    assert!(styles.len() >= 16, "{}", styles.len());
    let ids: HashSet<&str> = library.effects().iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        ids.len(),
        library.effects().len(),
        "two effects share an id"
    );
    for effect in styles {
        let name = effect.name.to_lowercase();
        let unique: HashSet<&String> = effect.tags.iter().collect();
        assert!(
            !effect.description.is_empty() && !effect.params.is_empty(),
            "{}",
            effect.id
        );
        assert!((6..=16).contains(&unique.len()), "{}", effect.id);
        assert_eq!(unique.len(), effect.tags.len(), "{}", effect.id);
        for tag in &effect.tags {
            assert!((2..=24).contains(&tag.chars().count()), "{tag}");
            assert_eq!(*tag, tag.to_lowercase());
            assert!(*tag != name && tag != "effect" && tag != "cool", "{tag}");
        }
    }
}

#[test]
fn every_style_changes_the_picture_and_no_strength_does_not() {
    let library = Library::builtin();
    let mut renderer = Renderer::headless().unwrap();
    let rgb = picture(W, H);
    let plain = draw(&mut renderer, &library, &rgb, Stack::default(), 0.0);
    for effect in styles(&library) {
        let drawn = draw(&mut renderer, &library, &rgb, one(&effect.id, 1.0), 0.0);
        assert!(changed(&plain, &drawn) > 0.02, "{}", effect.id);
        let off = draw(&mut renderer, &library, &rgb, one(&effect.id, 0.0), 0.0);
        assert_eq!(off, plain, "{}: strength 0", effect.id);
        let mut none = one(&effect.id, 1.0);
        none.items[0].params.insert("amount".into(), 0.0);
        let off = draw(&mut renderer, &library, &rgb, none, 0.0);
        assert!(
            off.iter().zip(&plain).all(|(a, b)| a.abs_diff(*b) <= 1),
            "{}: amount 0",
            effect.id
        );
    }
}

/// Flashing is brightness going up and down fast; the glitch must do neither.
#[test]
fn the_glitch_moves_less_than_three_times_a_second_and_never_flashes() {
    let library = Library::builtin();
    let mut renderer = Renderer::headless().unwrap();
    let rgb = picture(W, H);
    let mean = |p: &[u8]| p.iter().map(|v| f64::from(*v)).sum::<f64>() / p.len() as f64;
    let mut last = draw(&mut renderer, &library, &rgb, one("style-glitch", 1.0), 0.0);
    let (start, mut changes) = (mean(&last), 0);
    for i in 1..150 {
        let now = draw(
            &mut renderer,
            &library,
            &rgb,
            one("style-glitch", 1.0),
            f64::from(i) / 30.0,
        );
        changes += u32::from(now != last);
        assert!(
            (mean(&now) - start).abs() < 3.0,
            "brightness jumped at frame {i}"
        );
        last = now;
    }
    assert!(changes < 15, "{changes} changes in 5 seconds");
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oc-style-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A library holding one table as the effect `t`.
fn table(name: &str, text: &str) -> Library {
    let dir = folder(name);
    std::fs::write(dir.join("t.cube"), text).unwrap();
    let mut library = Library::builtin();
    let pack = r#"{"format_version":2,"id":"p","name":"P","author":"a","effects":[
        {"id":"t","name":"T","description":"d","layers":[{"type":"lut","file":"t.cube"}]}]}"#;
    library.load_pack(pack, Some(&dir)).unwrap();
    library
}

fn cube(n: u32, one_d: bool, map: impl Fn([f32; 3]) -> [f32; 3]) -> String {
    let mut text = format!("LUT_{}_SIZE {n}\n", if one_d { "1D" } else { "3D" });
    for i in 0..if one_d { n } else { n * n * n } {
        let at = if one_d {
            [i, i, i]
        } else {
            [i % n, i / n % n, i / n / n]
        };
        let [r, g, b] = map(at.map(|v| v as f32 / (n - 1) as f32));
        writeln!(text, "{r} {g} {b}").unwrap();
    }
    text
}

#[test]
fn a_table_that_changes_nothing_stays_within_2() {
    let mut renderer = Renderer::headless().unwrap();
    let rgb = picture(W, H);
    for (n, one_d) in [
        (2, false),
        (17, false),
        (33, false),
        (65, false),
        (2, true),
        (4096, true),
    ] {
        let library = table(&format!("same-{n}-{one_d}"), &cube(n, one_d, |c| c));
        let plain = draw(&mut renderer, &library, &rgb, Stack::default(), 0.0);
        let drawn = draw(&mut renderer, &library, &rgb, one("t", 1.0), 0.0);
        let most = plain
            .iter()
            .zip(&drawn)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(most <= 2, "size {n}, 1D {one_d}: {most}");
    }
}

#[test]
fn a_table_keeps_its_axes_and_its_domain() {
    let mut renderer = Renderer::headless().unwrap();
    let rgb = [200, 100, 40].repeat((W * H) as usize);
    // Red, green and blue change places, so a mixed-up axis shows.
    for one_d in [false, true] {
        let text = if one_d {
            cube(33, true, |[r, g, b]| [1.0 - r, g, b * 0.5])
        } else {
            cube(17, false, |[r, g, b]| [b, r, g])
        };
        let library = table(&format!("axes-{one_d}"), &text);
        let drawn = draw(&mut renderer, &library, &rgb, one("t", 1.0), 0.0);
        let want: [u8; 3] = if one_d { [55, 100, 20] } else { [40, 200, 100] };
        assert!(
            drawn[..3].iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 2),
            "{:?}",
            &drawn[..3]
        );
    }
    // An input of 0..2: a camera's white is the middle of the table.
    let text = format!("DOMAIN_MAX 2 2 2\n{}", cube(9, false, |c| c));
    let library = table("domain", &text);
    let drawn = draw(&mut renderer, &library, &rgb, one("t", 1.0), 0.0);
    assert!(
        drawn[0].abs_diff(100) <= 2 && drawn[1].abs_diff(50) <= 2,
        "{:?}",
        &drawn[..3]
    );
}

#[test]
fn a_broken_table_is_refused_when_loaded() {
    let dir = folder("broken");
    std::fs::write(dir.join("t.cube"), "LUT_3D_SIZE 33\n0 0 0\n").unwrap();
    let pack = r#"{"format_version":2,"id":"p","name":"P","author":"a","effects":[
        {"id":"t","name":"T","description":"d","layers":[{"type":"lut","file":"t.cube"}]}]}"#;
    let error = Library::builtin().load_pack(pack, Some(&dir)).unwrap_err();
    assert!(error.to_string().contains("cut short"), "{error}");
    // A PNG that claims to be enormous is refused from its header.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend([0, 1, 0, 0, 0, 1, 0, 0, 8, 6, 0, 0, 0]);
    let error = open_camera_render::picture_size("big.PNG", &png).unwrap_err();
    assert!(error.contains("larger than"), "{error}");
}
