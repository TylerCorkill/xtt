// Instanced SDF shapes: rectangle and rounded rectangle (corner radius in params.z), ellipse, diamond, sticky (with shadow), dot grid.
// Output is premultiplied alpha. Keep dash constants in sync with render/style.rs.

struct Globals {
    view_proj: mat4x4<f32>,
    // x: world units per physical pixel, y: physical px per world unit
    px: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;

struct Inst {
    @location(0) center: vec2<f32>,
    @location(1) half: vec2<f32>,
    @location(2) params: vec4<f32>, // rotation, stroke width, corner radius, opacity
    @location(3) kind: u32,
    @location(4) fill: vec4<f32>,
    @location(5) stroke: vec4<f32>,
};

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) half: vec2<f32>,
    @location(2) @interpolate(flat) params: vec4<f32>,
    @location(3) @interpolate(flat) kind: u32,
    @location(4) @interpolate(flat) fill: vec4<f32>,
    @location(5) @interpolate(flat) stroke: vec4<f32>,
    @location(6) world: vec2<f32>,
};

const SHADOW_PAD: f32 = 18.0;

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Inst) -> VOut {
    let corner = vec2<f32>(f32(vi & 1u) * 2.0 - 1.0, f32((vi >> 1u) & 1u) * 2.0 - 1.0);
    let k = inst.kind & 0xffu;
    var pad = inst.params.y * 0.5 + 2.0 * g.px.x;
    if (k == 3u) { pad = pad + SHADOW_PAD; }
    if (k == 4u) { pad = 0.0; }
    let local = corner * (inst.half + vec2<f32>(pad));
    let c = cos(inst.params.x);
    let s = sin(inst.params.x);
    let world = inst.center + vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
    var o: VOut;
    o.pos = g.view_proj * vec4<f32>(world, 0.0, 1.0);
    o.local = local;
    o.half = inst.half;
    o.params = inst.params;
    o.kind = inst.kind;
    o.fill = inst.fill;
    o.stroke = inst.stroke;
    o.world = world;
    return o;
}

fn sd_round_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// Inigo Quilez's ellipse approximation (good enough for AA bands).
fn sd_ellipse(p: vec2<f32>, r: vec2<f32>) -> f32 {
    let rr = max(r, vec2<f32>(1e-3));
    let k0 = length(p / rr);
    let k1 = length(p / (rr * rr));
    if (k1 < 1e-6) { return -min(rr.x, rr.y); }
    return k0 * (k0 - 1.0) / k1;
}

fn ndot(a: vec2<f32>, b: vec2<f32>) -> f32 { return a.x * b.x - a.y * b.y; }

fn sd_rhombus(p0: vec2<f32>, b: vec2<f32>) -> f32 {
    let bb = max(b, vec2<f32>(1e-3));
    let p = abs(p0);
    let h = clamp(ndot(bb - 2.0 * p, bb) / dot(bb, bb), -1.0, 1.0);
    let d = length(p - 0.5 * bb * vec2<f32>(1.0 - h, 1.0 + h));
    return d * sign(p.x * bb.y + p.y * bb.x - bb.x * bb.y);
}

// Perimeter parameter (arc length, approx) of point p for dash placement. Returns (s, perimeter).
// Rounded box: straight edges plus quarter arcs of radius r, clockwise from the top edge's
// left end, so dashes stay continuous through big corners. r = 0 is the sharp box.
fn perim_round_rect(p: vec2<f32>, h: vec2<f32>, r: f32) -> vec2<f32> {
    let hi = max(h - vec2<f32>(r), vec2<f32>(0.0));
    let lx = 2.0 * hi.x;
    let ly = 2.0 * hi.y;
    let arc = 1.5707963 * r;
    let per = 2.0 * (lx + ly) + 4.0 * arc;
    let q = abs(p) - hi;
    var s: f32;
    if (r > 0.0 && q.x > 0.0 && q.y > 0.0) {
        // Corner: arc length from where the previous edge ends.
        let from_vert = atan2(q.x, q.y) * r; // 0 on the top/bottom edge side
        let from_horz = atan2(q.y, q.x) * r; // 0 on the left/right edge side
        if (p.x >= 0.0 && p.y < 0.0) { s = lx + from_vert; }
        else if (p.x >= 0.0) { s = lx + arc + ly + from_horz; }
        else if (p.y >= 0.0) { s = 2.0 * lx + 2.0 * arc + ly + from_vert; }
        else { s = 2.0 * lx + 3.0 * arc + 2.0 * ly + from_horz; }
    } else if (q.y >= q.x) {
        if (p.y < 0.0) { s = p.x + hi.x; } else { s = lx + 2.0 * arc + ly + (hi.x - p.x); }
    } else {
        if (p.x > 0.0) { s = lx + arc + (p.y + hi.y); } else { s = 2.0 * lx + 3.0 * arc + ly + (hi.y - p.y); }
    }
    return vec2<f32>(s, per);
}

fn perim_ellipse(p: vec2<f32>, r: vec2<f32>) -> vec2<f32> {
    let a = r.x;
    let b = r.y;
    let hh = (a - b) * (a - b) / max((a + b) * (a + b), 1e-6);
    let per = 3.14159265 * (a + b) * (1.0 + 3.0 * hh / (10.0 + sqrt(max(4.0 - 3.0 * hh, 0.0))));
    let ang = atan2(p.y * a, p.x * b); // parametric angle
    return vec2<f32>((ang + 3.14159265) / 6.2831853 * per, per);
}

fn perim_diamond(p: vec2<f32>, h: vec2<f32>) -> vec2<f32> {
    let l = length(h);
    let per = 4.0 * l;
    let t = clamp(abs(p.x) / max(h.x, 1e-3), 0.0, 1.0);
    var s: f32;
    if (p.y < 0.0 && p.x >= 0.0) { s = t * l; }
    else if (p.y >= 0.0 && p.x >= 0.0) { s = l + (1.0 - t) * l; }
    else if (p.y >= 0.0) { s = 2.0 * l + t * l; }
    else { s = 3.0 * l + (1.0 - t) * l; }
    return vec2<f32>(s, per);
}

fn cov(d: f32, aa: f32) -> f32 {
    return clamp(0.5 - d / aa, 0.0, 1.0);
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    // Derivatives in uniform control flow: world units per pixel along the local frame.
    let fw = fwidth(in.local);
    let aa = max(length(fw) * 0.7071, 1e-5);
    let fww = fwidth(in.world);

    let kind = in.kind & 0xffu;
    let dash = (in.kind >> 8u) & 0xffu;
    let no_stroke = (in.kind & 0x10000u) != 0u;
    let p = in.local;
    let h = in.half;
    let sw_raw = in.params.y;
    let opacity = in.params.w;

    if (kind == 4u) {
        // dot grid: params.y = spacing, params.z = dot radius (world)
        let sp = sw_raw;
        let cell = (fract(in.world / sp + vec2<f32>(0.5)) - vec2<f32>(0.5)) * sp;
        let aag = max(length(fww) * 0.7071, 1e-5);
        let a = cov(length(cell) - in.params.z, aag) * in.stroke.a;
        return vec4<f32>(in.stroke.rgb * a, a);
    }

    var d: f32;
    var sp: vec2<f32>;
    if (kind == 1u) {
        d = sd_ellipse(p, h);
        sp = perim_ellipse(p, h);
    } else if (kind == 2u) {
        d = sd_rhombus(p, h);
        sp = perim_diamond(p, h);
    } else {
        let r = min(in.params.z, min(h.x, h.y));
        d = sd_round_box(p, h, r);
        sp = perim_round_rect(p, h, r);
    }

    // fill
    let fa = cov(d, aa) * in.fill.a;
    var col = vec4<f32>(in.fill.rgb * fa, fa);

    // sticky shadow beneath the body
    if (kind == 3u) {
        let ds = sd_round_box(p - vec2<f32>(0.0, 3.0), h, min(in.params.z, min(h.x, h.y)));
        let blur = 8.0;
        let sa = 0.22 * (1.0 - smoothstep(-blur, blur, ds)) * (1.0 - fa);
        col = vec4<f32>(col.rgb, col.a + sa);
    }

    // stroke (centered on the outline). Thin strokes are clamped to 1px with reduced alpha.
    if (!no_stroke && sw_raw > 0.0 && in.stroke.a > 0.0) {
        let sw = max(sw_raw, aa);
        let thin = sw_raw / sw;
        var sa: f32;
        if (dash == 2u) {
            let period = 2.5 * sw_raw + 3.0;
            let n = max(1.0, round(sp.y / period));
            let per = sp.y / n;
            let u = (sp.x - per * floor(sp.x / per)) - per * 0.5;
            sa = cov(length(vec2<f32>(u, d)) - sw * 0.5, aa);
        } else {
            sa = cov(abs(d) - sw * 0.5, aa);
            if (dash == 1u) {
                let dl = 3.5 * sw_raw + 4.0;
                let gl = 2.5 * sw_raw + 4.0;
                let n = max(1.0, round(sp.y / (dl + gl)));
                let per = sp.y / n;
                let dl2 = per * dl / (dl + gl);
                let t = sp.x - per * floor(sp.x / per);
                sa = sa * clamp(min(t, dl2 - t) / aa + 0.5, 0.0, 1.0);
            }
        }
        sa = sa * in.stroke.a * thin;
        col = vec4<f32>(in.stroke.rgb * sa, sa) + col * (1.0 - sa);
    }
    return col * opacity;
}
