import image::image_tiling::{TILE_SIZE, TileInfo};
import render::fullscreen_vertex::FullscreenVertexOutput;

struct PreviewUniform {
    bounds_origin_phys: vec2f,
    offset: vec2f,
    image_size: vec2u,
    zoom: f32,
    scale_factor: f32,
}

@group(0) @binding(0) var tiles: texture_2d_array<u32>;
@group(0) @binding(1) var<storage, read> tile_info: array<TileInfo>;
@group(0) @binding(2) var<uniform> preview: PreviewUniform;

const BACKGROUND_COLOR: vec4f = vec4f(0.22, 0.22, 0.22, 1.0);

fn checkerboard_pattern(pos: vec2u) -> vec4f {
    let checker_size = 8u;
    let checker_pos = pos / checker_size;
    let is_dark = (checker_pos.x + checker_pos.y) % 2u == 0u;
    return mix(vec4f(0.6, 0.6, 0.6, 1.0), vec4f(0.4, 0.4, 0.4, 1.0), f32(is_dark));
}

fn convert_pixel_to_tile_index(pixel: vec2i) -> vec3u {
    for (var i = 0u; i < arrayLength(&tile_info); i = i + 1u) {
        let info = tile_info[i];
        if pixel.x >= info.origin.x && pixel.x < info.origin.x + i32(TILE_SIZE) &&
            pixel.y >= info.origin.y && pixel.y < info.origin.y + i32(TILE_SIZE) {
            return vec3u(vec2u(pixel - info.origin), i);
        }
    }
    return vec3u(0u, 0u, 0xffffffffu);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4f {
    let widget_pos = (in.position.xy - preview.bounds_origin_phys) / preview.scale_factor;
    let canvas_pos = (widget_pos - preview.offset) / preview.zoom;

    var color = BACKGROUND_COLOR;

    if all(canvas_pos >= vec2f(0.0)) && all(canvas_pos < vec2f(preview.image_size)) {
        let pixel = vec2i(floor(canvas_pos));
        let tile_index = convert_pixel_to_tile_index(pixel);
        var img = vec4f(0.0);
        if tile_index.z != 0xffffffffu {
            img = image::texture_unpack::unpack_rgba8_texel(
                textureLoad(tiles, tile_index.xy, tile_index.z, 0),
            );
        }
        let checkerboard = checkerboard_pattern(vec2u(pixel));
        color = mix(checkerboard, vec4f(img.rgb, 1.0), img.a);
    }

    return color;
}
