//! These need a graphics adapter; they run on the real card.

mod acting;

use open_camera_effect_core::{
    EffectPack, EffectSettings, RgbFrame,
    framing::{AspectRatio, FitMode, Framing},
    pack2::{Stack, StackItem},
    picture::{Control, PictureSettings},
};
use open_camera_render::{Face, Frame, Library, Mask, Renderer, Scene, SharedFrame};

const W: u32 = 192;
const H: u32 = 108;

/// Every channel value, in no particular order.
fn noise(width: u32, height: u32) -> Vec<u8> {
    let mut state = 0x1234_5678_u32;
    (0..width * height * 3)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 9) as u8
        })
        .collect()
}

fn run(
    renderer: &mut Renderer,
    library: &Library,
    rgb: &[u8],
    stack: &Stack,
    framing: &Framing,
) -> (Vec<u8>, u32, u32) {
    let picture = PictureSettings::default();
    let frame = Frame {
        rgb,
        width: W,
        height: H,
    };
    let scene = Scene {
        faces: &[],
        mask: None,
        stack,
        framing,
        picture: &picture,
        time: 0.0,
    };
    renderer.render(library, &frame, &scene).unwrap();
    let (rgba, w, h) = renderer.read_rgba().unwrap();
    let rgb = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    (rgb, w, h)
}

fn largest_difference(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

fn cpu(rgb: &[u8], settings: &[EffectSettings]) -> Vec<u8> {
    let mut frame = RgbFrame::new(W, H, rgb.to_vec()).unwrap();
    for s in settings {
        frame.apply(*s);
    }
    frame.pixels
}

fn color_pack(settings: &[(&str, EffectSettings)]) -> String {
    let effects: Vec<String> = settings
        .iter()
        .map(|(id, s)| {
            format!(
                r#"{{"id":"{id}","name":"n","description":"d","settings":{{"brightness":{},"contrast":{},"saturation":{},"mirror":{},"monochrome":{}}}}}"#,
                s.brightness, s.contrast, s.saturation, s.mirror, s.monochrome
            )
        })
        .collect();
    format!(
        r#"{{"format_version":1,"id":"t","name":"t","author":"t","effects":[{}]}}"#,
        effects.join(",")
    )
}

#[test]
fn colour_settings_match_the_processor_path_within_2() {
    let mut renderer = Renderer::headless().unwrap();
    let rgb = noise(W, H);
    let shipped = include_str!("../../../app/assets/starter-pack.json");
    let mut library = Library::default();
    library.load_pack(shipped, None).unwrap();
    let mut presets: Vec<(String, EffectSettings)> = EffectPack::parse(shipped)
        .unwrap()
        .effects
        .into_iter()
        .map(|p| (p.id, p.settings))
        .collect();
    let extremes = [
        ("x-dark", -1.0, 3.0, 2.0, false, false),
        ("x-flat", 1.0, 0.0, 0.0, true, false),
        ("x-mono", 0.13, 1.7, 0.4, true, true),
        ("x-mirror", 0.0, 1.0, 1.0, true, false),
    ]
    .map(
        |(id, brightness, contrast, saturation, mirror, monochrome)| {
            let s = EffectSettings {
                brightness,
                contrast,
                saturation,
                mirror,
                monochrome,
            };
            (id, s)
        },
    );
    library.load_pack(&color_pack(&extremes), None).unwrap();
    presets.extend(extremes.map(|(id, s)| (id.to_owned(), s)));
    assert!(presets.len() >= 27); // sabotage-ok: 23 starter looks and 4 extremes after the drop

    let mut worst = 0;
    for (id, settings) in &presets {
        let stack = Stack {
            items: vec![StackItem::new(id)],
        };
        let (out, ..) = run(&mut renderer, &library, &rgb, &stack, &Framing::default());
        let difference = largest_difference(&out, &cpu(&rgb, &[*settings]));
        assert!(difference <= 2, "{id}: {difference}");
        worst = worst.max(difference);
    }
    println!("largest difference over {} presets: {worst}", presets.len());
}

#[test]
fn stack_order_enable_and_strength_are_honoured() {
    let mut renderer = Renderer::headless().unwrap();
    let rgb = noise(W, H);
    let lift = EffectSettings {
        brightness: 0.3,
        ..EffectSettings::default()
    };
    let punch = EffectSettings {
        contrast: 2.0,
        ..EffectSettings::default()
    };
    let mut library = Library::default();
    library
        .load_pack(&color_pack(&[("lift", lift), ("punch", punch)]), None)
        .unwrap();
    let mut stack = Stack {
        items: vec![StackItem::new("lift"), StackItem::new("punch")],
    };
    let framing = Framing::default();
    let (a, ..) = run(&mut renderer, &library, &rgb, &stack, &framing);
    assert!(largest_difference(&a, &cpu(&rgb, &[lift, punch])) <= 2);
    stack.move_item(1, 0);
    let (b, ..) = run(&mut renderer, &library, &rgb, &stack, &framing);
    assert!(largest_difference(&b, &cpu(&rgb, &[punch, lift])) <= 2);
    assert!(largest_difference(&a, &b) > 20);

    stack.items[0].enabled = false;
    stack.items[1].strength = 0.5;
    let (c, ..) = run(&mut renderer, &library, &rgb, &stack, &framing);
    let half: Vec<u8> = rgb
        .iter()
        .zip(cpu(&rgb, &[lift]))
        .map(|(a, b)| ((u16::from(*a) + u16::from(b)) / 2) as u8)
        .collect();
    assert!(largest_difference(&c, &half) <= 2);
}

#[test]
fn crop_and_custom_sizes_reach_the_output() {
    let mut renderer = Renderer::headless().unwrap();
    let library = Library::default();
    let rgb = noise(W, H);
    let stack = Stack::default();
    let pixel = |out: &[u8], w: u32, x: u32, y: u32| {
        let i = ((y * w + x) * 3) as usize;
        [out[i], out[i + 1], out[i + 2]]
    };

    let framing = Framing::default();
    let (out, w, h) = run(&mut renderer, &library, &rgb, &stack, &framing);
    assert_eq!((w, h), (W, H));
    assert!(largest_difference(&out, &rgb) <= 1);

    // The right half, mirrored: its first column is the source's left part.
    let framing = Framing {
        crop: [0.5, 0.0, 0.5, 1.0],
        mirror: true,
        ..Framing::default()
    };
    let (out, w, h) = run(&mut renderer, &library, &rgb, &stack, &framing);
    assert_eq!((w, h), (W / 2, H));
    assert_eq!(pixel(&out, w, 0, 5), pixel(&rgb, W, W / 2 - 1, 5));

    let framing = Framing {
        quarter_turns: 1,
        ..Framing::default()
    };
    let (out, w, h) = run(&mut renderer, &library, &rgb, &stack, &framing);
    assert_eq!((w, h), (H, W));
    assert_eq!(pixel(&out, w, 0, 0), pixel(&rgb, W, 0, H - 1));

    let framing = Framing {
        aspect: AspectRatio::R1x1,
        output: Some((322, 202)),
        fit: FitMode::Fit,
        ..Framing::default()
    };
    let (out, w, h) = run(&mut renderer, &library, &rgb, &stack, &framing);
    assert_eq!((w, h), (322, 202));
    assert_eq!(pixel(&out, w, 10, 100), [0, 0, 0]);
    assert_ne!(pixel(&out, w, 161, 100), [0, 0, 0]);

    let framing = Framing {
        output: Some((3840, 2160)),
        ..Framing::default()
    };
    let (_, w, h) = run(&mut renderer, &library, &rgb, &stack, &framing);
    assert_eq!((w, h), (3840, 2160));
}

/// A face made from the canonical mesh, filling the middle of a frame.
fn front_face(cx: f32, cy: f32, px_per_cm: f32) -> Face {
    let points = open_camera_face::mesh::CANONICAL
        .positions
        .iter()
        .map(|p| {
            [
                cx + p[0] * px_per_cm,
                cy - p[1] * px_per_cm,
                -p[2] * px_per_cm,
            ]
        })
        .collect();
    Face::from_landmarks(0, points)
}

#[test]
fn every_built_in_effect_changes_the_picture_and_thumbnails_follow() {
    let mut renderer = Renderer::headless().unwrap();
    let library = Library::builtin();
    let (width, height) = (640_u32, 480_u32);
    let rgb = noise(width, height);
    let face = front_face(320.0, 280.0, 9.0);
    // Person in the middle, background around.
    let mask = Mask {
        width: 4,
        height: 4,
        data: vec![0, 0, 0, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0, 0, 0],
    };
    let framing = Framing::default();
    let picture = PictureSettings::default();
    let shot = |renderer: &mut Renderer, face: &Face, stack: &Stack, time: f64| {
        let scene = Scene {
            faces: std::slice::from_ref(face),
            mask: Some(&mask),
            stack,
            framing: &framing,
            picture: &picture,
            time,
        };
        let frame = Frame {
            rgb: &rgb,
            width,
            height,
        };
        renderer.render(&library, &frame, &scene).unwrap();
        renderer.read_rgba().unwrap().0.to_vec()
    };
    let mut time = 0.0;
    let plain = shot(&mut renderer, &face, &Stack::default(), time);
    for (id, effect) in (1..).zip(library.effects()) {
        let stack = Stack {
            items: vec![StackItem::new(&effect.id)],
        };
        time += 0.1;
        shot(&mut renderer, &acting::rest(&face, id), &stack, time);
        let acting = acting::act(&face, effect, id);
        let mut out = Vec::new();
        for _ in 0..6 {
            time += 0.1;
            out = shot(&mut renderer, &acting, &stack, time);
        }
        let changed = out
            .iter()
            .zip(&plain)
            .filter(|(a, b)| a.abs_diff(**b) > 8)
            .count();
        assert!(changed > 500, "{} changed {changed} values", effect.id);
    }

    let ids: Vec<&str> = library.effects().iter().map(|e| e.id.as_str()).collect();
    let stack = Stack {
        items: vec![StackItem::new("soft-blur"), StackItem::new("crown")],
    };
    shot(&mut renderer, &face, &stack, time + 0.1);
    let cells = renderer
        .thumbnails(&library, &ids, 6)
        .unwrap()
        .cells
        .to_vec();
    assert_eq!(cells.len(), ids.len());
    assert_eq!(cells[0], [0, 0, 200, 150]);
    assert_eq!(cells[7], [200, 150, 200, 150]);
    renderer.thumbnails(&library, &ids, 6).unwrap();
    let (atlas, aw, ah) = renderer.read_thumbnails().unwrap();
    assert_eq!((aw, ah), (1200, 150 * ids.len().div_ceil(6) as u32));
    assert!(atlas.iter().any(|v| *v != 0));
}

#[test]
fn auto_picture_values_are_reported() {
    let mut renderer = Renderer::headless().unwrap();
    let library = Library::default();
    let rgb = vec![40; (W * H * 3) as usize];
    let picture = PictureSettings {
        exposure: Control::Auto,
        ..PictureSettings::default()
    };
    let scene = Scene {
        faces: &[],
        mask: None,
        stack: &Stack::default(),
        framing: &Framing::default(),
        picture: &picture,
        time: 0.0,
    };
    let frame = Frame {
        rgb: &rgb,
        width: W,
        height: H,
    };
    renderer.render(&library, &frame, &scene).unwrap();
    assert!(renderer.picture_values().exposure > 0.5);
    assert!(renderer.read_rgba().unwrap().0[0] > 55);
}

#[test]
fn a_held_picture_fades_into_the_next_one() {
    let mut renderer = Renderer::headless().unwrap();
    let rgb = noise(W, H);
    let dark = EffectSettings {
        brightness: -0.5,
        ..EffectSettings::default()
    };
    let mut library = Library::default();
    library
        .load_pack(&color_pack(&[("dark", dark)]), None)
        .unwrap();
    let framing = Framing::default();
    let plain = Stack::default();
    let darker = Stack {
        items: vec![StackItem::new("dark")],
    };
    let (before, ..) = run(&mut renderer, &library, &rgb, &plain, &framing);
    renderer.hold();
    renderer.set_fade(0.5);
    let (half, ..) = run(&mut renderer, &library, &rgb, &darker, &framing);
    renderer.set_fade(0.0);
    let (after, ..) = run(&mut renderer, &library, &rgb, &darker, &framing);
    let middle: Vec<u8> = before
        .iter()
        .zip(&after)
        .map(|(a, b)| ((u16::from(*a) + u16::from(*b)) / 2) as u8)
        .collect();
    assert!(largest_difference(&before, &after) > 20);
    assert!(largest_difference(&half, &middle) <= 2);
}

#[test]
fn a_solid_colour_replaces_only_what_is_behind() {
    let mut renderer = Renderer::headless().unwrap();
    let library = Library::builtin();
    let rgb = noise(W, H);
    // The person on the left half.
    let mask = Mask {
        width: 4,
        height: 1,
        data: vec![255, 255, 0, 0],
    };
    let stack = Stack {
        items: vec![StackItem::new("solid-colour")],
    };
    let framing = Framing::default();
    let picture = PictureSettings::default();
    let scene = Scene {
        faces: &[],
        mask: Some(&mask),
        stack: &stack,
        framing: &framing,
        picture: &picture,
        time: 0.0,
    };
    let frame = Frame {
        rgb: &rgb,
        width: W,
        height: H,
    };
    renderer.render(&library, &frame, &scene).unwrap();
    let (rgba, w, h) = renderer.read_rgba().unwrap();
    let at = |x: u32| &rgba[((h / 2 * w + x) * 4) as usize..][..3];
    assert_eq!(at(w - 4), [0, 177, 64]);
    let source = &rgb[((H / 2 * W + 4) * 3) as usize..][..3];
    assert_eq!(at(4), source);
}

#[test]
fn reading_ahead_gives_the_picture_before() {
    let mut renderer = Renderer::headless().unwrap();
    let library = Library::default();
    let framing = Framing::default();
    let picture = PictureSettings::default();
    let stack = Stack::default();
    let render = |renderer: &mut Renderer, value: u8| {
        let rgb = vec![value; (W * H * 3) as usize];
        let scene = Scene {
            faces: &[],
            mask: None,
            stack: &stack,
            framing: &framing,
            picture: &picture,
            time: 0.0,
        };
        let frame = Frame {
            rgb: &rgb,
            width: W,
            height: H,
        };
        renderer.render(&library, &frame, &scene).unwrap();
    };
    render(&mut renderer, 10);
    assert!(
        renderer
            .read_rgba_next_with(|_, _, _| ())
            .unwrap()
            .is_none()
    );
    for (now, before) in [(20, 10), (30, 20)] {
        render(&mut renderer, now);
        let (rgba, w, h) = renderer
            .read_rgba_next_with(|bytes, w, h| (bytes.to_vec(), w, h))
            .unwrap()
            .unwrap();
        assert_eq!((rgba[0], w, h), (before, W, H));
    }
    // Asking for the picture now still gives the one just drawn.
    assert_eq!(renderer.read_rgba().unwrap().0[0], 30);
}

#[test]
fn renderers_sharing_a_frame_draw_the_same_picture_and_take_a_new_one() {
    let mut first = Renderer::headless().unwrap();
    // One device for both, as in the app.
    let (device, queue) = first.device();
    let mut second = Renderer::new(device, queue);
    let shared = SharedFrame::default();
    first.share_frame(shared.clone());
    second.share_frame(shared.clone());
    let library = Library::default();
    let stack = Stack::default();
    let framing = Framing::default();
    let mut rgb = noise(W, H);
    let (a, ..) = run(&mut first, &library, &rgb, &stack, &framing);
    let (b, ..) = run(&mut second, &library, &rgb, &stack, &framing);
    assert!(largest_difference(&a, &rgb) <= 1);
    assert_eq!(a, b);
    for value in &mut rgb {
        *value = 255 - *value;
    }
    shared.next();
    let (b, ..) = run(&mut second, &library, &rgb, &stack, &framing);
    assert!(largest_difference(&b, &rgb) <= 1);
}

/// Widths that are not a multiple of four go up the other way.
#[test]
fn an_odd_width_is_uploaded_whole() {
    let mut renderer = Renderer::headless().unwrap();
    let rgb = noise(190, H);
    let stack = Stack::default();
    let scene = Scene {
        faces: &[],
        mask: None,
        stack: &stack,
        framing: &Framing::default(),
        picture: &PictureSettings::default(),
        time: 0.0,
    };
    let frame = Frame {
        rgb: &rgb,
        width: 190,
        height: H,
    };
    renderer
        .render(&Library::default(), &frame, &scene)
        .unwrap();
    let (rgba, w, h) = renderer.read_rgba().unwrap();
    assert_eq!((w, h), (190, H));
    let out: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    assert!(largest_difference(&out, &rgb) <= 1);
}
