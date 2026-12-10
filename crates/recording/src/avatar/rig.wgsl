struct Uniforms {
    crop: vec4<f32>,
    opacity: f32,
    mode: u32,
    _pad0: f32,
    _pad1: f32,
};

@group(0) @binding(0)
var<uniform> uniforms: Uniforms;

@group(1) @binding(0)
var part_tex: texture_2d<f32>;

@group(1) @binding(1)
var part_sampler: sampler;

struct VertexIn {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
};

struct VertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    var out: VertexOut;
    let nx = (in.position.x - uniforms.crop.x) / uniforms.crop.z;
    let ny = (in.position.y - uniforms.crop.y) / uniforms.crop.w;
    out.clip_position = vec4<f32>(nx * 2.0 - 1.0, 1.0 - ny * 2.0, 0.0, 1.0);
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let sample = textureSample(part_tex, part_sampler, in.uv);
    if uniforms.mode == 1u {
        if sample.a < 0.22 {
            discard;
        }
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    if uniforms.mode == 2u {
        let shadow_alpha = sample.a * uniforms.opacity;
        return vec4<f32>(0.16 * shadow_alpha, 0.13 * shadow_alpha, 0.22 * shadow_alpha, shadow_alpha);
    }
    return sample * uniforms.opacity;
}
