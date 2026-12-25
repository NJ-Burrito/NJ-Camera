// Every full-screen pass shares one layout: 24 vec4 of numbers, the picture so far,
// a second texture and a 3D lookup table.
struct U { v: array<vec4<f32>, 24> }
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var input: texture_2d<f32>;
@group(0) @binding(2) var aux: texture_2d<f32>;
@group(0) @binding(3) var smp: sampler;
@group(0) @binding(4) var lut: texture_3d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn size_of(t: texture_2d<f32>) -> vec2<f32> {
    return vec2<f32>(textureDimensions(t));
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn here(pos: vec4<f32>) -> vec4<f32> {
    return textureLoad(input, vec2<i32>(pos.xy), 0);
}

fn source_uv(px: vec2<f32>) -> vec2<f32> {
    let s = vec2<f32>(dot(u.v[0].xyz, vec3<f32>(px, 1.0)), dot(u.v[1].xyz, vec3<f32>(px, 1.0)));
    return s / u.v[2].xy;
}

// The camera's bytes, three a pixel, packed four to a texel.
@fragment
fn fs_unpack(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let y = i32(pos.y);
    let first = u32(pos.x) * 3u;
    var out = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    for (var c = 0u; c < 3u; c++) {
        let byte = first + c;
        out[c] = textureLoad(input, vec2<i32>(i32(byte / 4u), y), 0)[byte % 4u];
    }
    return out;
}

// v0, v1: output pixel -> source pixel; v2: source size; v3: content rectangle
@fragment
fn fs_frame(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = source_uv(pos.xy);
    let c = textureSampleLevel(input, smp, uv, 0.0);
    let q = pos.xy - u.v[3].xy;
    if any(q < vec2<f32>(0.0)) || any(q > u.v[3].zw) || any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    return vec4<f32>(c.rgb, 1.0);
}

// The same numbers, in the same order, as RgbFrame::apply in effect-core.
// v0: brightness*255, contrast, saturation, monochrome; v1: mirror, strength
@fragment
fn fs_color(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var at = vec2<i32>(pos.xy);
    let before = textureLoad(input, at, 0);
    if u.v[1].x > 0.5 {
        at.x = i32(textureDimensions(input).x) - 1 - at.x;
    }
    // floor(x + 0.5) rounds halves up like Rust; WGSL round() would round them to even.
    let p = floor(textureLoad(input, at, 0).rgb * 255.0 + 0.5);
    let l = luma(p);
    var source = p;
    if u.v[0].w > 0.5 {
        source = vec3<f32>(l);
    }
    let saturated = vec3<f32>(l) + (source - vec3<f32>(l)) * u.v[0].z;
    let exact = (saturated - 127.5) * u.v[0].y + 127.5 + u.v[0].x;
    let out = clamp(floor(exact + 0.5), vec3<f32>(0.0), vec3<f32>(255.0)) / 255.0;
    return vec4<f32>(mix(before.rgb, out, u.v[1].y), 1.0);
}

// v0: temperature, tint, exposure, contrast; v1: highlights, shadows, saturation, sharpness; v2: noise
@fragment
fn fs_picture(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(pos.xy);
    let last = vec2<i32>(textureDimensions(input)) - 1;
    var c = textureLoad(input, at, 0).rgb;
    let noise = u.v[2].x;
    let sharp = u.v[1].w;
    if noise > 0.0 || sharp > 0.0 {
        var total = c;
        var weight = 1.0;
        var cross = vec3<f32>(0.0);
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                if x == 0 && y == 0 { continue; }
                let s = textureLoad(input, clamp(at + vec2<i32>(x, y), vec2<i32>(0), last), 0).rgb;
                if x == 0 || y == 0 { cross += s; }
                // Near colours are averaged, edges are kept.
                let d = s - c;
                let w = exp(-dot(d, d) / 0.008);
                total += s * w;
                weight += w;
            }
        }
        let detail = c - cross / 4.0;
        c = mix(c, total / weight, noise) + detail * sharp * 1.6;
    }
    c *= vec3<f32>(1.0 + 0.25 * u.v[0].x, 1.0 - 0.25 * u.v[0].y, 1.0 - 0.25 * u.v[0].x);
    c *= pow(2.0, u.v[0].z);
    let l = clamp(luma(c), 0.0, 1.0);
    c += vec3<f32>(u.v[1].x * 0.3 * smoothstep(0.5, 1.0, l));
    c += vec3<f32>(u.v[1].y * 0.3 * (1.0 - smoothstep(0.0, 0.5, l)));
    c = (c - 0.5) * (1.0 + u.v[0].w) + 0.5;
    c = mix(vec3<f32>(luma(c)), c, 1.0 + u.v[1].z);
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// v0: strength
@fragment
fn fs_look(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = here(pos).rgb;
    let n = f32(textureDimensions(lut).x);
    let graded = textureSampleLevel(lut, smp, c * ((n - 1.0) / n) + 0.5 / n, 0.0).rgb;
    return vec4<f32>(mix(c, graded, u.v[0].x), 1.0);
}

// v0: amount, radius
@fragment
fn fs_vignette(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let size = size_of(input);
    let d = length((pos.xy / size - 0.5) * 2.0) / 1.414;
    let shade = 1.0 - u.v[0].x * smoothstep(u.v[0].y, u.v[0].y + 0.55, d);
    return vec4<f32>(here(pos).rgb * shade, 1.0);
}

// v0: amount, cell size in pixels, time
@fragment
fn fs_grain(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let cell = vec2<u32>(pos.xy / max(u.v[0].y, 1.0));
    var h = cell.x * 1597334677u ^ cell.y * 3812015801u ^ u32(u.v[0].z * 30.0) * 2798796415u;
    h = (h ^ (h >> 16u)) * 2246822519u;
    h ^= h >> 13u;
    let n = f32(h & 1023u) / 1023.0 - 0.5;
    return vec4<f32>(here(pos).rgb + vec3<f32>(n * u.v[0].x), 1.0);
}

// Average of a 4x4 grid over the pixel's footprint: a clean shrink by up to about 8x.
fn shrink(pos: vec4<f32>, out_size: vec2<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let o = (vec2<f32>(f32(x), f32(y)) + 0.5) / 4.0 - 0.5;
            sum += textureSampleLevel(input, smp, (pos.xy + o) / out_size, 0.0).rgb;
        }
    }
    return sum / 16.0;
}

// v0: target size
@fragment
fn fs_shrink(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(shrink(pos, u.v[0].xy), 1.0);
}

// v0: target size, threshold
@fragment
fn fs_bright(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = shrink(pos, u.v[0].xy);
    let t = u.v[0].z;
    return vec4<f32>(c * smoothstep(t, t + 0.25, luma(c)), 1.0);
}

// Background colour for blurring, weighted by how much it is background (premultiplied).
// v0..v2: see fs_frame; v4: target size, output size
@fragment
fn fs_backdrop(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / u.v[4].xy;
    let person = textureSampleLevel(aux, smp, source_uv(uv * u.v[4].zw), 0.0).r;
    let w = 1.0 - smoothstep(0.15, 0.6, person);
    return vec4<f32>(shrink(pos, u.v[4].xy) * w, w) + vec4<f32>(0.0, 0.0, 0.0, 0.0);
}

// v0: step in uv
@fragment
fn fs_blur(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / size_of(input);
    var weights = array<f32, 7>(0.159, 0.147, 0.115, 0.077, 0.044, 0.021, 0.009);
    var sum = textureSampleLevel(input, smp, uv, 0.0) * weights[0];
    var total = weights[0];
    for (var i = 1; i < 7; i++) {
        let o = u.v[0].xy * f32(i);
        sum += (textureSampleLevel(input, smp, uv + o, 0.0) + textureSampleLevel(input, smp, uv - o, 0.0)) * weights[i];
        total += 2.0 * weights[i];
    }
    return sum / total;
}

// v0: amount
@fragment
fn fs_bloom(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let glow = textureSampleLevel(aux, smp, pos.xy / size_of(input), 0.0).rgb;
    let c = here(pos).rgb;
    return vec4<f32>(1.0 - (1.0 - c) * (1.0 - clamp(glow * u.v[0].x, vec3<f32>(0.0), vec3<f32>(1.0))), 1.0);
}

// How much of this pixel is the person. `aux` is the mask.
fn person_at(p: vec2<f32>, c: vec3<f32>) -> f32 {
    // The mask is small and found less often than pictures come. Its neighbours are weighed
    // by how alike their colours are to this pixel, so its edge follows the picture's edge.
    let step = max(size_of(input).x / size_of(aux).x, 2.0);
    var sum = 0.0;
    var weights = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let o = vec2<f32>(f32(x), f32(y)) * step;
            let like = textureSampleLevel(input, smp, (p + o) / size_of(input), 0.0).rgb - c;
            let w = exp(-dot(like, like) / 0.02) + 0.02;
            sum += w * textureSampleLevel(aux, smp, source_uv(p + o), 0.0).r;
            weights += w;
        }
    }
    // Pulled inwards a little, so the old background does not show as a rim around hair.
    return smoothstep(0.45, 0.85, sum / weights);
}

fn in_content(p: vec2<f32>) -> bool {
    let uv = source_uv(p);
    let q = p - u.v[3].xy;
    return !(any(q < vec2<f32>(0.0)) || any(q > u.v[3].zw) || any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)));
}

// Dims, greys and tints what is behind the person. v0..v3: see fs_frame;
// v4: dim, saturation, tint amount, strength; v5: tint
@fragment
fn fs_tone(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = here(pos).rgb;
    if !in_content(pos.xy) {
        return vec4<f32>(c, 1.0);
    }
    var out = mix(vec3<f32>(luma(c)), c, u.v[4].y);
    out = mix(out, u.v[5].rgb * (0.25 + 0.75 * luma(c)), u.v[4].z) * (1.0 - u.v[4].x);
    out = clamp(out, vec3<f32>(0.0), vec3<f32>(1.0));
    let back = (1.0 - person_at(pos.xy, c)) * u.v[4].w;
    return vec4<f32>(mix(c, out, back), 1.0);
}

// Soft light on faces only. v0..v3: see fs_frame; v4: strength, warmth, side, faces;
// then two per face: centre.xy, half width, half height; the face's right in the picture
@fragment
fn fs_light(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = here(pos).rgb;
    var lit = 0.0;
    var turned = 1.0;
    for (var i = 0u; i < u32(u.v[4].w); i++) {
        let a = u.v[5u + 2u * i];
        let axis = u.v[6u + 2u * i].xy;
        let d = pos.xy - a.xy;
        let x = dot(d, axis) / a.z;
        let y = dot(d, vec2<f32>(-axis.y, axis.x)) / a.w;
        let w = 1.0 - smoothstep(0.55, 1.1, length(vec2<f32>(x, y)));
        if w > lit {
            lit = w;
            turned = clamp(1.0 + u.v[4].z * x, 0.0, 2.0);
        }
    }
    if lit <= 0.0 || !in_content(pos.xy) {
        return vec4<f32>(c, 1.0);
    }
    let w = lit * person_at(pos.xy, c) * u.v[4].x;
    let warm = vec3<f32>(1.0 + 0.05 * u.v[4].y, 1.0 + 0.005 * u.v[4].y, 1.0 - 0.05 * u.v[4].y);
    let tinted = c * mix(vec3<f32>(1.0), warm, w);
    // One gain for all three keeps the skin's own hue; dark skin gets as much as light,
    // and nothing is pushed past white.
    let top = max(tinted.r, max(tinted.g, tinted.b));
    let gain = min(1.0 + 0.4 * w * turned * (1.0 - 0.5 * luma(c)), max(1.0, 1.0 / max(top, 0.001)));
    return vec4<f32>(clamp(tinted * gain, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// Person over a new background. v0..v2: see fs_frame; v3: content rectangle;
// v4: strength, 1 = blurred background / 0 = picture, picture width, picture height
@fragment
fn fs_compose(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = here(pos).rgb;
    let uv = source_uv(pos.xy);
    let q = pos.xy - u.v[3].xy;
    if any(q < vec2<f32>(0.0)) || any(q > u.v[3].zw) || any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return vec4<f32>(c, 1.0);
    }
    let person = person_at(pos.xy, c);
    let out_size = size_of(input);
    var back: vec3<f32>;
    if u.v[4].y > 0.5 {
        let b = textureSampleLevel(lut_picture, smp, pos.xy / out_size, 0.0);
        back = select(c, b.rgb / max(b.a, 0.001), b.a > 0.004);
    } else {
        // Cover the frame, keeping the picture's shape.
        let k = max(out_size.x / u.v[4].z, out_size.y / u.v[4].w);
        let shown = vec2<f32>(u.v[4].z, u.v[4].w) * k;
        back = textureSampleLevel(lut_picture, smp, (pos.xy + (shown - out_size) * 0.5) / shown, 0.0).rgb;
    }
    return vec4<f32>(mix(c, mix(back, c, person), u.v[4].x), 1.0);
}
@group(0) @binding(5) var lut_picture: texture_2d<f32>;

// Where a pixel is on the person's mask (aux). v17..v18: see fs_frame; v19: source size
fn person_there(p: vec2<f32>) -> f32 {
    let s = vec2<f32>(dot(u.v[17].xyz, vec3<f32>(p, 1.0)), dot(u.v[18].xyz, vec3<f32>(p, 1.0)));
    return smoothstep(0.1, 0.6, textureSampleLevel(aux, smp, s / u.v[19].xy, 0.0).r);
}

// Up to 8 warps. v[2i]: centre.xy, radius, amount; v[2i+1]: kind, axis.xy; v16: count, masked
@fragment
fn fs_warp(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var p = pos.xy;
    for (var i = 0u; i < u32(u.v[16].x); i++) {
        let a = u.v[2u * i];
        let b = u.v[2u * i + 1u];
        let d = p - a.xy;
        let t = length(d) / a.z;
        if t >= 1.0 { continue; }
        let f = (1.0 - t * t) * (1.0 - t * t);
        let kind = u32(b.x);
        if kind == 0u {
            // magnify (big eyes, bulge)
            p = a.xy + d * (1.0 - a.w * f);
        } else if kind == 1u {
            // shrink (small face)
            p = a.xy + d * (1.0 + a.w * f);
        } else if kind == 2u {
            // twirl
            let s = sin(a.w * f);
            let c = cos(a.w * f);
            p = a.xy + vec2<f32>(d.x * c - d.y * s, d.x * s + d.y * c);
        } else {
            // stretch along the axis (wide mouth)
            let axis = b.yz;
            let along = dot(d, axis);
            let across = d - axis * along;
            p = a.xy + axis * along * (1.0 - a.w * f) + across * (1.0 - a.w * f * 0.3);
        }
    }
    // Only the person is bent: where neither this pixel nor the one taken for it is them,
    // the room stays straight.
    if u.v[16].y > 0.5 {
        p = mix(pos.xy, p, max(person_there(pos.xy), person_there(p)));
    }
    return textureSampleLevel(input, smp, p / size_of(input), 0.0);
}

// Geometry that follows the head. v0: canvas size, depth range
struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) alpha: f32,
}
struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
}

@vertex
fn vs_mesh(v: Vertex) -> Varying {
    var o: Varying;
    // position: x right and y down in canvas pixels, z towards the camera
    o.position = vec4<f32>(
        v.position.x / u.v[0].x * 2.0 - 1.0,
        1.0 - v.position.y / u.v[0].y * 2.0,
        clamp(0.5 - v.position.z / u.v[0].z, 0.0, 1.0),
        1.0,
    );
    o.uv = v.uv;
    o.alpha = v.alpha;
    return o;
}

// The art is premultiplied, so fading scales all four channels.
@fragment
fn fs_sprite(v: Varying) -> @location(0) vec4<f32> {
    let c = textureSample(input, smp, v.uv) * v.alpha;
    if c.a < 0.004 { discard; }
    return c;
}

// Face paint that keeps off a fringe. aux is the picture before any effect; v1, v2: three
// places of bare skin, canvas pixels; the forehead is the top of the paint's own layout.
@fragment
fn fs_paint(v: Varying) -> @location(0) vec4<f32> {
    var c = textureSample(input, smp, v.uv) * v.alpha;
    let size = size_of(aux);
    let a = luma(textureSampleLevel(aux, smp, u.v[1].xy / size, 0.0).rgb);
    let b = luma(textureSampleLevel(aux, smp, u.v[1].zw / size, 0.0).rgb);
    let d = luma(textureSampleLevel(aux, smp, u.v[2].xy / size, 0.0).rgb);
    // The middle one of the three, so a hand or a glint over one place does not decide.
    let skin = max(min(a, b), min(max(a, b), d));
    // Softened over a few pixels, or single hairs would sparkle.
    var here_sum = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let o = vec2<f32>(f32(x), f32(y)) * size.y / 360.0;
            here_sum += luma(textureSampleLevel(aux, smp, (v.position.xy + o) / size, 0.0).rgb);
        }
    }
    let bare = smoothstep(0.3, 0.6, here_sum / 9.0 / max(skin, 0.04));
    c *= mix(1.0, bare, 1.0 - smoothstep(0.2, 0.3, v.uv.y));
    if c.a < 0.004 { discard; }
    return c;
}

// Particles behind the person: aux is the mask. v1, v2.xy: canvas pixel -> camera pixel;
// v2.zw: camera picture size
@fragment
fn fs_behind(v: Varying) -> @location(0) vec4<f32> {
    var c = textureSample(input, smp, v.uv) * v.alpha;
    let p = vec3<f32>(v.position.xy, 1.0);
    let at = vec2<f32>(dot(u.v[1].xyz, p), dot(vec3<f32>(u.v[1].w, u.v[2].xy), p)) / u.v[2].zw;
    c *= 1.0 - smoothstep(0.3, 0.7, textureSampleLevel(aux, smp, at, 0.0).r);
    if c.a < 0.004 { discard; }
    return c;
}

// Face paint in soft light over the picture under it (aux).
@fragment
fn fs_soft(v: Varying) -> @location(0) vec4<f32> {
    let c = textureSample(input, smp, v.uv) * v.alpha;
    if c.a < 0.004 { discard; }
    let s = c.rgb / c.a;
    let d = textureLoad(aux, vec2<i32>(v.position.xy), 0).rgb;
    let lit = (1.0 - 2.0 * s) * d * d + 2.0 * s * d;
    return vec4<f32>(lit * c.a, c.a);
}

// v0: how much of the held picture (aux) still shows
@fragment
fn fs_fade(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let held = textureLoad(aux, vec2<i32>(pos.xy), 0).rgb;
    return vec4<f32>(mix(here(pos).rgb, held, u.v[0].x), 1.0);
}

// A colour table from a file. v0: amount, 1 = one-dimensional (in aux), entries along a side;
// v1: domain minimum; v2: 1 / domain width
@fragment
fn fs_cube(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = here(pos).rgb;
    let n = u.v[0].z;
    let t = clamp((c - u.v[1].xyz) * u.v[2].xyz, vec3<f32>(0.0), vec3<f32>(1.0));
    // Entry 0 and entry n-1 sit at the centres of the outer texels.
    let at = t * ((n - 1.0) / n) + 0.5 / n;
    var graded: vec3<f32>;
    if u.v[0].y > 0.5 {
        graded = vec3<f32>(
            textureSampleLevel(aux, smp, vec2<f32>(at.r, 0.5), 0.0).r,
            textureSampleLevel(aux, smp, vec2<f32>(at.g, 0.5), 0.0).g,
            textureSampleLevel(aux, smp, vec2<f32>(at.b, 0.5), 0.0).b,
        );
    } else {
        graded = textureSampleLevel(lut, smp, at, 0.0).rgb;
    }
    return vec4<f32>(mix(c, graded, u.v[0].x), 1.0);
}

// Styles. v0: kind, amount, size in pixels, time; v1: dark colour, height / 720; v2: light colour

fn hash(x: f32, y: f32) -> f32 {
    var h = u32(x + 4096.0) * 1597334677u ^ u32(y + 4096.0) * 3812015801u;
    h = (h ^ (h >> 16u)) * 2246822519u;
    h ^= h >> 13u;
    return f32(h & 65535u) / 65535.0;
}

fn at_px(p: vec2<f32>) -> vec3<f32> {
    let size = size_of(input);
    return textureSampleLevel(input, smp, clamp(p, vec2<f32>(0.5), size - 0.5) / size, 0.0).rgb;
}

// A small soft average, to keep camera noise out of edges and bands.
fn soft(p: vec2<f32>, r: f32) -> vec3<f32> {
    var sum = at_px(p) * 4.0;
    sum += (at_px(p + vec2<f32>(r, 0.0)) + at_px(p - vec2<f32>(r, 0.0))
        + at_px(p + vec2<f32>(0.0, r)) + at_px(p - vec2<f32>(0.0, r))) * 2.0;
    sum += at_px(p + vec2<f32>(r, r)) + at_px(p - vec2<f32>(r, r))
        + at_px(p + vec2<f32>(r, -r)) + at_px(p - vec2<f32>(r, -r));
    return sum / 16.0;
}

// How fast brightness changes here (Sobel over points `s` apart).
fn edge(p: vec2<f32>, s: f32) -> f32 {
    var l: array<f32, 9>;
    for (var y = 0; y < 3; y++) {
        for (var x = 0; x < 3; x++) {
            l[y * 3 + x] = luma(soft(p + vec2<f32>(f32(x - 1), f32(y - 1)) * s, s * 0.5));
        }
    }
    let gx = l[2] + 2.0 * l[5] + l[8] - l[0] - 2.0 * l[3] - l[6];
    let gy = l[6] + 2.0 * l[7] + l[8] - l[0] - 2.0 * l[1] - l[2];
    return length(vec2<f32>(gx, gy));
}

fn turn(c: vec3<f32>, angle: f32) -> vec3<f32> {
    // Around the grey axis: brightness stays, colours go round.
    let k = vec3<f32>(0.57735);
    return c * cos(angle) + cross(k, c) * sin(angle) + k * dot(k, c) * (1.0 - cos(angle));
}

// Dots of a screen turned 25 degrees: how much of this pixel is ink for a darkness 0..1.
fn dots(p: vec2<f32>, cell: f32, darkness: f32) -> f32 {
    let r = mat2x2<f32>(0.906, 0.423, -0.423, 0.906) * p;
    let d = length(fract(r / cell) - 0.5) * cell;
    let radius = sqrt(clamp(darkness, 0.0, 1.0)) * cell * 0.68;
    return smoothstep(radius + 0.7, radius - 0.7, d);
}

fn ramp(l: f32) -> vec3<f32> {
    var stops = array<vec3<f32>, 6>(
        vec3<f32>(0.02, 0.02, 0.18), vec3<f32>(0.32, 0.02, 0.55), vec3<f32>(0.80, 0.08, 0.38),
        vec3<f32>(0.98, 0.42, 0.05), vec3<f32>(1.00, 0.82, 0.12), vec3<f32>(1.00, 1.00, 0.88));
    let t = clamp(l, 0.0, 0.999) * 5.0;
    let i = u32(t);
    return mix(stops[i], stops[i + 1u], fract(t));
}

@fragment
fn fs_style(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let kind = u32(u.v[0].x);
    let amount = u.v[0].y;
    let size = u.v[0].z;
    let time = u.v[0].w;
    let scale = u.v[1].w;
    let dark = u.v[1].rgb;
    let light = u.v[2].rgb;
    let frame = size_of(input);
    let p = pos.xy;
    let c = here(pos).rgb;
    var out = c;
    switch kind {
        case 0u: { // pixelate: blocks, centred on the picture
            let cell = max(size, 2.0);
            let corner = floor((p - frame * 0.5) / cell) * cell + frame * 0.5;
            var sum = vec3<f32>(0.0);
            for (var y = 0; y < 3; y++) {
                for (var x = 0; x < 3; x++) {
                    sum += at_px(corner + (vec2<f32>(f32(x), f32(y)) + 0.5) / 3.0 * cell);
                }
            }
            out = sum / 9.0;
        }
        case 1u: { // posterize: smoothed, then steps of brightness with the colour kept
            let s = soft(p, size * 0.5);
            let l = luma(s);
            let step_at = l * 6.0;
            let flat_l = (floor(step_at) + smoothstep(0.35, 0.65, fract(step_at))) / 6.0;
            out = mix(vec3<f32>(l), s, 1.45) * ((flat_l + 0.02) / (l + 0.02));
        }
        case 2u: { // duotone
            out = mix(dark, light, smoothstep(0.06, 0.88, luma(c)));
        }
        case 3u: { // halftone: ink dots on paper
            let cell = max(size, 4.0);
            let l = smoothstep(0.05, 0.92, luma(soft(p, cell * 0.35)));
            out = mix(light, dark, dots(p, cell, 1.0 - l));
        }
        case 4u: { // sketch: pencil lines, hatching in the shadows, paper
            let s = max(size * 0.22, 1.0);
            let line = smoothstep(0.22, 0.80, edge(p, s));
            let l = luma(soft(p, s));
            let stroke = smoothstep(0.35, 0.65, abs(fract((p.x + p.y) / max(size, 3.0)) - 0.5) * 2.0);
            let cross_stroke = smoothstep(0.35, 0.65, abs(fract((p.x - p.y) / max(size, 3.0)) - 0.5) * 2.0);
            var tone = (1.0 - smoothstep(0.25, 0.75, l)) * 0.55 * stroke
                + (1.0 - smoothstep(0.08, 0.35, l)) * 0.35 * cross_stroke
                + (1.0 - l) * 0.18;
            tone = clamp(tone + line * 0.9, 0.0, 1.0);
            let grain = (hash(floor(p.x / max(scale, 1.0)), floor(p.y / max(scale, 1.0))) - 0.5) * 0.07;
            out = mix(light, dark, tone) + vec3<f32>(grain);
        }
        case 5u: { // comic: flat bright colour, ink outlines, dotted shadows
            var s = soft(p, size * 0.45);
            let l = luma(s);
            let band = floor(l * 4.0 + 0.6) / 4.0;
            s = mix(vec3<f32>(l), s, 1.5) * (band + 0.08) / max(l, 0.08);
            out = clamp(s, vec3<f32>(0.0), vec3<f32>(1.0));
            out *= 1.0 - 0.45 * dots(p, max(size, 4.0), (0.55 - l) * 1.4);
            let ink = smoothstep(0.45, 0.90, edge(p, max(size * 0.2, 1.0)));
            out *= 1.0 - ink * 0.92;
        }
        case 6u: { // glitch: bands slip sideways twice a second; brightness never jumps
            let tick = floor(time * 2.0);
            let band = floor(p.y / (size * 3.0));
            var shift = 0.0;
            if hash(band, tick) > 0.78 {
                shift = (hash(band + 71.0, tick) - 0.5) * size * 7.0;
            }
            let q = p + vec2<f32>(shift, 0.0);
            let split = vec2<f32>(size * 0.6 + abs(shift) * 0.25, 0.0);
            out = vec3<f32>(at_px(q + split).r, at_px(q).g, at_px(q - split).b);
            out *= 1.0 - 0.07 * step(0.5, fract(p.y / max(3.0 * scale, 3.0)));
        }
        case 7u: { // rgb split: more towards the sides, like a cheap lens
            let from_centre = p / frame - 0.5;
            let off = vec2<f32>(size, size * 0.25) * (0.5 + length(from_centre) * 1.4);
            out = vec3<f32>(at_px(p + off).r, c.g, at_px(p - off).b);
        }
        case 8u: { // scan lines of an old tube
            let period = max(size, 3.0);
            let wave = 0.5 + 0.5 * cos(p.y / period * 6.2832);
            let bleed = vec2<f32>(1.5 * scale, 0.0);
            out = vec3<f32>(at_px(p + bleed).r, c.g, at_px(p - bleed).b);
            out = out * (0.62 + 0.55 * wave) * vec3<f32>(1.0, 1.04, 1.02) + vec3<f32>(0.015, 0.02, 0.025);
            let d = (p / frame - 0.5) * 2.0;
            out *= 1.0 - 0.45 * smoothstep(0.6, 1.6, dot(d, d));
        }
        case 9u: { // thermal: brightness read as heat
            out = ramp(smoothstep(0.03, 0.95, luma(soft(p, size * 0.6))));
        }
        case 10u: { // night vision: lifted shadows, green, fine noise, round view
            let l = pow(clamp(luma(soft(p, scale)), 0.0, 1.0), 0.6);
            let cell = floor(p / max(size * 0.25, 1.0));
            let n = hash(cell.x + floor(time * 15.0) * 13.0, cell.y) - 0.5;
            let line = 1.0 - 0.10 * step(0.5, fract(p.y / max(4.0 * scale, 3.0)));
            out = vec3<f32>(0.10, 1.0, 0.32) * clamp(l * 1.08 + n * 0.16, 0.0, 1.0) * line;
            out += vec3<f32>(smoothstep(0.75, 1.0, l) * 0.45);
            let d = (p - frame * 0.5) / frame.y;
            out *= 1.0 - 0.85 * smoothstep(0.45, 0.85, length(d * vec2<f32>(0.8, 1.0)));
        }
        case 11u: { // mirror: the left half, twice
            out = at_px(vec2<f32>(frame.x * 0.5 - abs(p.x - frame.x * 0.5), p.y));
        }
        case 12u: { // kaleidoscope: six mirrored wedges around the middle
            let d = p - frame * 0.5;
            let wedge = 1.0471976;
            var a = atan2(d.y, d.x) + 1.5707963 + wedge * 0.5;
            a = a - floor(a / (2.0 * wedge)) * 2.0 * wedge;
            a = abs(a - wedge) - wedge * 0.5 - 1.5707963;
            var q = frame * 0.5 + vec2<f32>(cos(a), sin(a)) * length(d);
            // Past an edge the picture comes back mirrored.
            q = frame - abs(frame - abs(q));
            out = at_px(q);
        }
        case 13u: { // hue shift: the amount is how far round, up to half a turn
            return vec4<f32>(clamp(turn(c, amount * 3.1415927), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
        }
        case 14u: { // neon edges over a darkened picture
            let s = max(size * 0.25, 1.0);
            let glow = smoothstep(0.08, 0.5, edge(p, s)) + 0.45 * smoothstep(0.1, 0.7, edge(p, s * 3.0));
            // Cyan at the top, pink at the bottom.
            let tint = mix(vec3<f32>(0.05, 0.95, 1.0), vec3<f32>(1.0, 0.12, 0.85), smoothstep(0.2, 0.8, p.y / frame.y));
            out = c * 0.14 + tint * glow * 1.4;
        }
        default: { // invert
            out = 1.0 - c;
        }
    }
    return vec4<f32>(mix(c, clamp(out, vec3<f32>(0.0), vec3<f32>(1.0)), amount), 1.0);
}
