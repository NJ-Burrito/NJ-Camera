# Open Camera effect pack, version 2

A UTF-8 JSON file, at most 512 KiB, with effects made of layers, their parameters, and saved looks.
It holds no code. Art is SVG or PNG files next to the pack (at most 4 MiB, 2048 px; an SVG cannot
pull in other files or hold a picture inside). Colour tables are `.cube` files, at most 16 MiB. Version 1 packs still load: each preset becomes a one-layer colour effect.

```json
{
  "format_version": 2,
  "id": "my-pack",
  "name": "My pack",
  "author": "Me",
  "effects": [{
    "id": "my-hat",
    "name": "My hat",
    "description": "A hat.",
    "category": "Wear",
    "tags": ["hat", "headwear", "party", "black", "show", "costume"],
    "params": [{ "name": "size", "min": 0.6, "max": 1.6, "default": 1.0, "step": 0.05 }],
    "layers": [{ "type": "sprite", "art": "hat.svg", "landmark": 10,
                 "offset": [0, 0.5, -0.15], "size": [1.3, 1.0], "bend": 55 }]
  }],
  "looks": [{
    "id": "party",
    "name": "Party",
    "stack": [
      { "effect": "sunset-shore" },
      { "effect": "my-hat", "enabled": true, "strength": 0.8, "params": { "size": 1.2 } }
    ]
  }]
}
```

## Tags, search and groups

`tags` is optional (default none): at most 16 different words or short phrases of 2 to 24 characters,
in lower case. Write what people type: the thing (hat), its kind (headwear), colour, mood, occasion,
use (call, stream) and other words for it (specs, eyewear). No filler such as "effect" or "cool".
Every built-in effect has at least six.

Search looks at the name, the tags, the description and the group. Every typed word must start a
word in one of them; matches in the name come first, then tags, then description, then group.

The list's groups follow from the effect, in this order: a background layer makes it **Room**;
`"category": "Style"` makes it **Style**; a warp **Shape**; a sprite on landmark 10 (top of the
forehead) **Head**; another sprite, paint or particles **Face**; anything else **Colour**.

## Stack

`stack` is a list, applied first to last. Each entry: `effect` (id, from this pack or another),
`enabled` (default true), `strength` 0..1 (default 1), `params` by name (missing ones use the default).
At most one background effect; it is always drawn first, wherever it stands in the list.

## Layers

Lengths on a face are in face widths (cheek to cheek). `offset` is right, up, towards the camera,
in the head's own axes. `landmark` is a MediaPipe face mesh index, 0..467.

| `type` | Fields | Parameter names |
| --- | --- | --- |
| `color` | `settings` (as in version 1) | `brightness`, `contrast`, `saturation` |
| `look` | `shadows` [r,g,b] added, `highlights` [r,g,b] multiplied, `gamma`, `contrast`, `saturation` | `gamma`, `contrast`, `saturation` |
| `vignette` | `amount`, `radius` | `vignette`, `radius` |
| `grain` | `amount`, `size` px at 720p | `grain` |
| `bloom` | `amount`, `threshold` | `bloom` |
| `warp` | `kind`: `big_eyes` `small_face` `bulge` `twirl` `wide_mouth`; `amount`, `radius` (1 = normal) | `amount`, `radius` |
| `sprite` | `art`, `landmark`, `offset`, `size` [w,h]; optional `yaw` `pitch` `roll` `bend` (degrees), `flip` | `size` (scales), `height`, `depth` (move) |
| `paint` | `art` in the canonical face texture layout; `opacity`, `blend`: `normal` `multiply` `soft_light` | `opacity` |
| `background_blur` | `radius`, fraction of the frame height | `blur` |
| `background_image` | `art`, scaled to cover the frame | |
| `lut` | `file`, a `.cube` next to the pack; `amount` 0..1 | `amount` |
| `style` | `kind`, `amount` 0..1 (0 = unchanged), `size` 1..200 px at 720p (default 8); `dark`, `light` [r,g,b] 0..255 | `amount`, `size` |
| `particles` | `art`, `trigger`: `mouth_open` `blink` `smile` `brows_up` `tilt` `always`; `count` (≤200), `size`, `fall` (negative rises), `spread`, `life` seconds; optional `origin`, `upright`, `behind` | `size`, `count` |
| `overlay` | `art` on the screen; `anchor`, `size`, `margin` (both parts of the picture's height), `opacity` | `overlay-size`, `overlay-margin`, `overlay-opacity` |
| `text` | `text` (2 lines of 40 characters); `anchor`, `size` (one line), `margin`, `color` [r,g,b], `plate` [r,g,b,opacity], all 0..255 | `text-size`, `text-margin` |
| `background_tone` | `dim` 0..1, `saturation` 0..2, `tint` [r,g,b], `amount` 0..1 of the tint | `dim`, `back-saturation`, `tint-amount` |
| `face_light` | `strength` 0..1, `warmth` -1..1, `side` -1..1 | `light`, `warmth`, `side` |

### Particles

`origin` is where they start: `mouth`, `head_top`, `eyes`, or a place of the picture, which needs no
face: `frame_top` (snow, rain), `frame_bottom` (bubbles), `frame` (anywhere). Left out, they start
where their trigger happens (the mouth, the eyes, the brows, the top of the head), so older packs
look as before. `trigger: "always"` needs nothing to set it off; with no face in the picture they
are spread over all of it. `upright: true` keeps them from turning. `behind: true` draws them behind
the head and body; this needs the person told from the room, and costs nothing when off. Sizes and
speeds are in face widths; with no face, or from the picture's edges, a face width is 0.3 of the
picture's height.

### Screen layers, tone and light

`overlay` and `text` are laid on the finished picture, over everything, and are never mirrored or
bent. `anchor` is `full`, `top`, `bottom`, `left`, `right`, `top_left`, `top_right`, `bottom_left`,
`bottom_right` or `center`; a `full` overlay is stretched to the picture, so draw a frame to stand
stretching. A worn piece may bring its own words for a `text` layer. A layer's parameter names are
given to every layer of its effect, so they differ between layer types.

### Colour tables (`lut`)

3D tables of 2 to 65 points a side and 1D tables of 2 to 4096 entries, with `DOMAIN_MIN` and
`DOMAIN_MAX` (or `LUT_1D_INPUT_RANGE`, `LUT_3D_INPUT_RANGE`), comments, `TITLE`, CRLF and
scientific numbers. Between points the values are interpolated linearly. A file with NaN or
infinity, both kinds of table, too few or too many rows, or over 16 MiB is refused; the size is
checked before memory is reserved. Stored with 10 bits a channel.

**Tables are read as made for ordinary sRGB pictures, which is what a webcam gives. A table made
for camera log footage (S-Log, V-Log, LogC and the like) will look wrong:** too dark or too
contrasted. Use the display or "Rec.709" version of a grade.

### Styles (`style`)

`pixelate`, `posterize`, `duotone`, `halftone`, `sketch`, `comic`, `glitch`, `rgb_split`,
`scanlines`, `thermal`, `night_vision`, `mirror`, `kaleidoscope`, `hue_shift`, `neon_edges`,
`invert`. `size` is the block, dot, line or offset size and grows with the picture, so a style
looks the same at 720p and 1080p; `mirror`, `kaleidoscope`, `hue_shift` and `invert` ignore it.
`dark` and `light` colour `duotone`, `halftone` (ink and paper) and `sketch` (pencil and paper).
`hue_shift` turns colours by up to half a turn as `amount` rises. `glitch` changes twice a second
and keeps the brightness. `thermal` reads brightness as heat; it measures nothing.

### Tags

`"tags": ["hat", "headwear", "party"]` on an effect: what people type to find it. Lower case, 2 to
24 characters, at most 16, no repeats. Optional.

## A person's own files

"Add your own" in the effect list, or a file dropped on the window, takes:

| File | Becomes | Limits |
| --- | --- | --- |
| `.cube` | a colour effect | as above |
| `.png`, `.jpg` | a background | 30 MiB, 40 megapixels; turned upright and made at most 1920 px |
| `.png`, `.svg` | a thing to wear: hat, glasses or on the face | the same; SVG 4 MiB |
| `.json` | the effects of a pack (or a shared look) | art in the same folder, 64 MiB together |

Each is copied to its own folder under `own` in the program's data folder (beside
`settings.json`), as a `pack.json` and its files, and loaded at every start. At most 64. Folder
names are made of plain letters and digits, so no file name can lead outside. A broken folder is
skipped and named. A pack never replaces an effect that is already there, and its looks are not
taken. Removing (under Mine) puts the folder in the Recycle Bin. Each gets tags from its kind and
its file name.

A warp also moves the face for the layers after it, so glasses added after "big eyes" sit on the
new eyes. A parameter name must be understood by at least one layer of its effect.
Limits: 200 effects and 200 looks per pack, 16 layers per effect, 32 entries per look.
