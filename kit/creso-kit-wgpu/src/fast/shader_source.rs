//! The renderer's shaders as WGSL. The build script parses them, so that a program does not
//! translate them again at every start; the crate itself reads them in its tests only.

/// Shader variant for backends with storage buffer support.
const STORAGE_BUFFER_SHADERS: &str = concat!(
    include_str!("../shaders.wgsl"),
    include_str!("../shaders_storage.wgsl"),
);

/// Shader variant for adapters without storage buffers (some OpenGL ES drivers).
const TEXTURE_SHADERS: &str = concat!(
    include_str!("../shaders.wgsl"),
    include_str!("../shaders_webgl.wgsl"),
);

/// Subpixel text rendering requires dual-source blending, so it gets its own variants.
const SUBPIXEL_STORAGE_BUFFER_SHADERS: &str = concat!(
    "enable dual_source_blending;\n",
    include_str!("../shaders.wgsl"),
    include_str!("../shaders_storage.wgsl"),
    include_str!("../shaders_subpixel.wgsl"),
);

const SUBPIXEL_TEXTURE_SHADERS: &str = concat!(
    "enable dual_source_blending;\n",
    include_str!("../shaders.wgsl"),
    include_str!("../shaders_webgl.wgsl"),
    include_str!("../shaders_subpixel.wgsl"),
);

/// What `fast::vertex_storage_probe` compiles.
const PROBE_SHADER: &str = "
    struct Probe { v: vec4<f32> }
    @group(0) @binding(0) var<storage, read> b_probe: array<Probe>;

    @vertex
    fn vs_probe(@builtin(instance_index) i: u32) -> @builtin(position) vec4<f32> {
        return b_probe[i].v;
    }

    @fragment
    fn fs_probe() -> @location(0) vec4<f32> {
        return vec4<f32>(1.0);
    }
";

/// Every shader module the renderer creates, by name.
///
/// The plain modules leave out what most of a window is drawn without: rounded clips, and
/// gradients, patterns and dashed borders. The driver compiles their pipelines in half the time.
/// They only exist for storage buffers, which every GPU has that Vulkan runs on.
pub(crate) fn modules() -> [(&'static str, String); 7] {
    [
        ("storage", full(STORAGE_BUFFER_SHADERS)),
        ("storage_plain", plain(STORAGE_BUFFER_SHADERS)),
        ("subpixel_storage", full(SUBPIXEL_STORAGE_BUFFER_SHADERS)),
        (
            "subpixel_storage_plain",
            plain(SUBPIXEL_STORAGE_BUFFER_SHADERS),
        ),
        ("texture", full(TEXTURE_SHADERS)),
        ("subpixel_texture", full(SUBPIXEL_TEXTURE_SHADERS)),
        ("probe", PROBE_SHADER.to_owned()),
    ]
}

pub(crate) fn full(source: &str) -> String {
    format!("{}\nconst FAST_PLAIN: bool = false;\n", clipped(source))
}

fn plain(source: &str) -> String {
    format!("{}\nconst FAST_PLAIN: bool = true;\n", clipped(source))
}

/// Extend the unchanged upstream WGSL entry points.
///
/// Opaque rectangles are drawn by upstream's opaque pass, without blending,
/// which can't fade them out at a clip's edge. A scene drawn under a rounded
/// clip has no opaque pass: its globals set `pad`, and its quad pass draws
/// its opaque rectangles too, masked like every other quad.
pub(crate) fn clipped(source: &str) -> String {
    let mut source = source.to_owned();
    let opaque_cull = "if (is_opaque_rectangle(quad)) {";
    assert!(source.contains(opaque_cull), "upstream quad shader changed");
    source = source.replacen(
        opaque_cull,
        "if (is_opaque_rectangle(quad) && globals.pad == 0u) {",
        1,
    );
    let dashes = "if (quad.border_style == 1) {";
    assert!(source.contains(dashes), "upstream quad shader changed");
    source = source.replacen(dashes, "if (quad.border_style == 1 && !FAST_PLAIN) {", 1);
    let fills = "if (prepared.tag == 0u) {";
    assert!(source.contains(fills), "upstream background shader changed");
    source = source.replacen(fills, "if (prepared.tag == 0u || FAST_PLAIN) {", 1);
    for name in [
        "fs_quad",
        "fs_shadow",
        "fs_path_tile",
        "fs_underline",
        "fs_mono_sprite",
        "fs_poly_sprite",
        "fs_surface",
        "fs_subpixel_sprite",
    ] {
        let Some(start) = source.find(&format!("fn {name}(")) else {
            continue;
        };
        let body_start = start + source[start..].find('{').expect("fragment body");
        let mut depth = 1;
        let mut body_end = body_start + 1;
        for (offset, ch) in source[body_start + 1..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                body_end = body_start + 1 + offset;
                break;
            }
        }
        let helper = if name == "fs_subpixel_sprite" {
            "fast_clip_subpixel"
        } else {
            "fast_clip_color"
        };
        let premultiplied = "globals.premultiplied_alpha != 0u";
        let mut remaining = &source[body_start + 1..body_end];
        let mut body = String::new();
        while let Some(start) = remaining.find("return ") {
            let end = start + remaining[start..].find(';').expect("fragment return");
            body.push_str(&remaining[..start]);
            let expression = &remaining[start + 7..end];
            if name == "fs_subpixel_sprite" {
                body.push_str(&format!(
                    "return {helper}({expression}, input.position.xy);"
                ));
            } else {
                body.push_str(&format!(
                    "return {helper}({expression}, input.position.xy, {premultiplied});"
                ));
            }
            remaining = &remaining[end + 1..];
        }
        body.push_str(remaining);
        source.replace_range(body_start + 1..body_end, &body);
    }
    source.push_str(
        r#"
// The data texture holds the bits of the clips' floats (`DATA_FORMAT`).
@group(3) @binding(0) var fast_clip_texture: texture_2d<u32>;
@group(3) @binding(1) var<uniform> fast_clip_flags: vec4<u32>;

fn fast_clip_texel(index: u32) -> vec4<f32> {
    let width = textureDimensions(fast_clip_texture).x;
    return bitcast<vec4<f32>>(textureLoad(fast_clip_texture, vec2<i32>(i32(index % width), i32(index / width)), 0));
}
fn fast_clip_corner(inward: vec2<f32>, radius: vec2<f32>, distance: f32) -> f32 {
    if (radius.x > 0.0 && radius.y > 0.0 && inward.x < radius.x && inward.y < radius.y) {
        let q = (inward - radius) / radius;
        let length_q = length(q);
        let gradient = length(q / radius) / max(length_q, 0.000001);
        return max(distance, (length_q - 1.0) / max(gradient, 0.000001));
    }
    return distance;
}
fn fast_clip_shape(position: vec2<f32>, index: u32) -> f32 {
    let bounds = fast_clip_texel(index * 3u);
    let horizontal = fast_clip_texel(index * 3u + 1u);
    let vertical = fast_clip_texel(index * 3u + 2u);
    let extent = bounds.zw - bounds.xy;
    if (extent.x <= 0.0 || extent.y <= 0.0) { return 0.0; }
    let local = position - bounds.xy;
    var distance = max(max(-local.x, -local.y), max(local.x - extent.x, local.y - extent.y));
    distance = fast_clip_corner(vec2<f32>(local.x, local.y), vec2<f32>(horizontal.x, vertical.x), distance);
    distance = fast_clip_corner(vec2<f32>(extent.x - local.x, local.y), vec2<f32>(horizontal.y, vertical.y), distance);
    distance = fast_clip_corner(vec2<f32>(extent.x - local.x, extent.y - local.y), vec2<f32>(horizontal.z, vertical.z), distance);
    distance = fast_clip_corner(vec2<f32>(local.x, extent.y - local.y), vec2<f32>(horizontal.w, vertical.w), distance);
    return clamp(0.5 - distance, 0.0, 1.0);
}
fn fast_clip_coverage(position: vec2<f32>) -> f32 {
    if (FAST_PLAIN) { return 1.0; }
    var coverage = 1.0;
    for (var index = 0u; index < fast_clip_flags.x; index++) {
        coverage = min(coverage, fast_clip_shape(position, index + fast_clip_flags.y));
    }
    return coverage;
}

fn fast_clip_color(color: vec4<f32>, position: vec2<f32>, premultiplied: bool) -> vec4<f32> {
    let coverage = fast_clip_coverage(position);
    return vec4<f32>(color.rgb * select(1.0, coverage, premultiplied), color.a * coverage);
}
"#,
    );
    if source.contains("fn fs_subpixel_sprite(") {
        source.push_str(r#"
fn fast_clip_subpixel(color: SubpixelSpriteFragmentOutput, position: vec2<f32>) -> SubpixelSpriteFragmentOutput {
    var out = color;
    out.alpha *= fast_clip_coverage(position);
    return out;
}
"#);
    }
    source
}
