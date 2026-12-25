//! Art and words on the picture, the tone behind the person and the light on a face.
//! These need a graphics adapter.

use open_camera_effect_core::{
    framing::Framing,
    pack2::{Stack, StackItem, Words},
    picture::PictureSettings,
};
use open_camera_render::{Face, Frame, Library, Mask, Renderer, Scene};

const W: u32 = 320;
const H: u32 = 240;

fn library() -> Library {
    let dir = std::env::temp_dir().join("oc-layers");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("red.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><rect width="20" height="10" fill="#ff0000"/></svg>"##,
    )
    .unwrap();
    for (name, colour) in [
        ("white", "#ffffff"),
        ("black", "#000000"),
        ("grey", "#808080"),
    ] {
        std::fs::write(
            dir.join(format!("{name}.svg")),
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8" fill="{colour}"/></svg>"#
            ),
        )
        .unwrap();
    }
    let bits = |extra: &str| {
        format!(
            r#"{{"type":"particles","art":"white.svg","trigger":"always","count":200,"size":0.15,
                "spread":0,"life":1,{extra}}}"#
        )
    };
    let effect = |id: &str, layer: &str| {
        format!(r#"{{"id":"{id}","name":"n","description":"d","layers":[{layer}]}}"#)
    };
    let effects = [
        effect("always", &bits(r#""fall":0.1"#)),
        effect("snow", &bits(r#""fall":0.5,"origin":"frame_top""#)),
        effect(
            "behind",
            &bits(r#""fall":0.1,"origin":"frame","behind":true"#),
        ),
        effect(
            "soft-white",
            r#"{"type":"paint","art":"white.svg","blend":"soft_light"}"#,
        ),
        effect(
            "soft-black",
            r#"{"type":"paint","art":"black.svg","blend":"soft_light"}"#,
        ),
        effect(
            "soft-grey",
            r#"{"type":"paint","art":"grey.svg","blend":"soft_light"}"#,
        ),
        effect(
            "corner",
            r#"{"type":"overlay","art":"red.svg","anchor":"bottom_right","size":0.25,"margin":0.05}"#,
        ),
        effect(
            "whole",
            r#"{"type":"overlay","art":"red.svg","opacity":0.5}"#,
        ),
        effect(
            "tag",
            r#"{"type":"text","text":"Hello","size":0.1,"plate":[0,0,255,255]}"#,
        ),
        effect(
            "dim",
            r#"{"type":"background_tone","dim":0.8,"saturation":0}"#,
        ),
        effect("lit", r#"{"type":"face_light","strength":1,"warmth":0}"#),
        effect("flip", r#"{"type":"color","settings":{"mirror":true}}"#),
    ];
    let mut library = Library::builtin();
    library
        .load_pack(
            &format!(
                r#"{{"format_version":2,"id":"t","name":"t","author":"t","effects":[{}]}}"#,
                effects.join(",")
            ),
            Some(&dir),
        )
        .unwrap();
    library
}

/// A flat skin-like colour everywhere.
fn picture() -> Vec<u8> {
    [120_u8, 80, 60].repeat((W * H) as usize)
}

fn face() -> Face {
    let points = open_camera_face::mesh::CANONICAL
        .positions
        .iter()
        .map(|p| [160.0 + p[0] * 5.0, 110.0 - p[1] * 5.0, -p[2] * 5.0])
        .collect();
    Face::from_landmarks(0, points)
}

/// The person fills the middle half.
fn mask() -> Mask {
    let data = (0..64 * 48)
        .map(|i| {
            let x = i % 64;
            if (16..48).contains(&x) { 255 } else { 0 }
        })
        .collect();
    Mask {
        width: 64,
        height: 48,
        data,
    }
}

fn draw(
    renderer: &mut Renderer,
    library: &Library,
    items: Vec<StackItem>,
    rgb: &[u8],
    mask: Option<&Mask>,
) -> Vec<u8> {
    draw_on(renderer, library, items, rgb, mask, &[face()])
}

fn draw_on(
    renderer: &mut Renderer,
    library: &Library,
    items: Vec<StackItem>,
    rgb: &[u8],
    mask: Option<&Mask>,
    faces: &[Face],
) -> Vec<u8> {
    let stack = Stack { items };
    let scene = Scene {
        faces,
        mask,
        stack: &stack,
        framing: &Framing::default(),
        picture: &PictureSettings::default(),
        time: 0.0,
    };
    let frame = Frame {
        rgb,
        width: W,
        height: H,
    };
    renderer.render(library, &frame, &scene).unwrap();
    renderer.read_rgba().unwrap().0.to_vec()
}

fn shot(renderer: &mut Renderer, library: &Library, items: Vec<StackItem>) -> Vec<u8> {
    draw(renderer, library, items, &picture(), Some(&mask()))
}

fn at(rgba: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * W + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

const SKIN: [u8; 3] = [120, 80, 60];

#[test]
fn art_sits_at_its_anchor_over_everything_and_is_never_mirrored() {
    let library = library();
    let mut renderer = Renderer::headless().unwrap();
    // 60 high and 120 wide, 12 from the right and the bottom. Worn before a mirror, on top of
    // it all the same, and on the same side.
    let out = shot(
        &mut renderer,
        &library,
        vec![StackItem::new("corner"), StackItem::new("flip")],
    );
    assert_eq!(at(&out, 250, 200), [255, 0, 0]);
    assert_eq!(at(&out, 192, 172), [255, 0, 0]);
    for (x, y) in [(183, 200), (313, 200), (250, 163), (250, 231), (60, 200)] {
        assert_eq!(at(&out, x, y), SKIN, "({x}, {y}) is outside it");
    }
    let out = shot(&mut renderer, &library, vec![StackItem::new("whole")]);
    for (x, y) in [(0, 0), (319, 239)] {
        let [r, g, _] = at(&out, x, y);
        assert!(r.abs_diff(188) <= 2 && g.abs_diff(40) <= 2, "{r} {g}");
    }
}

#[test]
fn words_are_laid_on_the_picture_and_a_worn_piece_brings_its_own() {
    let library = library();
    let mut renderer = Renderer::headless().unwrap();
    let blue = |out: &[u8]| {
        out.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] == 255 && p[0] == 0)
            .count()
    };
    let out = shot(&mut renderer, &library, vec![StackItem::new("tag")]);
    let short = blue(&out);
    assert!(short > 200, "the plate: {short}");
    // Bottom left, inside the margin.
    assert_eq!(at(&out, 2, 2), SKIN);
    assert_eq!(at(&out, 300, 220), SKIN);
    let mut own = StackItem::new("tag");
    own.text = Some(Words("A much longer name indeed".into()));
    assert!(blue(&shot(&mut renderer, &library, vec![own.clone()])) > 2 * short);
    own.text = Some(Words(String::new()));
    assert_eq!(blue(&shot(&mut renderer, &library, vec![own])), 0);
}

#[test]
fn the_tone_changes_only_what_is_behind() {
    let library = library();
    let mut renderer = Renderer::headless().unwrap();
    let out = shot(&mut renderer, &library, vec![StackItem::new("dim")]);
    assert_eq!(at(&out, 160, 20), SKIN, "the person is left alone");
    let [r, g, b] = at(&out, 10, 120);
    assert!(
        r < 40 && r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1,
        "{r} {g} {b}"
    );
}

#[test]
fn the_light_is_on_the_face_and_keeps_its_hue() {
    let library = library();
    let mut renderer = Renderer::headless().unwrap();
    let out = shot(&mut renderer, &library, vec![StackItem::new("lit")]);
    let [r, g, b] = at(&out, 160, 110);
    assert!(r > 140, "lighter: {r}");
    let ratio = |v: u8, of: u8| f32::from(v) / f32::from(of);
    assert!(
        (ratio(r, 120) - ratio(g, 80)).abs() < 0.03 && (ratio(r, 120) - ratio(b, 60)).abs() < 0.03
    );
    // The background, and the person away from the face.
    for (x, y) in [(10, 110), (300, 110), (100, 230)] {
        assert_eq!(at(&out, x, y), SKIN, "({x}, {y})");
    }
    // Stronger as the slider says.
    let mut half = StackItem::new("lit");
    half.strength = 0.5;
    let less = at(&shot(&mut renderer, &library, vec![half]), 160, 110)[0];
    assert!(less > 122 && less < r, "{less}");
}

#[test]
fn a_warp_bends_the_person_and_leaves_the_room_straight() {
    let library = library();
    let mut renderer = Renderer::headless().unwrap();
    let stripes: Vec<u8> = (0..W * H)
        .flat_map(|i| {
            [if ((i % W) / 4).is_multiple_of(2) {
                30_u8
            } else {
                220
            }; 3]
        })
        .collect();
    let empty = Mask {
        width: 4,
        height: 4,
        data: vec![0; 16],
    };
    let swirl = || vec![StackItem::new("swirl")];
    let plain = draw(&mut renderer, &library, Vec::new(), &stripes, Some(&empty));
    let nobody = draw(&mut renderer, &library, swirl(), &stripes, Some(&empty));
    assert!(nobody == plain, "no one there, nothing bent");
    let unknown = draw(&mut renderer, &library, swirl(), &stripes, None);
    assert!(unknown != plain, "without a mask the warp is as it was");
    let person = draw(&mut renderer, &library, swirl(), &stripes, Some(&mask()));
    assert!(person != plain);
}

#[test]
fn face_paint_keeps_off_hair_on_the_forehead() {
    let library = library();
    let mut renderer = Renderer::headless().unwrap();
    let face = face();
    let forehead = face.landmarks[151];
    let brow = face.landmarks[9][1];
    let cheek = face.landmarks[50];
    let [fx, fy] = [forehead[0] as u32, forehead[1] as u32];
    let [cx, cy] = [cheek[0] as u32, cheek[1] as u32];
    // Skin everywhere, then the same with a dark fringe down to the brows.
    let bare = picture();
    let mut fringe = bare.clone();
    for y in 0..brow as u32 - 2 {
        for x in 0..W {
            let i = ((y * W + x) * 3) as usize;
            fringe[i..i + 3].copy_from_slice(&[30, 20, 15]);
        }
    }
    let tiger = || vec![StackItem::new("tiger")];
    let out = draw(&mut renderer, &library, tiger(), &bare, None);
    assert_ne!(at(&out, fx, fy), SKIN, "bare skin is painted");
    let out = draw(&mut renderer, &library, tiger(), &fringe, None);
    assert_eq!(at(&out, fx, fy), [30, 20, 15], "hair is not");
    assert_ne!(at(&out, cx, cy), SKIN, "the cheek still is");
}

/// Pixels that are no longer the flat picture, inside x0..x1, y0..y1.
fn changed(out: &[u8], [x0, y0, x1, y1]: [u32; 4]) -> usize {
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|(x, y)| at(out, *x, *y) != SKIN)
        .count()
}

#[test]
fn particles_that_are_always_on_fill_the_picture_when_no_one_is_there() {
    let library = library();
    let mut renderer = Renderer::headless().unwrap();
    let on = || vec![StackItem::new("always")];
    let out = draw_on(&mut renderer, &library, on(), &picture(), None, &[]);
    for (x, y) in [(0, 0), (160, 0), (0, 120), (160, 120)] {
        assert!(changed(&out, [x, y, x + 160, y + 120]) > 50, "({x}, {y})");
    }
    // With a face they come from the mouth.
    let out = draw(&mut renderer, &library, on(), &picture(), None);
    assert!(changed(&out, [120, 80, 200, 190]) > 50);
    assert_eq!(changed(&out, [0, 0, 60, 60]), 0);
}

#[test]
fn snow_falls_from_the_top_of_the_picture_not_from_the_forehead() {
    let library = library();
    let mut renderer = Renderer::headless().unwrap();
    let snow = vec![StackItem::new("snow")];
    let out = draw(&mut renderer, &library, snow, &picture(), None);
    assert!(changed(&out, [0, 0, 80, 50]) > 30 && changed(&out, [240, 0, 320, 50]) > 30);
    assert_eq!(changed(&out, [0, 90, 320, 240]), 0);
}

#[test]
fn particles_behind_leave_the_person_clear() {
    let library = library();
    let mut renderer = Renderer::headless().unwrap();
    let behind = || vec![StackItem::new("behind")];
    let out = draw(&mut renderer, &library, behind(), &picture(), Some(&mask()));
    assert!(changed(&out, [0, 0, 70, 240]) > 50);
    assert_eq!(
        changed(&out, [90, 0, 230, 240]),
        0,
        "the person is in front"
    );
    // With no mask they are drawn over, as any others.
    let out = draw(&mut renderer, &library, behind(), &picture(), None);
    assert!(changed(&out, [90, 0, 230, 240]) > 50);
}

#[test]
fn soft_light_brightens_darkens_and_leaves_mid_grey_alone() {
    let library = library();
    let mut renderer = Renderer::headless().unwrap();
    let cheek = face().landmarks[50];
    let [x, y] = [cheek[0] as u32, cheek[1] as u32];
    let mut red = |id: &str| {
        let items = vec![StackItem::new(id)];
        at(
            &draw(&mut renderer, &library, items, &picture(), None),
            x,
            y,
        )[0]
    };
    let [white, black, grey] = ["soft-white", "soft-black", "soft-grey"].map(&mut red);
    assert!(white > 140, "{white}");
    assert!(black < 100, "{black}");
    assert!(grey.abs_diff(SKIN[0]) <= 2, "{grey}");
}
