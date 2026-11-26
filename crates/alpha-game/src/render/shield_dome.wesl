// The shield dome: clear glass that gathers opacity towards the very edge,
// with a faint energy lattice, a glossy highlight, and ripples that travel
// across it from every hit.

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
}

struct DomeParams {
    // Emissive colour and overall opacity.
    color: vec4<f32>,
    // 1 right after a hit, fading to 0.
    flash: f32,
    time: f32,
    // The ship's heading, so the highlight stays put in the world.
    heading: f32,
    // How far the dome has formed, from 0 (just started) to 1.
    build: f32,
    // Origin (xy, on the rim, in dome coordinates), age from 0 to 1 and
    // strength of each ripple. Age 1 or more means unused.
    ripples: array<vec4<f32>, 4>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> dome: DomeParams;

fn fmod2(x: vec2<f32>, y: vec2<f32>) -> vec2<f32> {
    return x - y * floor(x / y);
}

// Position inside the nearest cell of a hexagonal grid, cells 1 wide.
fn hex_local(p: vec2<f32>) -> vec2<f32> {
    let r = vec2<f32>(1.0, 1.7320508);
    let h = r * 0.5;
    let a = fmod2(p, r) - h;
    let b = fmod2(p - h, r) - h;
    if dot(a, a) < dot(b, b) {
        return a;
    }
    return b;
}

fn hex_dist(p: vec2<f32>) -> f32 {
    let q = abs(p);
    return max(q.x * 0.8660254 + q.y * 0.5, q.y);
}

fn hash2(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.uv * 2.0 - vec2<f32>(1.0, 1.0);
    // While the dome forms it is a smaller dome, growing outwards; `q` is the
    // position on that dome, `p` the one in the final dome (for the ripples).
    let b = clamp(dome.build, 0.0, 1.0);
    let forming = 1.0 - b;
    let formed = 1.0 - forming * forming;
    let q = p / max(formed, 0.03);
    let r = length(q);
    if r > 1.0 {
        discard;
    }
    let aa = 1.0 - smoothstep(0.985, 1.0, r);

    // Nearly clear in the middle, opaque at the very edge.
    let edge = pow(r, 9.0);
    let rim = pow(r, 18.0);

    // A glossy highlight, lit from the upper left of the world.
    let c = cos(-dome.heading);
    let s = sin(-dome.heading);
    let world_light = normalize(vec2<f32>(-0.55, 0.8));
    let light = vec2<f32>(
        c * world_light.x - s * world_light.y,
        s * world_light.x + c * world_light.y,
    );
    let dir = q / max(r, 0.0001);
    let crescent = pow(max(dot(dir, light), 0.0), 8.0) * smoothstep(0.6, 0.96, r);
    let to_blob = q - light * 0.6;
    let blob = exp(-dot(to_blob, to_blob) * 40.0);

    // A faint lattice of energy cells, stronger towards the rim.
    let hp = q * 8.0;
    let local = hex_local(hp);
    let cell = hp - local;
    let line = smoothstep(0.40, 0.5, hex_dist(local));
    let shimmer = 0.5 + 0.5 * sin(dome.time * 1.3 + hash2(cell) * 6.2831853);
    let lattice = line * (0.25 + 0.75 * shimmer) * (0.04 + 0.96 * smoothstep(0.55, 1.0, r))
        * (1.0 + forming * 3.0);

    // Ripples spreading from the points that were hit.
    var wave = 0.0;
    var core = 0.0;
    for (var i = 0; i < 4; i = i + 1) {
        let rp = dome.ripples[i];
        if rp.z < 1.0 {
            let d = distance(p, rp.xy);
            let front = rp.z * 2.2;
            let band = exp(-pow((d - front) / 0.14, 2.0));
            let fall = (1.0 - rp.z) * (1.0 - rp.z);
            wave = wave + band * fall * rp.w * (0.65 + 0.35 * sin((d - front) * 40.0));
            core = core + exp(-d * d / 0.04) * pow(1.0 - rp.z, 3.0) * rp.w;
        }
    }

    let tint = mix(dome.color.rgb, vec3<f32>(0.85, 0.95, 1.0), rim * 0.4);
    let energy = 0.04 + edge * (0.9 + forming * 1.6) + dome.flash * (0.35 + edge) + lattice * 0.5
        + wave * 2.2 + core * 2.5 + crescent * 0.5 + blob * 0.18;
    let alpha = 0.01 + 0.5 * edge * (1.0 + forming) + 0.25 * rim + lattice * 0.08 + wave * 0.5 + core * 0.6
        + dome.flash * (0.1 + 0.4 * edge) + crescent * 0.12 + blob * 0.02;

    return vec4<f32>(tint * energy, clamp(alpha, 0.0, 1.0) * dome.color.a * aa * (0.4 + 0.6 * b));
}
