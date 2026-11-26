// Bends the picture under every shield dome: a slight lens towards the rim,
// and the ripples of recent hits travelling across, so the ship beneath seems
// to shiver behind the glass.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

@group(0) @binding(0) var screen_texture: texture_2d<f32>;
@group(0) @binding(1) var texture_sampler: sampler;

struct WarpDome {
    // In logical pixels, y down.
    center: vec2<f32>,
    radius: f32,
    strength: f32,
    // Origin (xy, pixels), age from 0 to 1, strength. Age 1 or more is unused.
    ripples: array<vec4<f32>, 4>,
}

struct ShieldWarp {
    resolution: vec2<f32>,
    time: f32,
    count: u32,
    domes: array<WarpDome, 12>,
}

@group(0) @binding(2) var<uniform> warp: ShieldWarp;

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let frag = in.uv * warp.resolution;
    var offset = vec2<f32>(0.0, 0.0);
    for (var i = 0u; i < warp.count; i = i + 1u) {
        let dome = warp.domes[i];
        let rel = frag - dome.center;
        let length_px = length(rel);
        let r = length_px / dome.radius;
        if r < 1.0 {
            // Fades out at the rim so the distortion has no hard edge.
            let inside = 1.0 - smoothstep(0.88, 1.0, r);
            let dir = rel / max(length_px, 0.001);
            // A glass lens: the picture is drawn in a little towards the rim.
            offset = offset - dir * pow(r, 3.0) * dome.strength * 4.0 * inside;
            for (var j = 0; j < 4; j = j + 1) {
                let rp = dome.ripples[j];
                if rp.z < 1.0 {
                    let from_origin = frag - rp.xy;
                    let d = length(from_origin) / dome.radius;
                    let front = rp.z * 2.2;
                    let band = exp(-pow((d - front) / 0.16, 2.0));
                    let fall = (1.0 - rp.z) * (1.0 - rp.z);
                    let wave = sin((d - front) * 40.0) * band * fall * rp.w;
                    let away = from_origin / max(length(from_origin), 0.001);
                    offset = offset + away * wave * 6.0 * inside;
                }
            }
        }
    }
    return textureSample(screen_texture, texture_sampler, (frag + offset) / warp.resolution);
}
