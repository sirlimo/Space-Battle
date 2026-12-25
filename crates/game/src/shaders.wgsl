struct Scene {
    // World axes of the camera; positions are relative to it.
    right: vec4f,
    up: vec4f,
    forward: vec4f,
    // Horizontal and vertical scale, near plane, seconds.
    lens: vec4f,
    // Direction of the sun.
    sun: vec4f,
}
@group(0) @binding(0) var<uniform> scene: Scene;

fn project(p: vec3f) -> vec4f {
    let v = vec3f(dot(p, scene.right.xyz), dot(p, scene.up.xyz), dot(p, scene.forward.xyz));
    // Depth goes from 1 at the near plane to 0 at infinity.
    return vec4f(v.x * scene.lens.x, v.y * scene.lens.y, scene.lens.z, v.z);
}

fn turn(q: vec4f, v: vec3f) -> vec3f {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn hash(p: vec3f) -> vec3f {
    var q = fract(p * vec3f(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.xxy + q.yxx) * q.zyx);
}

fn noise(p: vec3f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(hash(i).x, hash(i + vec3f(1, 0, 0)).x, u.x), mix(hash(i + vec3f(0, 1, 0)).x, hash(i + vec3f(1, 1, 0)).x, u.x), u.y);
    let b = mix(mix(hash(i + vec3f(0, 0, 1)).x, hash(i + vec3f(1, 0, 1)).x, u.x), mix(hash(i + vec3f(0, 1, 1)).x, hash(i + vec3f(1, 1, 1)).x, u.x), u.y);
    return mix(a, b, u.z);
}

fn clouds(p: vec3f, layers: i32) -> f32 {
    var sum = 0.0;
    var size = 0.5;
    var q = p;
    for (var i = 0; i < layers; i++) {
        sum += noise(q) * size;
        q = q * 2.03 + 7.1;
        size *= 0.5;
    }
    return sum;
}

// ---- Ships

struct Ship {
    @location(4) place: vec4f, // position, scale
    @location(5) rot: vec4f,
    @location(6) tint: vec4f,  // team colour, engine power
    @location(7) state: vec4f, // damage, recent hit
}
struct ShipOut {
    @builtin(position) clip: vec4f,
    @location(0) normal: vec3f,
    @location(1) color: vec3f,
    @location(2) at: vec3f,
    @location(3) local: vec3f,
    @location(4) @interpolate(flat) kind: f32,
    @location(5) @interpolate(flat) power: f32,
    @location(6) @interpolate(flat) state: vec4f,
}

@vertex
fn ship_vertex(@location(0) pos: vec3f, @location(1) normal: vec3f, @location(2) color: vec3f, @location(3) kind: f32, s: Ship) -> ShipOut {
    var o: ShipOut;
    o.at = turn(s.rot, pos * s.place.w) + s.place.xyz;
    o.clip = project(o.at);
    o.normal = turn(s.rot, normal);
    o.color = select(color, s.tint.rgb, kind == 1.0 || kind == 2.0);
    o.local = pos;
    o.kind = kind;
    o.power = s.tint.a;
    o.state = s.state;
    return o;
}

@fragment
fn ship_fragment(i: ShipOut) -> @location(0) vec4f {
    if i.kind == 2.0 {
        return vec4f(mix(i.color, vec3f(1.0), 0.35) * (0.3 + 7.0 * i.power), 1.0);
    }
    if i.kind == 3.0 {
        return vec4f(i.color * 2.2, 1.0);
    }
    let n = normalize(i.normal);
    let eye = normalize(-i.at);
    let sun = max(dot(n, scene.sun.xyz), 0.0);
    let gleam = pow(max(dot(reflect(-scene.sun.xyz, n), eye), 0.0), 24.0);
    let rim = pow(1.0 - max(dot(n, eye), 0.0), 3.0);
    // Burns spread as the hull is damaged.
    let burnt = smoothstep(0.62, 0.42, clouds(i.local * 0.55, 3) + 0.35 * (1.0 - i.state.x)) * i.state.x;
    let base = mix(i.color, vec3f(0.02), burnt * 0.85);
    var c = base * (vec3f(1.0, 0.94, 0.84) * sun * 2.4 + vec3f(0.10, 0.14, 0.24));
    c += vec3f(1.0, 0.95, 0.85) * gleam * 0.5 * (1.0 - burnt);
    c += vec3f(0.25, 0.4, 0.7) * rim * 0.18;
    c += vec3f(1.0, 0.6, 0.3) * i.state.y * 0.8;
    return vec4f(c, 1.0);
}

// How near a point is to the edge of a honeycomb cell, 0 to 1.
fn honeycomb(p: vec2f) -> f32 {
    let s = vec2f(1.0, 1.7320508);
    let a = (fract(p / s) - 0.5) * s;
    let b = (fract(p / s + 0.5) - 0.5) * s;
    let q = abs(select(b, a, dot(a, a) < dot(b, b)));
    return smoothstep(0.36, 0.5, max(q.x, dot(q, s * 0.5)));
}

// A shield is only seen where something has just hit it.
@fragment
fn shield_fragment(i: ShipOut) -> @location(0) vec4f {
    let fresh = i.power;
    let d = distance(i.local, i.state.xyz) / i.state.w;
    if d > 1.0 { discard; }
    let age = 1.0 - fresh;
    let fade = (1.0 - d) * (1.0 - d);
    let wave = exp(-pow((d - age * 0.95) * 7.0, 2.0)) * (1.0 - d);
    let rim = 1.0 - abs(dot(normalize(i.normal), normalize(i.at)));
    let cells = honeycomb(vec2f(i.local.z, atan2(i.local.y, i.local.x) * 26.0) / 5.5);
    let light = fresh * fresh * (fade * (0.28 + 1.1 * cells) + wave * (0.35 + 0.9 * cells)) * (0.55 + 0.9 * rim);
    return vec4f(mix(i.color, vec3f(0.75, 0.9, 1.0), 0.3 + 0.4 * fade) * light * 1.5, 0.0);
}

// ---- Sky

struct SkyOut {
    @builtin(position) clip: vec4f,
    @location(0) ray: vec3f,
}

@vertex
fn sky_vertex(@builtin(vertex_index) n: u32) -> SkyOut {
    let p = vec2f(f32((n << 1u) & 2u), f32(n & 2u)) * 2.0 - 1.0;
    var o: SkyOut;
    o.clip = vec4f(p, 0.0, 1.0);
    o.ray = scene.right.xyz * p.x / scene.lens.x + scene.up.xyz * p.y / scene.lens.y + scene.forward.xyz;
    return o;
}

fn stars(d: vec3f, scale: f32, rarity: f32) -> vec3f {
    let p = d * scale;
    let cell = floor(p);
    let h = hash(cell);
    if h.x < rarity { return vec3f(0.0); }
    let off = (hash(cell + 17.0) - 0.5) * 0.6;
    let dist = length(p - cell - 0.5 - off);
    let light = smoothstep(0.16, 0.0, dist) * (0.4 + 2.6 * h.y * h.y * h.y);
    return light * mix(vec3f(1.0, 0.75, 0.55), vec3f(0.65, 0.8, 1.0), h.z);
}

const PLANET = vec3f(-0.62, -0.30, 0.72);

@fragment
fn sky_fragment(i: SkyOut) -> @location(0) vec4f {
    let d = normalize(i.ray);
    let sun = dot(d, scene.sun.xyz);
    var c = vec3f(0.004, 0.006, 0.012);
    c += stars(d, 90.0, 0.93) + stars(d, 190.0, 0.95) * 0.5;
    let veil = clouds(d * 2.3 + 4.0, 5);
    let dust = clouds(d * 5.0 - 2.0, 4);
    let band = smoothstep(0.42, 0.78, veil);
    c += mix(vec3f(0.05, 0.09, 0.22), vec3f(0.26, 0.07, 0.16), smoothstep(0.35, 0.65, dust)) * band * 0.55;
    c *= 1.0 - 0.5 * smoothstep(0.5, 0.75, dust) * band;

    let centre = normalize(PLANET);
    let size = 0.36;
    let along = dot(d, centre);
    let aside = length(d - centre * along) / size;
    if along > 0.0 && aside < 1.0 {
        let n = normalize((d - centre * along) / size - centre * sqrt(1.0 - aside * aside));
        let day = smoothstep(-0.12, 0.6, dot(n, scene.sun.xyz));
        let stripes = clouds(vec3f(n.x * 1.5, n.y * 9.0, n.z * 1.5) + clouds(n * 4.0, 3) * 1.3, 4);
        let ground = mix(vec3f(0.42, 0.25, 0.16), vec3f(0.80, 0.62, 0.42), stripes);
        c = ground * day * 0.9 + vec3f(0.2, 0.45, 0.9) * pow(aside, 6.0) * day * 0.6;
    } else if along > 0.0 {
        let edge = normalize(d - centre * along);
        c += vec3f(0.2, 0.45, 0.9) * exp(-(aside - 1.0) * 22.0) * 0.45 * smoothstep(-0.4, 0.8, dot(edge, scene.sun.xyz));
    }
    let hidden = along > 0.0 && aside < 1.0;
    if !hidden {
        c += vec3f(1.0, 0.92, 0.78) * (smoothstep(0.99945, 0.99965, sun) * 30.0 + pow(max(sun, 0.0), 900.0) * 1.6 + pow(max(sun, 0.0), 40.0) * 0.10);
    }
    return vec4f(c, 1.0);
}

// ---- Glows: shots, engines, explosions, dust

struct Glow {
    @location(0) from_: vec4f, // position, width
    @location(1) to: vec4f,    // position, 1 for an explosion
    @location(2) color: vec4f, // light, seed of an explosion
}
struct GlowOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) color: vec4f,
    @location(2) @interpolate(flat) fire: f32,
    @location(3) @interpolate(flat) stretch: f32,
}

@vertex
fn glow_vertex(@builtin(vertex_index) n: u32, g: Glow) -> GlowOut {
    let corner = vec2f(f32(n & 1u), f32((n >> 1u) & 1u)) * 2.0 - 1.0;
    let middle = (g.from_.xyz + g.to.xyz) * 0.5;
    let axis = g.to.xyz - g.from_.xyz;
    let eye = normalize(middle);
    // At a distance, keep at least about a pixel, but dimmer.
    let least = length(middle) * 0.0011;
    let width = max(g.from_.w, least);
    var side = cross(axis, eye);
    var along = axis * 0.5;
    if length(side) < 0.001 * max(length(axis), 0.001) || length(axis) < 0.001 {
        side = scene.right.xyz;
        along = vec3f(0.0);
    }
    side = normalize(side);
    let tip = normalize(cross(eye, side)) * width;
    var o: GlowOut;
    let half = length(along);
    let along_dir = select(tip / width, along / max(half, 0.0001), half > 0.001);
    let reach = half + width;
    o.clip = project(middle + side * corner.x * width + along_dir * corner.y * reach);
    o.uv = vec2f(corner.x, corner.y * reach / width);
    o.stretch = half / width;
    o.color = vec4f(g.color.rgb * clamp(g.from_.w / width, 0.05, 1.0), g.color.a);
    o.fire = g.to.w;
    return o;
}

@fragment
fn glow_fragment(i: GlowOut) -> @location(0) vec4f {
    let q = vec2f(i.uv.x, max(abs(i.uv.y) - i.stretch, 0.0));
    let r = length(q);
    var light = pow(max(1.0 - r, 0.0), 2.0);
    if i.fire > 0.5 {
        let swirl = clouds(vec3f(i.uv * 2.6, i.color.a), 4);
        light = smoothstep(1.0, 0.1, r + swirl * 0.9 - 0.25);
        return vec4f(i.color.rgb * light * (0.4 + 1.6 * swirl), 0.0);
    }
    return vec4f(i.color.rgb * (light + pow(light, 6.0) * 2.0), 0.0);
}

// ---- After the scene: glow around bright parts, then screen colours

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var smooth_: sampler;
@group(0) @binding(2) var bloom: texture_2d<f32>;
@group(0) @binding(3) var<uniform> effect: vec4f; // hurt

struct Full {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn full_vertex(@builtin(vertex_index) n: u32) -> Full {
    let p = vec2f(f32((n << 1u) & 2u), f32(n & 2u));
    var o: Full;
    o.clip = vec4f(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2f(p.x, 1.0 - p.y);
    return o;
}

fn blur(uv: vec2f, spread: f32) -> vec3f {
    let s = spread / vec2f(textureDimensions(image));
    var c = textureSampleLevel(image, smooth_, uv, 0.0).rgb * 4.0;
    for (var i = 0; i < 4; i++) {
        let d = vec2f(f32(i & 1) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0) * s;
        c += textureSampleLevel(image, smooth_, uv + d, 0.0).rgb * 2.0;
        c += textureSampleLevel(image, smooth_, uv + vec2f(d.x * f32(i & 1), d.y * f32(1 - (i & 1))) * 2.0, 0.0).rgb;
    }
    return c / 16.0;
}

@fragment
fn first_down(i: Full) -> @location(0) vec4f {
    let c = min(blur(i.uv, 1.0), vec3f(12.0));
    return vec4f(max(c - 0.7, vec3f(0.0)), 1.0);
}
@fragment
fn down(i: Full) -> @location(0) vec4f { return vec4f(blur(i.uv, 1.0), 1.0); }
@fragment
fn up(i: Full) -> @location(0) vec4f { return vec4f(blur(i.uv, 1.0) * 0.85, 1.0); }

@fragment
fn finish(i: Full) -> @location(0) vec4f {
    var c = textureSampleLevel(image, smooth_, i.uv, 0.0).rgb + textureSampleLevel(bloom, smooth_, i.uv, 0.0).rgb * 0.35;
    let edge = length(i.uv - 0.5);
    c *= 1.0 - 0.45 * edge * edge;
    c = mix(c, vec3f(0.9, 0.08, 0.03), effect.x * smoothstep(0.38, 0.8, edge) * 0.45);
    // Rolls bright light off towards white, like film.
    c = clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), vec3f(0.0), vec3f(1.0));
    if effect.y > 0.5 {
        c = pow(c, vec3f(1.0 / 2.2));
    }
    return vec4f(c, 1.0);
}
