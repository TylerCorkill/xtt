// Tessellated world-space triangles (lines, arrows, freehand, cursor glyphs).
struct Globals {
    view_proj: mat4x4<f32>,
    px: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(@location(0) pos: vec2<f32>, @location(1) color: vec4<f32>) -> VOut {
    var o: VOut;
    o.pos = g.view_proj * vec4<f32>(pos, 0.0, 1.0);
    o.color = vec4<f32>(color.rgb * color.a, color.a);
    return o;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    return in.color;
}
