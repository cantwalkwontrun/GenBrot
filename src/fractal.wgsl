struct Config {
    shape: vec4<u32>, // width, height, samples per axis, iterations
    space: vec4<f32>, // centre real, centre imaginary, vertical span, squared escape radius
    lens: vec4<f32>,
    chunk: vec4<u32>, // local start sample, number of samples, first image row, X correction bits
    params: array<vec4<f32>, 64>,
}
@group(0) @binding(0) var<uniform> cfg: Config;
@group(0) @binding(1) var<storage, read_write> values: array<f32>;

fn cmul(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(a.x*b.x - a.y*b.y, a.x*b.y + a.y*b.x);
}
fn cdiv(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let scale = max(abs(b.x), abs(b.y));
    let unit = b / scale;
    return cmul(a / scale, unit * vec2<f32>(1.0, -1.0)) / dot(unit, unit);
}
fn cipow(a: vec2<f32>, power: i32) -> vec2<f32> {
    var exponent = u32(abs(power));
    var base = a;
    // Avoid overflowing a positive intermediate before taking its reciprocal.
    if (power < 0i) { base = cdiv(vec2<f32>(1.0,0.0), a); }
    var result = vec2<f32>(1.0, 0.0);
    while (exponent != 0u) {
        if ((exponent & 1u) != 0u) { result = cmul(result, base); }
        exponent = exponent >> 1u;
        if (exponent != 0u) { base = cmul(base, base); }
    }
    return result;
}
fn phase(a: vec2<f32>) -> f32 {
    if (all(a == vec2<f32>(0.0))) { return 0.0; }
    return atan2(a.y, a.x);
}
fn cexp(a: vec2<f32>) -> vec2<f32> {
    return exp(a.x) * vec2<f32>(cos(a.y), sin(a.y));
}
fn magnitude(a: vec2<f32>) -> f32 {
    let scale = max(abs(a.x), abs(a.y));
    if (scale == 0.0) { return 0.0; }
    return scale * length(a / scale);
}
fn clog(a: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(log(magnitude(a)), phase(a));
}
fn cpow(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    if (b.y == 0.0) {
        if (b.x == 2.0) { return cmul(a, a); }
        if (b.x == 3.0) { return cmul(cmul(a, a), a); }
        if (abs(b.x) <= 32.0 && b.x == trunc(b.x)) { return cipow(a, i32(b.x)); }
        if (all(a == vec2<f32>(0.0)) && b.x > 0.0) { return vec2<f32>(0.0); }
    }
    return cexp(cmul(b, clog(a)));
}
fn csin(a: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(sin(a.x)*cosh(a.y), cos(a.x)*sinh(a.y));
}
fn ccos(a: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(cos(a.x)*cosh(a.y), -sin(a.x)*sinh(a.y));
}

fn escaped(c: vec2<f32>) -> f32 {
    if (NATIVE) {
        let from_cusp = c.x - 0.25;
        let q = from_cusp*from_cusp + c.y*c.y;
        let from_bulb = vec2<f32>(c.x+1.0, c.y);
        if (q*(q+from_cusp) <= 0.25*c.y*c.y || dot(from_bulb, from_bulb) <= 0.0625) {
            return -1.0;
        }
    }
    var prior = vec2<f32>(0.0);
    var z = initial(c, prior, prior, 0u);
    var r2 = dot(z,z);
    if (!(r2 <= cfg.space.w)) { return 0.0; }
    for (var step = 0u; step < cfg.shape.w; step++) {
        let next_z = next_value(c, z, prior, step);
        prior = z;
        z = next_z;
        let next_r2 = dot(z,z);
        if (!(next_r2 <= cfg.space.w)) {
            if (!(next_r2 <= 3.402823e38)) { return f32(step+1u); }
            if (NATIVE) { return max(0.0, f32(step+1u) + 1.0 - log2(log(sqrt(next_r2)))); }
            return f32(step) + (cfg.space.w - r2)/(next_r2-r2);
        }
        r2 = next_r2;
    }
    return -1.0;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= cfg.chunk.y) { return; }
    let id = cfg.chunk.x + gid.x;
    let axis = cfg.shape.z;
    let count = axis * axis;
    let pixel = id / count;
    let sub = id % count;
    let x = f32(pixel % cfg.shape.x) + (f32(sub % axis) + 0.5)/f32(axis);
    let y = f32(cfg.chunk.z + pixel / cfg.shape.x) + (f32(sub / axis) + 0.5)/f32(axis);
    let width = f32(cfg.shape.x);
    let height = f32(cfg.shape.y);
    let step = cfg.space.z / height;
    let offset = vec2<f32>((x - width*0.5)*bitcast<f32>(cfg.chunk.w), height*0.5 - y)*step;
    let c = cfg.space.xy + vec2<f32>(dot(cfg.lens.xy, offset), dot(cfg.lens.zw, offset));
    values[gid.x] = escaped(c);
}
