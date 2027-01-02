struct Scene {
    // World axes of the camera; positions are relative to it.
    right: vec4f,
    up: vec4f,
    forward: vec4f,
    // Horizontal and vertical scale, near plane, seconds.
    lens: vec4f,
    // Direction of the sun.
    sun: vec4f,
    // Folded space: all that is outside draws in towards this direction, and how
    // much of it is left, 1 for all.
    fold: vec4f,
    // The other place beyond: how bright, how far gone there, how fast.
    beyond: vec4f,
    unused: vec4f,
}
@group(0) @binding(0) var<uniform> scene: Scene;
// How much is left of each part of two ships, for their holograms.
@group(0) @binding(5) var<uniform> systems: array<vec4f, 12>;
// What the displays show, see `instruments.rs`.
@group(0) @binding(6) var sheet: texture_2d<f32>;
@group(0) @binding(7) var sheet_smooth: sampler;

const PI = 3.14159265;

// A room of a big ship, see `lamps.rs`.
struct Room {
    low: vec4f,    // corner, how much its lamps climb along the ship
    high: vec4f,   // corner, how high its lamps hang
    grid: vec4f,   // the first lamp, how far apart they are
    lamp: vec4f,   // light, how many there are
    air: vec4f,    // light from everywhere, number of the first lamp
    window: vec4f, // light from outside, where from
}
struct Aboard {
    at: vec4f,
    rot: vec4f,
    glows: array<array<vec4f, 2>, 16>,
    weights: array<vec4f, 3>,
    maps: array<vec4<u32>, 64>,
    rooms: array<Room, 80>,
}
@group(1) @binding(0) var<uniform> aboard_: Aboard;
@group(1) @binding(1) var shadow_maps: texture_depth_2d_array;
@group(1) @binding(2) var shadow_test: sampler_comparison;
// The lamp a shadow map is drawn for, and its room.
@group(1) @binding(3) var<uniform> shadow_lamp: vec4f;
// How wide shadow maps see, and how close.
const SHADOW_WIDE = 2.2;
const SHADOW_NEAR = 0.12;

// Space drawn in through a wormhole ahead. What is seen at the share x of the way
// from the middle of its mouth to the edge comes from the direction at this share
// of the way from ahead to behind: nearly undisturbed in the middle, while the rest
// of the sky crowds along the edge.
fn drawn(x: f32, mouth: f32) -> f32 { return mouth * x + (1.0 - mouth) * x * x * x * x; }
// The hole drags space around with it.
fn dragged(x: f32, mouth: f32) -> f32 { return 1.4 * (1.0 - mouth) * (1.0 - mouth) * (1.0 - x) * x * 2.0; }

// Where something there is seen: the inverse of what `sky_fragment` does.
fn bend(p: vec3f) -> vec3f {
    let mouth = scene.fold.w;
    if mouth >= 0.999 { return p; }
    let far = length(p);
    let d = p / max(far, 0.0001);
    let along = clamp(dot(d, scene.fold.xyz), -1.0, 1.0);
    let share = acos(along) / PI;
    var x = 1.0;
    for (var i = 0; i < 9; i++) {
        x -= (drawn(x, mouth) - share) / (mouth + 4.0 * (1.0 - mouth) * x * x * x);
    }
    x = clamp(x, 0.0, 1.0);
    let off = x * mouth * PI;
    let side = normalize(d - scene.fold.xyz * along + vec3f(0.00001, 0.0, 0.0));
    let a = -dragged(x, mouth);
    let turned = side * cos(a) + cross(scene.fold.xyz, side) * sin(a);
    return (scene.fold.xyz * cos(off) + turned * sin(off)) * far;
}

fn project(place: vec3f) -> vec4f {
    let p = bend(place);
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
    @location(7) state: vec4f, // damage, recent hit, light of its black hole, parts destroyed
    // How much is left of each zone of its hull, 3 bits each, port then starboard;
    // then 1 for a frigate, 2 for a piece of one, 3 for one of a fighter, 0 for the rest;
    // then its stern.
    @location(8) hull: vec4f,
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
    @location(7) to_core: vec3f,
    @location(8) @interpolate(flat) lit: vec3f,
    @location(9) @interpolate(flat) wrecked: f32,
    @location(10) bare: vec3f, // the normal as in the mesh
    @location(11) @interpolate(flat) part: f32,
    @location(12) @interpolate(flat) hull: vec4f,
    @location(13) ray: vec3f, // from the eye, in the ship's axes
}

fn zone_left(hull: vec4f, side: u32, slice: i32) -> f32 {
    let all = u32(select(hull.x, hull.y, side == 1u));
    return f32((all >> (3u * u32(clamp(slice, 0, 7)))) & 7u) / 7.0;
}

fn o_at(s: Ship, pos: vec3f) -> vec3f { return turn(s.rot, pos * abs(s.place.w)) + s.place.xyz; }

@vertex
fn ship_vertex(@location(0) pos: vec3f, @location(1) normal: vec3f, @location(2) color: vec3f, @location(3) paint: f32, s: Ship) -> ShipOut {
    var o: ShipOut;
    // What the paint also tells is in `mesh/wreck.rs`. A negative state means that
    // all of this is destroyed, a negative scale that the player is on the bridge.
    let code = u32(paint);
    let kind = f32(code & 7u);
    let part = (code >> 3u) & 31u;
    let bits = u32(max(s.state.w, 0.0));
    let lost = part > 0u && (s.state.w < 0.0 || ((bits >> (part - 1u)) & 1u) == 1u);
    if part > 0u && (lost != ((code & 256u) != 0u) || (s.place.w < 0.0 && (code & 512u) != 0u)) {
        // Not in this state: all corners in one point.
        o.clip = vec4f(0.0, 0.0, 0.0, 1.0);
        return o;
    }
    let zone = code >> 10u;
    let within = s.tint.a < -0.5 && s.tint.a > -3.5;
    if within && s.hull.y > 0.5 {
        // Only its shadow is seen.
        o.clip = vec4f(0.0, 0.0, 0.0, 1.0);
        return o;
    }
    if !within && zone > 0u && (s.hull.z < 0.5 || zone_left(s.hull, (zone - 1u) / 8u, i32((zone - 1u) % 8u)) > 0.0) {
        o.clip = vec4f(0.0, 0.0, 0.0, 1.0);
        return o;
    }
    o.hull = s.hull;
    o.ray = turn(vec4f(-s.rot.xyz, s.rot.w), o_at(s, pos));
    o.part = f32(part);
    o.wrecked = f32(lost);
    o.bare = normal;
    o.at = o_at(s, pos);
    // Frigates carry their black hole in their middle.
    o.to_core = turn(s.rot, -pos);
    if within || (s.hull.y > 0.5 && s.hull.z < 0.5) {
        // Aboard, its place in the ship and its room instead.
        o.to_core = turn(vec4f(-aboard_.rot.xyz, aboard_.rot.w), o.at - aboard_.at.xyz);
        o.part = select(select(s.hull.x, f32(zone), s.hull.x < 0.0), s.hull.y, !within);
    }
    o.clip = project(o.at);
    o.normal = turn(s.rot, normal);
    // Ships are painted later, see `livery`; people on board wear their team's colour.
    o.color = select(color, s.tint.rgb, kind == 2.0 || (kind == 1.0 && s.tint.a < -0.5));
    o.local = pos;
    o.kind = kind;
    o.power = s.tint.a;
    o.state = s.state;
    o.lit = mix(s.tint.rgb, vec3f(1.0), 0.25);
    return o;
}

// Kept with the image, for `lens`. 0 is infinitely far.
fn nearness(at: vec3f) -> f32 { return 1.0 / max(length(at), 0.01); }

// A screen at work: lines of text, a curve that runs, cells that blink.
fn screen(i: ShipOut, p: vec3f) -> vec3f {
    let n = abs(i.bare);
    let q = select(select(p.xz, p.zy, n.x > 0.8), p.xy, n.z > 0.8) * select(7.0, 3.2, n.z > 0.8 || n.x > 0.8);
    let t = scene.lens.w;
    let pane = floor(q / 4.0);
    let mood = hash(vec3f(pane, 5.0));
    let line = floor(q.y * 2.5);
    let text = step(0.35, hash(vec3f(floor(q.x * 5.0), line, floor(t * (0.3 + mood.x)))).x) * step(0.35, fract(q.y * 2.5));
    let curve = 2.0 + sin(q.x * 2.1 + t * (1.0 + 2.0 * mood.y)) * 0.8 + sin(q.x * 5.3 - t * 2.3) * 0.35;
    let wave = smoothstep(0.16, 0.0, abs(q.y - pane.y * 4.0 - curve));
    let grid = step(0.94, max(fract(q.x), fract(q.y)));
    let shown = select(wave * 1.4 + grid * 0.18, text * 0.55, mood.z > 0.5);
    return i.color * (0.10 + shown);
}

@vertex
fn shadow_vertex(@location(0) pos: vec3f, @location(3) paint: f32, s: Ship) -> @builtin(position) vec4f {
    let code = u32(paint);
    let within = s.tint.a < -0.5;
    let room = select(s.hull.y, select(s.hull.x, f32(code >> 10u), s.hull.x < 0.0), within);
    let part = (code >> 3u) & 31u;
    // What gives light stops none, and neither do force fields nor what is destroyed.
    if room != shadow_lamp.w || (code & 7u) == 3u || (code & 7u) == 7u || (part > 0u && (code & 256u) != 0u) { return vec4f(0.0, 0.0, 0.0, 1.0); }
    let p = turn(vec4f(-aboard_.rot.xyz, aboard_.rot.w), o_at(s, pos) - aboard_.at.xyz) - shadow_lamp.xyz;
    return vec4f(p.x / SHADOW_WIDE, p.z / SHADOW_WIDE, SHADOW_NEAR, -p.y);
}

// How much of the light of a lamp gets there, from its shadow map.
fn unhidden(lamp: u32, at: vec3f, p: vec3f, n: vec3f) -> f32 {
    let map = (aboard_.maps[lamp / 16u][(lamp % 16u) / 4u] >> (8u * (lamp % 4u))) & 255u;
    if map == 0u { return 1.0; }
    let weight = aboard_.weights[(map - 1u) / 4u][(map - 1u) % 4u];
    let down = at.y - p.y;
    let q = p + n * (0.015 + 0.006 * down) - at;
    let deep = -q.y;
    if deep < SHADOW_NEAR { return 1.0; }
    let uv = vec2f(q.x, -q.z) / (deep * SHADOW_WIDE) * 0.5 + 0.5;
    let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
    if edge > 0.495 { return 1.0; }
    let limit = SHADOW_NEAR / (deep - 0.012 - 0.004 * deep);
    var open = 0.0;
    for (var k = 0; k < 9; k++) {
        let off = vec2f(f32(k % 3) - 1.0, f32(k / 3) - 1.0);
        open += (2.0 - abs(off.x)) * (2.0 - abs(off.y)) * textureSampleCompareLevel(shadow_maps, shadow_test, uv + off * 1.15 / 1024.0, i32(map) - 1, limit);
    }
    return 1.0 - weight * (1.0 - open / 16.0) * smoothstep(0.495, 0.42, edge);
}

struct Light {
    on: vec3f,
    // What a polished surface sends back to the eye.
    shine: vec3f,
}

// The light in a room, at a place in the ship where the surface faces `n` and is seen
// from `v`.
fn lighting(number: u32, p: vec3f, n: vec3f, v: vec3f) -> Light {
    let r = aboard_.rooms[min(number, 79u)];
    var l: Light;
    let size = r.high.xyz - r.low.xyz;
    // Less light finds its way into corners and along the edges.
    let reach = clamp(size.y * 0.22, 0.6, 4.0);
    let wall = max(min(p - r.low.xyz, r.high.xyz - p), vec3f(0.0));
    let near = select(1.0 - 0.62 * exp(-wall / reach), vec3f(1.0), abs(n) > vec3f(0.6));
    l.on = r.air.rgb * near.x * near.y * near.z * (0.85 + 0.25 * n.y);
    let count = vec2i(i32(r.lamp.w) % 32, i32(r.lamp.w) / 32);
    let g = (p.xz - r.grid.xy) / r.grid.zw;
    let corner = vec2i(floor(g));
    let hall = f32(size.y > 9.0);
    for (var k = 0; k < 4; k++) {
        let c = corner + vec2i(k & 1, k >> 1u);
        if c.x < 0 || c.y < 0 || c.x >= count.x || c.y >= count.y { continue; }
        let z = r.grid.y + f32(c.y) * r.grid.w;
        let at = vec3f(r.grid.x + f32(c.x) * r.grid.z, r.high.w + r.low.w * (z - r.low.z), z);
        let to = at - p;
        let far = length(to);
        let d = to / max(far, 0.01);
        // Mostly downwards, and only up to the next lamp.
        let share = 1.0 - min((g - vec2f(c)) * (g - vec2f(c)), vec2f(1.0));
        let high = at.y - r.low.y - r.low.w * (z - r.low.z);
        // Those of the halls are turned to the floor, and leave it dark between them.
        let power = mix(smoothstep(-0.02, 0.40, d.y), pow(max(d.y, 0.0), 3.5) * 1.15, hall) * share.x * share.x * share.y * share.y * 1.5 * high * high / (far * far + 0.45 * high * high);
        let face = dot(n, d);
        if power < 0.002 { continue; }
        // What the floor and the walls around send back.
        l.on += r.lamp.rgb * power * 0.07;
        if face <= 0.0 { continue; }
        let light = r.lamp.rgb * power * unhidden(u32(r.air.w) + u32(c.y * count.x + c.x), at, p, n);
        l.on += light * face;
        l.shine += light * pow(max(dot(n, normalize(d + v)), 0.0), 50.0);
    }
    for (var k = 0; k < 16; k++) {
        let glow = aboard_.glows[k];
        if u32(glow[1].w) != number { continue; }
        let to = glow[0].xyz - p;
        let far = length(to) / glow[0].w;
        if far >= 1.0 { continue; }
        let d = normalize(to);
        let fade = (1.0 - far * far) * (1.0 - far * far) / (1.0 + 14.0 * far * far);
        l.on += glow[1].rgb * fade * 1.6 * max(dot(n, d) * 0.85 + 0.15, 0.0);
        l.shine += glow[1].rgb * fade * 1.5 * pow(max(dot(n, normalize(d + v)), 0.0), 30.0);
    }
    if r.window.w > 0.5 {
        let ahead = r.window.w < 1.5;
        let from_ = select(vec3f(select(1.0, -1.0, r.window.w < 2.5), 0.0, 0.0), vec3f(0.0, 0.0, 1.0), ahead);
        let far = select(select(r.high.x - p.x, p.x - r.low.x, r.window.w < 2.5), r.high.z - p.z, ahead);
        l.on += r.window.rgb * max(dot(n, from_) * 0.75 + 0.25, 0.0) * exp(-max(far, 0.0) / (size.y * 0.9)) * near.y;
    }
    return l;
}

// The same for a point of what is drawn.
fn lit_by_lamps(i: ShipOut) -> Light {
    let back = vec4f(-aboard_.rot.xyz, aboard_.rot.w);
    return lighting(u32(i.part + 0.5), i.to_core, normalize(turn(back, i.normal)), -normalize(turn(back, i.at)));
}

// Inside the bridge. `power` is -1, less when all goes wrong there.
fn indoors(i: ShipOut) -> vec3f {
    let alarm = clamp(-i.power - 1.0, 0.0, 1.0);
    if i.state.w > 0.5 { return aboard(i, alarm); }
    let p = i.local + i.state.xyz;
    let t = scene.lens.w;
    let flicker = 1.0 - 0.7 * alarm * step(0.6, hash(vec3f(floor(t * 9.0), 1.0, 2.0)).x);
    if i.kind == 5.0 {
        // Some screens are out.
        return screen(i, p) * 1.5 * (1.0 - alarm * step(0.55, hash(vec3f(floor(t * 5.0) * 0.1, floor(p.x / 1.2), floor(p.z / 2.0))).x));
    }
    if i.kind == 3.0 { return i.color * 1.5 * flicker; }
    let n = normalize(i.bare);
    // Lamps in the ceiling at the back, sky ahead.
    let deep = smoothstep(0.0, -1.7, p.y);
    let lamps = lit_by_lamps(i);
    var light = lamps.on;
    light += vec3f(0.35, 0.5, 0.8) * max(n.z * 0.9 + n.y * 0.4, 0.0) * smoothstep(-9.0, 9.0, p.z) * 0.35;
    // Screens light the faces and hands of those in the pits.
    light += vec3f(0.15, 0.75, 1.0) * max(n.z * 0.8 + 0.35, 0.0) * deep * 0.9;
    // Strips along the edge of the walkway.
    light += vec3f(0.7, 0.85, 1.0) * exp(-abs(abs(p.x) - 1.75) * 1.6) * smoothstep(0.1, -0.3, p.y) * 0.5;
    light = mix(light * flicker, vec3f(1.0, 0.10, 0.05) * (0.35 + 0.35 * sin(t * 5.0)), alarm * 0.6);
    let rim = pow(1.0 - abs(dot(normalize(i.normal), normalize(i.at))), 3.0);
    return i.color * light * 1.5 + lamps.shine * 0.10 + vec3f(0.10, 0.18, 0.28) * rim * 0.08;
}

@fragment
fn ship_fragment(i: ShipOut) -> @location(0) vec4f { return painted(i); }

fn displayed(uv: vec3f) -> vec3f { return pow(textureSampleLevel(sheet, sheet_smooth, uv.xy, 0.0).rgb, vec3f(2.2)); }

// Inside a fighter. `power` is -4, less when all goes wrong.
fn cabin(i: ShipOut) -> vec3f {
    let alarm = clamp(-i.power - 4.0, 0.0, 1.0);
    let t = scene.lens.w;
    if i.kind == 6.0 {
        let line = 0.92 + 0.08 * sin(i.color.y * 1024.0 * 1.6);
        let noise_ = 1.0 - 0.8 * alarm * step(0.86, hash(vec3f(floor(t * 14.0), floor(i.color.y * 40.0), 2.0)).x);
        return vec3f(0.003, 0.006, 0.010) + displayed(i.color) * 1.9 * line * noise_;
    }
    if i.kind == 3.0 { return i.color * 1.6; }
    let p = i.local + i.state.xyz;
    let n = normalize(i.bare);
    // The sun comes through the canopy, and does not reach the floor.
    let open = smoothstep(0.55, 1.12, p.y);
    var light = vec3f(0.16, 0.20, 0.28) * (0.65 + 0.35 * n.y) * (0.35 + 0.65 * open);
    light += vec3f(1.0, 0.92, 0.80) * max(dot(normalize(i.normal), scene.sun.xyz), 0.0) * open * 1.5;
    // Light of the screens.
    let to = vec3f(clamp(p.x, -0.35, 0.35), 0.96, 0.72) - p;
    let far = length(to);
    light += vec3f(0.20, 0.65, 1.0) * max(dot(n, to / max(far, 0.01)) * 0.8 + 0.2, 0.0) * 0.16 / (far * far * 4.0 + 0.15);
    light += vec3f(1.0, 0.08, 0.04) * alarm * (0.5 + 0.5 * sin(t * 7.0)) * (0.5 + 0.5 * n.y);
    // Light of the other place, from ahead.
    light += vec3f(0.55, 0.60, 1.3) * scene.beyond.x * max(0.35 * n.y - 0.6 * n.z + 0.25, 0.0) * open;
    let eye = normalize(-i.at);
    let shine = pow(max(dot(reflect(-scene.sun.xyz, normalize(i.normal)), eye), 0.0), 20.0) * open;
    return i.color * light * 1.5 + vec3f(1.0, 0.95, 0.85) * shine * 0.10;
}

// Light in the air: a display, or a ship whose parts tell how they are.
@fragment
fn holo_fragment(i: ShipOut) -> @location(0) vec4f {
    let t = scene.lens.w;
    let ripple = 0.90 + 0.10 * sin(i.clip.y * 1.4 - t * 5.0);
    let flicker = 0.96 + 0.04 * sin(t * 31.0) * sin(t * 17.0);
    if i.kind == 6.0 {
        // It also dims what is behind, or nothing could be read over a planet.
        let shade = textureSampleLevel(sheet, sheet_smooth, i.color.xy, 0.0).a;
        return vec4f(displayed(i.color) * 1.5 * i.power * ripple * flicker, shade * 0.76);
    }
    let n = normalize(i.normal);
    let rim = 1.0 - abs(dot(n, normalize(i.at)));
    let shape = 0.05 + 0.40 * rim * rim + 0.08 * max(n.y, 0.0);
    var left = i.state.y;
    if i.hull.z > 0.5 { left = 1.0 - wear(i); }
    var strength = 1.0;
    let part = u32(i.part);
    if part > 0u && part <= 24u {
        let k = u32(i.state.x) * 24u + part - 1u;
        left = systems[k / 4u][k % 4u];
        strength = select(2.2, 1.4 + 1.4 * step(0.0, sin(t * 7.0)), left < 0.34);
    }
    var c = mix(vec3f(1.0, 0.45, 0.05), vec3f(0.12, 0.62, 1.0), smoothstep(0.45, 0.75, left));
    c = mix(vec3f(1.0, 0.06, 0.03), c, smoothstep(0.05, 0.36, left));
    return vec4f(c * shape * strength * i.power * ripple * flicker, 0.0);
}

// How many times bigger than a frigate it is: its stern is farther back.
fn big(i: ShipOut) -> f32 { return select(1.0, 5.0, i.hull.w < -400.0); }

// How worn the hull is here, 0 to 1: zones run into each other.
fn wear(i: ShipOut) -> f32 {
    let k = big(i);
    let along = (i.local.z - i.hull.w) / (40.0 * k) - 0.5;
    let slice = i32(floor(along));
    let t = smoothstep(0.15, 0.85, fract(along));
    let port = mix(zone_left(i.hull, 0u, slice), zone_left(i.hull, 0u, slice + 1), t);
    let starboard = mix(zone_left(i.hull, 1u, slice), zone_left(i.hull, 1u, slice + 1), t);
    return 1.0 - mix(port, starboard, smoothstep(-5.0 * k, 5.0 * k, i.local.x));
}

// What shows through a hole in the hull: decks and walls, lit by fires.
fn insides(i: ShipOut, heat: f32) -> vec3f {
    let cell = select(vec3f(9.0, 4.6, 11.0), vec3f(1.1, 0.7, 1.3), i.hull.z > 2.5);
    let d = normalize(i.ray) + vec3f(0.00013, 0.00017, 0.00011);
    var p = i.local + d * 0.02;
    var gone = 0.0;
    var c = vec3f(0.0);
    let t = scene.lens.w;
    // Through three rooms at most: some walls are torn away.
    for (var k = 0; k < 3; k++) {
        let room = floor(p / cell);
        let ahead = ((room + select(vec3f(0.0), vec3f(1.0), d > vec3f(0.0))) * cell - p) / d;
        let far = min(ahead.x, min(ahead.y, ahead.z));
        let h = p + d * far;
        gone += far;
        let luck = hash(room + 19.0);
        let fire = step(0.74, luck.x) * heat;
        let grain = clouds(h * 0.9, 2);
        let flame = smoothstep(0.30, 0.62, clouds(h * 0.45 + vec3f(0.0, -t * 0.7, t * 0.2), 3));
        let deck = select(0.045, 0.085, far == ahead.y);
        let beam = 0.6 + 0.9 * step(0.90, max(fract(h.x / 3.0), fract(h.z / 3.0)));
        var lit = vec3f(0.22, 0.27, 0.36) + fire * vec3f(3.4, 1.1, 0.25) * (0.25 + 1.1 * flame) * (0.8 + 0.2 * sin(t * 13.0 + luck.y * 40.0));
        // A lamp still burns here and there.
        lit += vec3f(0.5, 0.8, 1.2) * step(0.93, luck.y) * step(0.25, fract(t * (0.4 + luck.z) + luck.x));
        c = lit * (deck * beam * (0.6 + grain)) + vec3f(2.2, 0.62, 0.10) * fire * flame * flame * 0.25;
        c *= exp(-gone * 0.035);
        if hash(floor(h / (cell * 0.31)) + 5.0).x > 0.38 { break; }
        p = h + d * 0.02;
    }
    return c;
}

// Covers from 0 to 1 as `d` goes above 0, over the width of a pixel.
fn cover(d: f32, pixel: f32) -> f32 { return clamp(d / pixel + 0.5, 0.0, 1.0); }

// A stripe of this half width around d = 0.
fn stripe(d: f32, half: f32, pixel: f32) -> f32 { return cover(half - abs(d), pixel); }

// A saw blade between -1 and 1, for jagged edges.
fn jag(x: f32) -> f32 { return abs(fract(x) - 0.5) * 4.0 - 1.0; }

// Plates of the hull: how light this one is, its luck, and the gaps between them.
fn plates(p: vec3f, n: vec3f, size: vec2f, pixel: f32) -> vec3f {
    let a = abs(n);
    var q = select(p.zy, p.zx, a.y > max(a.x, a.z));
    q = select(q, p.xy, a.z > max(a.x, a.y));
    q /= size;
    q.x += 0.5 * f32(i32(floor(q.y)) & 1);
    let luck = hash(vec3f(floor(q), floor(dot(a, vec3f(1.0, 2.0, 3.0)) + 0.5))).xy;
    let e = min(fract(q), 1.0 - fract(q)) * size;
    let gap = cover(size.y * 0.018 - min(e.x, e.y), pixel) * smoothstep(0.25, 0.08, pixel / size.y);
    return vec3f(luck, gap);
}

// The colours of a ship. Both sides have several, but not in the same way: blue
// on light plates with cyan lines, red on dark ones with amber lines.
fn livery(i: ShipOut) -> vec3f {
    let tint = clamp((i.lit - 0.25) / 0.75, vec3f(0.0), vec3f(1.0));
    let blue = tint.b > tint.r;
    let main = tint * tint * 1.25 + 0.012;
    let deep = main * 0.30;
    let plain = select(vec3f(0.060, 0.052, 0.056), vec3f(0.58, 0.66, 0.78), blue);
    let dark = select(vec3f(0.018, 0.015, 0.017), vec3f(0.022, 0.032, 0.060), blue);
    let accent = select(vec3f(1.0, 0.42, 0.04), vec3f(0.10, 0.80, 0.95), blue);
    let bright = max(i.color.r, max(i.color.g, i.color.b));
    let shade = clamp(bright / 0.5, 0.0, 1.25);
    let k = big(i);
    // Patterns are as on a frigate, only larger.
    let p = i.local / k;
    let n = normalize(i.bare);
    let pixel = length(i.at) * 0.0011 / k;
    let ax = abs(p.x);
    // Machinery, barrels and glass stay as they are.
    let bare = bright < 0.2;
    let frigate = i.hull.z > 0.5 && i.hull.z < 2.5;
    let fighter = i.hull.z > 2.5 || (i.hull.z < 0.5 && i.hull.x > 0.5);
    if bare { return i.color * mix(vec3f(1.0), main * 2.0, 0.35); }
    if !frigate && !fighter { return mix(plain, main, 0.55) * shade; }

    var c = plain;
    if fighter {
        let kind = u32(i.hull.x + 0.5) % 3u;
        // Parallel to the front edge of the wings.
        let sweep = p.z + ax * 0.72;
        let wing = cover(ax - 1.35, pixel);
        if kind == 1u {
            // Broad bands across the wings, and a coloured nose and spine.
            var body = max(cover(p.z - 4.1 + ax * 1.6, pixel), cover(0.42 - ax, pixel) * cover(p.y, pixel));
            c = mix(c, main, body * (1.0 - wing));
            c = mix(c, main, wing * max(cover(sweep + 0.4, pixel), stripe(sweep + 3.0, 0.75, pixel)));
            c = mix(c, accent, wing * stripe(sweep + 1.35, 0.13, pixel));
            c = mix(c, dark, cover(ax - 5.9, pixel));
        } else if kind == 2u {
            // Splinters.
            let edge = p.z * 0.42 + jag(ax * 0.31 + p.z * 0.045) * 0.95;
            c = mix(main, plain, stripe(edge + 0.75, 0.62, pixel));
            c = mix(c, deep, cover(-(edge + 1.85), pixel));
            c = mix(c, accent, stripe(edge - 0.02, 0.055, pixel));
            c = mix(c, plain, cover(p.z - 6.3, pixel));
        } else {
            // Two long stripes, and wings split along their length.
            c = main;
            c = mix(c, plain, (1.0 - wing) * stripe(ax - 0.62, 0.22, pixel));
            c = mix(c, plain, wing * cover(ax - 3.1 - (p.z + 4.8) * 0.16, pixel));
            c = mix(c, deep, wing * cover(ax - 4.9 - (p.z + 4.8) * 0.16, pixel));
            c = mix(c, accent, wing * stripe(ax - 3.1 - (p.z + 4.8) * 0.16, 0.09, pixel));
            c = mix(c, accent, (1.0 - wing) * stripe(p.z - 5.2, 0.12, pixel));
        }
        // The fins carry the colour whatever the pattern.
        let fin = cover(p.y - 1.0, pixel) * cover(ax - 1.25, pixel) * cover(-2.0 - p.z, pixel);
        c = mix(c, mix(main, accent, stripe(p.y - 2.2, 0.14, pixel)), fin);
        let q = plates(p, n, vec2f(1.7, 0.95), pixel);
        c *= 0.86 + 0.22 * q.x;
        return mix(c, dark, q.z * 0.55) * shade;
    }

    // Plates stay small, or one could not tell how large the ship is.
    let close = pixel * k;
    let q = plates(i.local, n, vec2f(13.0, 6.2) * sqrt(k), close);
    let fine = plates(i.local + 3.0, n, vec2f(3.6, 1.9) * sqrt(k), close);
    let huge = plates(i.local + 11.0, n, vec2f(96.0, 46.0), close);
    var lines = 0.0;
    if (i.hull.w > -165.0 || (k > 1.5 && i.hull.w > -800.5)) {
        // The slender one: a coloured bow cut in a chevron, bands around the arch
        // and the engines, a dark keel.
        let point = p.z - select(62.0, 92.0, k > 1.5) - (13.0 - ax) * 1.5 + abs(p.y) * 0.8;
        c = mix(c, main, cover(point, pixel));
        lines = max(lines, stripe(point + 4.0, 0.9, pixel));
        c = mix(c, main, stripe(point + 11.0, 3.2, pixel));
        let arch = abs(p.z);
        c = mix(c, main, cover(25.0 - arch, pixel) * cover(arch - 9.0, pixel));
        lines = max(lines, stripe(arch - 26.2, 0.7, pixel));
        let aft = -p.z - select(66.0, 104.0, k > 1.5) + abs(p.y) * 1.1;
        c = mix(c, main, cover(aft, pixel));
        c = mix(c, plain, stripe(aft - 17.0, 3.0, pixel));
        c = mix(c, deep, stripe(aft - 26.0, 4.0, pixel));
        lines = max(lines, stripe(aft + 2.4, 0.7, pixel));
        c = mix(c, dark * 2.0, cover(-p.y - 9.5, pixel));
    } else {
        // The fork: its prongs dipped in colour with jagged edges, slanted claw
        // marks over the body, and a coloured tower.
        let dip = p.z - select(28.0, 64.0, k > 1.5) + jag(p.y * 0.085 + ax * 0.03) * 11.0;
        c = mix(c, main, cover(dip, pixel));
        lines = max(lines, stripe(dip + 3.2, 0.9, pixel));
        c = mix(c, deep, cover(p.z - 104.0 + abs(p.y) * 1.5, pixel));
        if k > 1.5 {
            // Sketches: dark slashes across the bow.
            let slash = p.z - 112.0 + ax * 0.55;
            c = mix(c, plain, stripe(slash, 5.5, pixel));
            c = mix(c, plain, stripe(slash - 17.0, 2.6, pixel));
            lines = max(lines, stripe(slash + 8.0, 0.8, pixel));
        }
        let claw = p.z + 74.0 + ax * 0.9 - p.y * 0.4;
        for (var k = 0; k < 3; k++) {
            c = mix(c, main, stripe(claw - f32(k) * 21.0 + 21.0, 6.8 - f32(k) * 1.4, pixel));
        }
        lines = max(lines, stripe(claw + 30.5, 0.8, pixel));
        c = mix(c, main, cover(select(-128.0, -140.0, k > 1.5) - p.z + abs(p.y) * 0.5, pixel));
    }
    // The tower: a coloured collar.
    if k > 1.5 {
        // The terraces: a line of colour around each, and a collar on the tower.
        if i.local.y > 130.0 && i.local.z < -100.0 { c = mix(plain, main, max(stripe(i.local.y - 176.0, 4.0, close), cover(i.local.y - 214.0, close) * cover(244.0 - i.local.y, close))); lines = stripe(i.local.y - 168.0, 0.8, close); }
        c *= 0.86 + 0.28 * huge.x;
        c = mix(c, main, step(0.90, huge.y) * 0.7);
    } else if p.y > 29.0 { c = mix(plain, main, cover(p.y - 34.0, pixel) * cover(43.0 - p.y, pixel)); }
    // Some plates were replaced, or belong to something else.
    c = mix(c, plain * 0.72, step(0.93, q.y));
    c = mix(c, deep, step(q.y, 0.05));
    c *= 0.80 + 0.26 * q.x + 0.10 * (fine.x - 0.5);
    c = mix(c, dark, max(q.z * 0.8, fine.z * 0.35));
    c = mix(c, accent, lines);
    return c * mix(0.75, 1.0, shade);
}

// A force field: thin lines of light, with waves that run over it.
fn field(i: ShipOut) -> vec3f {
    let q = vec2f(i.local.z + i.local.x * 0.6, i.local.y);
    let far = length(i.at);
    // Too thin to be drawn from afar.
    if far > 420.0 * big(i) { discard; }
    let cells = honeycomb(q / 1.1);
    let wave = pow(0.5 + 0.5 * sin(q.x * 0.35 + q.y * 0.6 - scene.lens.w * 1.3), 6.0);
    if cells < 0.90 - 0.35 * clamp(far / (300.0 * big(i)), 0.0, 1.0) - wave * 0.10 { discard; }
    return i.color * (0.10 + 0.75 * wave);
}

// The rooms of a frigate, apart from its bridge.
fn aboard(i: ShipOut, alarm: f32) -> vec3f {
    let p = i.local + i.state.xyz;
    let t = scene.lens.w;
    if i.kind == 5.0 { return screen(i, p) * 1.5; }
    if i.kind == 3.0 { return i.color * 1.35 * (1.0 - 0.5 * alarm * step(0.6, hash(vec3f(floor(t * 9.0), 1.0, 2.0)).x)); }
    // Walls are not seen from outside the room.
    if dot(i.normal, i.at) > 0.0 && i.state.w < 1.5 { discard; }
    let n = normalize(i.bare);
    let lamps = lit_by_lamps(i);
    var light = lamps.on;
    if i.part < 0.5 {
        // In the lift or the shuttle: the lamp of its cabin.
        let to = vec3f(0.0, 2.45, -0.3) - i.local;
        light += vec3f(0.85, 0.93, 1.0) * 1.3 * max(dot(n, normalize(to)) * 0.9 + 0.1, 0.0) / (0.5 + dot(to, to));
    }
    var c = i.color;
    var polish = 0.06;
    if abs(n.x) > 0.95 || abs(n.y) > 0.6 || abs(n.z) > 0.95 {
        // Plates on the walls and floors.
        let q = select(select(p.xz, p.zy, abs(n.x) > 0.95), p.xy, abs(n.z) > 0.95);
        let size = select(vec2f(2.4, 1.2), vec2f(1.5, 1.5), abs(n.y) > 0.6);
        let cell = q / size;
        let edge = min(fract(cell), 1.0 - fract(cell)) * size;
        let width = 0.014 + length(i.at) * 0.0011;
        let seam = smoothstep(width, 0.0, min(edge.x, edge.y));
        let own = hash(vec3f(floor(cell), 3.0));
        // Some plates of the floor are more polished than others.
        if n.y > 0.6 { polish = 0.10 + 0.22 * own.y * own.y; }
        c *= (0.80 + 0.36 * own.x) * (1.0 - 0.6 * seam * clamp(6.0 / length(i.at), 0.0, 1.0));
    }
    light = mix(light, vec3f(1.0, 0.10, 0.05) * (0.35 + 0.35 * sin(t * 5.0)), alarm * 0.4);
    // Polished: what grazes it shines a little.
    let rim = pow(1.0 - abs(dot(normalize(i.normal), normalize(i.at))), 4.0);
    return c * light * 1.5 + lamps.shine * polish + light * rim * 0.05;
}

fn painted(i: ShipOut) -> vec4f {
    // The player's own hull, from its rooms: only what is seen from outside.
    if abs(i.hull.z - 1.2) < 0.1 && (dot(i.normal, i.at) > 0.0 || i.kind == 7.0 || i.kind == 2.0) { discard; }
    if i.kind == 7.0 {
        return vec4f(field(i), nearness(i.at));
    }
    if i.power < -3.5 {
        return vec4f(cabin(i), nearness(i.at));
    }
    if i.power < -0.5 {
        return vec4f(indoors(i), nearness(i.at));
    }
    if i.kind == 4.0 {
        // The torn edge of a part.
        let heat = clouds(i.local * 1.1 + 3.0, 3);
        let glow = smoothstep(0.38, 0.62, heat) * (0.75 + 0.25 * sin(scene.lens.w * 2.6 + i.local.x * 0.7 + i.local.z));
        let cooled = select(1.0, i.power, i.hull.z > 1.5);
        return vec4f(vec3f(0.03) + vec3f(3.2, 0.75, 0.12) * glow * cooled, nearness(i.at));
    }
    // Pieces cool down, and show their inside.
    let heat = select(1.0, i.power, i.hull.z > 1.5);
    if i.hull.z > 1.5 && i.part == 0.0 && dot(i.normal, i.at) > 0.0 {
        return vec4f(insides(i, heat), nearness(i.at));
    }
    var worn = i.state.x;
    var hole = 0.0;
    if i.hull.z > 0.5 && i.hull.z < 2.5 && i.part == 0.0 {
        worn = wear(i);
        // Above 0, the plates are gone.
        hole = 0.16 + 0.265 * smoothstep(0.25, 1.0, worn) - clouds(i.local * 0.085 / (0.4 + 0.6 * big(i)) + 11.0, 5);
        hole = select(-1.0, hole, worn > 0.3);
        if hole > 0.0 {
            let edge = smoothstep(0.010, 0.0, hole);
            return vec4f(insides(i, heat) + vec3f(3.0, 0.75, 0.12) * edge * heat * (0.6 + 0.4 * sin(scene.lens.w * 2.3 + i.local.z)), nearness(i.at));
        }
    }
    if i.kind == 2.0 && i.wrecked == 0.0 {
        return vec4f(mix(i.color, vec3f(1.0), 0.35) * (0.3 + 7.0 * i.power), nearness(i.at));
    }
    // Lamps go out around the damage.
    if i.kind == 3.0 && i.wrecked == 0.0 && hash(floor(i.local * 0.4)).x > worn * 1.3 * f32(i.hull.z > 0.5) {
        return vec4f(i.color * 2.2, nearness(i.at));
    }
    let hue = livery(i);
    let n = normalize(i.normal);
    if i.hull.y > 0.5 && i.hull.z < 0.5 {
        // Parked in a hangar.
        let lamps = lit_by_lamps(i);
        return vec4f(hue * lamps.on * 1.5 + lamps.shine * 0.25, nearness(i.at));
    }
    let eye = normalize(-i.at);
    let sun = max(dot(n, scene.sun.xyz), 0.0);
    let gleam = pow(max(dot(reflect(-scene.sun.xyz, n), eye), 0.0), 24.0);
    let rim = pow(1.0 - max(dot(n, eye), 0.0), 3.0);
    // Burns spread as the hull is damaged.
    let burnt = smoothstep(0.74, 0.30, clouds(i.local * 0.55 / (0.5 + 0.5 * big(i)), 3) + 0.35 * (1.0 - worn)) * worn;
    // Soot around the holes.
    let soot = smoothstep(-0.085, -0.003, hole) * 0.92;
    let ash = 0.4 + 0.6 * clouds(i.local * 1.3, 3);
    let base = mix(mix(hue, vec3f(0.02), max(burnt * 0.85, soot)), vec3f(0.06) * ash, i.wrecked * 0.45);
    var c = base * (vec3f(1.0, 0.94, 0.84) * sun * 2.4 + vec3f(0.10, 0.14, 0.24));
    c += (vec3f(0.16, 0.15, 0.13) + hue * 0.8) * gleam * (1.0 - max(burnt, i.wrecked));
    if i.wrecked > 0.0 {
        // Embers.
        let glow = smoothstep(0.66, 0.76, clouds(i.local * 0.9 + 7.0, 3));
        c += vec3f(2.4, 0.6, 0.12) * glow * (0.7 + 0.3 * sin(scene.lens.w * 3.0 + i.local.x + i.local.z));
    }
    // Fighters are small and often in the shade: their colour still has to show.
    if i.hull.z < 0.5 || i.hull.z > 2.5 { c += base * base * 0.9 + base * 0.22; }
    c += (vec3f(0.10, 0.15, 0.25) + hue * 0.6) * rim * 0.25;
    c += vec3f(1.0, 0.6, 0.3) * i.state.y * 0.22;
    if i.state.z > 0.0 {
        // Lit by the matter around the hole.
        let d = length(i.to_core);
        c += base * i.lit * i.state.z * max(dot(n, i.to_core / d) + 0.25, 0.0) * 5000.0 / (d * d / (big(i) * big(i)) + 500.0);
    }
    return vec4f(c, nearness(i.at));
}

// For what is around the player: tells how much of a point it covers instead.
@fragment
fn near_fragment(i: ShipOut) -> @location(0) vec4f {
    let c = vec4f(painted(i).rgb, 1.0);
    // See `veil`.
    return select(c, vec4f(0.0), i.power < -0.5 && i.power > -3.5 && i.state.w > 1.5);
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
    let cells = honeycomb(vec2f(i.local.z, atan2(i.local.y, i.local.x) * 26.0 * big(i)) / (5.5 * sqrt(big(i))));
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

// The other place, where distance means nothing: light drawn out into threads
// along the way, and a web of space that goes by faster and faster.
fn beyond(d: vec3f) -> vec3f {
    let n = scene.fold.xyz;
    let gone = scene.beyond.y;
    let pace = scene.beyond.z;
    let a = normalize(cross(n, select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(n.y) > 0.9)));
    let b = cross(n, a);
    let along = dot(d, n);
    let off = sqrt(max(1.0 - along * along, 0.0));
    let round_ = vec2f(dot(d, a), dot(d, b)) / max(off, 0.0001);
    let around = atan2(round_.y, round_.x) / (2.0 * PI) + 0.5;
    // Constant speed in this measure is a constant speed past the ship.
    let depth = along / max(off, 0.015);
    let path = depth + gone;
    // Far ahead everything runs together.
    let clear = smoothstep(0.03, 0.30, off);
    let long_ = 1.0 / (1.0 + 7.0 * pace);

    // Veils of light.
    let twist = 0.10 * sin(path * 0.11 * long_);
    let q = vec2f(round_.x * cos(twist) - round_.y * sin(twist), round_.x * sin(twist) + round_.y * cos(twist));
    let veil = clouds(vec3f(q * 2.2, path * 0.16 * long_), 4);
    let fine = noise(vec3f(q * 11.0, path * 0.30 * long_)) * noise(vec3f(q * 23.0, path * 0.22 * long_ + 9.0));
    var c = mix(vec3f(0.03, 0.05, 0.20), vec3f(0.16, 0.05, 0.34), smoothstep(0.35, 0.65, veil)) * (0.35 + 1.1 * veil * veil);
    c += mix(vec3f(0.10, 0.35, 1.0), vec3f(0.65, 0.40, 1.0), veil) * pow(fine * 1.9, 3.0) * (0.7 + 2.2 * pace) * clear;

    // Threads: stars drawn out.
    for (var k = 0; k < 3; k++) {
        let lanes = 70.0 + 60.0 * f32(k);
        let lane = floor(around * lanes);
        let h = hash(vec3f(lane, f32(k) * 7.0, 3.0));
        let across = abs(fract(around * lanes) - 0.5) * 2.0;
        let period = (6.0 + 12.0 * h.y) * (1.0 + 6.0 * pace);
        let t = fract((path * (0.8 + 0.5 * h.z)) / period + h.x);
        let line = smoothstep(0.55 - 0.45 * pace, 0.97, t) * smoothstep(1.0, 0.985, t);
        c += mix(vec3f(0.45, 0.70, 1.0), vec3f(1.0, 0.95, 1.0), h.z) * line * smoothstep(0.9, 0.0, across) * step(0.45, h.x) * (0.5 + 1.1 * pace) * clear;
    }

    // The web: rings across the way and lines along it. At speed the rings melt.
    let ring = abs(fract(path / 5.0) - 0.5) * 2.0;
    let rings = smoothstep(0.10 + 0.05 * abs(depth) * 0.3, 0.0, 1.0 - ring) * (1.0 - smoothstep(0.15, 0.6, pace));
    let spoke = abs(fract(around * 24.0) - 0.5) * 2.0;
    let spokes = smoothstep(0.06, 0.0, 1.0 - spoke);
    c += vec3f(0.20, 0.45, 1.0) * (rings * 0.9 + spokes * 0.22) * clear;

    // Bluer and brighter ahead, redder and dimmer behind, as light is at speed.
    let fast = 0.35 + 0.5 * pace;
    let doppler = sqrt(1.0 - fast * fast) / (1.0 - fast * along);
    c *= clamp(pow(vec3f(doppler), vec3f(0.6, 0.9, 1.3)), vec3f(0.15), vec3f(2.2, 2.6, 3.4));
    // Bright, but never so much that it hides the way or dazzles.
    c = c * 0.30 / (1.0 + 0.16 * max(c.r, max(c.g, c.b)));
    // The end of the way.
    c += vec3f(0.75, 0.88, 1.0) * (exp(-off * (26.0 - 14.0 * pace)) * (0.6 + 2.0 * pace) + exp(-off * 5.0) * 0.25 * pace) * step(0.0, along);
    return c;
}

const PLANET = vec3f(-0.62, -0.30, 0.72);

@fragment
fn sky_fragment(i: SkyOut) -> @location(0) vec4f {
    let seen = normalize(i.ray);
    let mouth = scene.fold.w;
    if mouth >= 0.999 { return vec4f(space(seen), 0.0); }
    let n = scene.fold.xyz;
    let along = clamp(dot(seen, n), -1.0, 1.0);
    let off = acos(along);
    let edge = mouth * PI;
    let side = normalize(seen - n * along + vec3f(0.00001, 0.0, 0.0));
    var c = vec3f(0.0);
    if off > edge - 0.01 && scene.beyond.x > 0.0 { c = beyond(seen) * scene.beyond.x; }
    if off < edge {
        let x = off / edge;
        let from_ = drawn(x, mouth) * PI;
        let a = dragged(x, mouth);
        let turned = side * cos(a) + cross(n, side) * sin(a);
        // Falling light gains energy: bluer as space closes.
        let shift = mix(vec3f(1.0), vec3f(0.75, 1.05, 1.55), 1.0 - mouth);
        c = mix(c, space(n * cos(from_) + turned * sin(from_)) * shift, smoothstep(edge, edge - 0.01, off));
    }
    // Light that goes around the mouth gathers along its edge.
    let bent = smoothstep(1.0, 0.75, mouth) * smoothstep(0.0, 0.02, mouth);
    let away = abs(off - edge);
    let grain = 0.5 + 0.8 * noise(side * 5.0 + vec3f(scene.lens.w * 0.8));
    c += vec3f(0.60, 0.80, 1.0) * bent * (exp(-away * 90.0) * 1.6 * grain + exp(-away * 14.0) * 0.28);
    return vec4f(c, 0.0);
}

// The sky as it is.
fn space(d: vec3f) -> vec3f {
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
    return c;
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

// ---- Black holes

struct Hole {
    place: vec4f,  // from the camera, in its axes; radius of the shadow
    axis: vec4f,   // of the matter turning around it; how bright that is
    side: vec4f,   // any direction across the axis; how far light may bend
    color: vec4f,  // light of that matter; strength of the ring of light
}
struct Holes {
    view: vec4f,   // horizontal and vertical scale, seconds, how many
    list: array<Hole, 24>,
}
@group(0) @binding(4) var<uniform> holes: Holes;

// Follows a ray of light around a hole, step by step, and gathers what the
// matter turning around it shines: its light, then the share of what is behind
// that still shows. Lengths are in Schwarzschild radii; the shadow of a hole is
// 2.6 of them wide.
fn orbit(from_: vec3f, dir: vec3f, hole: Hole) -> vec4f {
    let axis = hole.axis.xyz;
    var p = from_ + dir * max(-dot(from_, dir) - 9.0, 0.0);
    var v = dir;
    let turn_ = cross(p, v);
    let momentum = dot(turn_, turn_);
    var light = vec3f(0.0);
    var clear = 1.0;
    var above = dot(p, axis);
    for (var i = 0; i < 60; i++) {
        let r = length(p);
        if r < 1.02 || (r > 9.2 && dot(p, v) > 0.0) { break; }
        let step_ = clamp(0.16 * r, 0.08, 1.2);
        v -= p * (1.5 * momentum / pow(r, 5.0) * step_);
        let next = p + v * step_;
        let after = dot(next, axis);
        if above * after < 0.0 {
            let q = mix(p, next, above / (above - after));
            let far = length(q);
            if far > 2.3 && far < 7.2 {
                let edge = smoothstep(2.3, 3.0, far) * smoothstep(7.2, 4.6, far);
                // Matter near the hole turns at a good share of the speed of
                // light: brighter on the side that comes to us. Climbing away
                // from the hole costs light some of its energy.
                let speed = sqrt(0.5 / far);
                let towards = dot(cross(axis, q) / far, -normalize(v));
                let shift = sqrt(max(1.0 - 1.5 / far, 0.02)) / (1.0 - speed * towards);
                let heat = pow(3.0 / far, 0.75) * shift;
                let a = atan2(dot(q, cross(axis, hole.side.xyz)), dot(q, hole.side.xyz)) - holes.view.z * 1.6;
                let grain = 0.45 + 1.1 * noise(vec3f(cos(a) * 2.5, sin(a) * 2.5, far * 3.4)) * noise(vec3f(cos(a) * 1.2, sin(a) * 1.2, far * 9.0 + 5.0)) * 2.0;
                let tone = mix(hole.color.rgb, vec3f(1.0, 0.96, 0.9), clamp(heat * 1.1 - 0.45, 0.0, 0.85));
                light += clear * tone * edge * grain * heat * heat * heat * 3.2 * hole.axis.w;
                clear *= 1.0 - 0.8 * edge * min(grain, 1.0);
            }
        }
        p = next;
        above = after;
    }
    return vec4f(light, clear);
}

fn on_screen(p: vec3f) -> vec2f { return p.xy / max(p.z, 0.001) * holes.view.xy; }

// Follows a ray back through the space that ships fold around themselves. Within
// a bubble, all that is seen is drawn in towards the middle, the ship too, and
// turns with it; what lay outside closes over it. `near` tells what stands before
// a bubble, which is left alone.
struct Folded { dir: vec3f, light: vec3f }
fn unfold(from_: vec3f, near: f32) -> Folded {
    var o = Folded(from_, vec3f(0.0));
    for (var k = 0; k < i32(holes.view.w); k++) {
        let b = holes.list[k];
        if b.axis.w >= 0.0 { break; }
        let r = b.place.w;
        let far = length(b.place.xyz);
        if far > r && near * (far - r) > 1.0 { continue; }
        let centre = b.place.xyz / max(far, 0.001);
        let edge = min(asin(min(r / max(far, 0.001), 1.0)), 1.3);
        let along = clamp(dot(o.dir, centre), -1.0, 1.0);
        let off = acos(along);
        let x = off / edge;
        let pinch = b.side.w;
        var to = off;
        var spin = 0.0;
        if b.axis.w < -1.5 {
            if x > 1.3 { continue; }
            let front = exp(-pow((x - 1.0) / 0.09, 2.0));
            to = off * (1.0 - 0.3 * pinch * front);
            o.light += b.color.rgb * front * b.color.a;
        } else {
            if x >= 1.6 { continue; }
            // Light that only passes by bends too, less and less.
            let aside = edge * 0.22 * pinch * pow(min((1.6 - x) / 0.6, 1.0), 2.0);
            to = edge * pow(clamp(x, 0.0001, 1.0), 1.0 - pinch) + max(off - edge, 0.0) - aside * min(x, 1.0);
            let in_ = max(1.0 - x, 0.0);
            spin = pinch * pinch * 2.2 * in_ * in_;
            // Light gathers at the edge, and in the middle as it closes.
            let rim = (0.15 + 0.75 * noise(normalize(o.dir - centre * along) * 3.0 + holes.view.z * 0.9)) * exp(-pow((x - 1.0) / 0.014, 2.0)) + 0.16 * exp(-abs(x - 1.0) * 9.0) + 0.5 * pinch * pinch * exp(-x * x * 14.0);
            o.light += mix(b.color.rgb, vec3f(1.0), 0.35) * rim * b.color.a;
        }
        let out_ = normalize(o.dir - centre * along + vec3f(0.00001, 0.0, 0.0));
        let turned = out_ * cos(spin) + cross(centre, out_) * sin(spin);
        o.dir = centre * cos(to) + turned * sin(to);
    }
    o.dir = normalize(vec3f(o.dir.xy, max(o.dir.z, 0.05)));
    return o;
}

// Lays what is around the player over the rest.
@fragment
fn overlay(i: Full) -> @location(0) vec4f { return textureSampleLevel(image, smooth_, i.uv, 0.0); }

// Bends the finished image around black holes. The image keeps how near each
// point is, so that what stands before a hole is left alone, and that light
// from far behind it bends more than light from just behind, as it should.
@fragment
fn lens(i: Full) -> @location(0) vec4f {
    let flat_ = vec2f(i.uv.x * 2.0 - 1.0, 1.0 - i.uv.y * 2.0);
    let folded = unfold(normalize(vec3f(flat_ / holes.view.xy, 1.0)), textureSampleLevel(image, smooth_, i.uv, 0.0).a);
    let dir = folded.dir;
    let uv = on_screen(dir) * vec2f(0.5, -0.5) + 0.5;
    let here = textureSampleLevel(image, smooth_, uv, 0.0);
    let pixel = 2.0 / (holes.view.y * f32(textureDimensions(image).y));
    var light = folded.light;
    var clear = 1.0;
    var moved = vec2f(0.0);
    var front = 0.0;
    var most_moved = -1.0;
    for (var k = 0; k < i32(holes.view.w); k++) {
        let hole = holes.list[k];
        if hole.axis.w < 0.0 { continue; }
        let r = hole.place.w;
        let along = dot(hole.place.xyz, dir);
        if along <= 0.0 { continue; }
        let foot = dir * along;
        let off = foot - hole.place.xyz;
        let miss = length(off);
        if miss > hole.side.w || here.a * along > 1.0 { continue; }
        let dot_ = along * pixel;
        if hole.axis.w > 0.0 && miss < r * 3.2 && r > dot_ * 0.8 {
            let scale = 2.598 / r;
            let seen = orbit(-hole.place.xyz * scale, dir, hole);
            light += clear * seen.rgb;
            clear *= seen.a;
        }
        // Light that went around the hole before it left.
        let width = 0.035 + dot_ / r;
        let ring = exp(-pow((miss / r - 1.03) / width, 2.0)) * 0.05 / width;
        light += clear * mix(hole.color.rgb, vec3f(1.0), 0.6) * ring * hole.color.a;
        clear *= smoothstep(r - dot_, r + dot_, miss);
        // The deflection of light by a mass: 2 Rs / b. Here as a distance
        // across the hole, for a source this far behind it.
        let behind = select(1.0 / max(here.a, 0.00001) - along, 1e6, here.a < 0.00002);
        let depth = along * behind / (along + behind);
        let fade = 1.0 - pow(miss / hole.side.w, 2.0);
        let most = hole.side.w * 0.3;
        let bend = min(0.77 * r * depth, most * most) * fade * fade;
        let source = miss - bend / max(miss, r * 0.5);
        let shift = on_screen(hole.place.xyz + off / max(miss, 0.0001) * source) - on_screen(foot);
        moved += shift;
        if length(shift) > most_moved {
            most_moved = length(shift);
            front = 1.0 / along;
        }
    }
    var c = here;
    var at = uv;
    if front > 0.0 {
        at = uv + moved * vec2f(0.5, -0.5);
        c = textureSampleLevel(image, smooth_, at, 0.0);
        // What stands before the hole has no image behind it.
        if c.a > front { c = here; at = uv; }
    }
    // Folded space bends blue light a little more than red.
    let split = (uv - i.uv) * 0.035;
    if dot(split, split) > 1e-9 {
        c.r = mix(c.r, textureSampleLevel(image, smooth_, at - split, 0.0).r, 0.8);
        c.b = mix(c.b, textureSampleLevel(image, smooth_, at + split, 0.0).b, 0.8);
    }
    return vec4f(light + clear * c.rgb, 1.0);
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
