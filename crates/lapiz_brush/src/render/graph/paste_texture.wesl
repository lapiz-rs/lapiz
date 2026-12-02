fn paste_texture_clamp(
    texture: texture_2d<u32>,
    pixel: vec2f,
    offset: vec2f,
    rotation: f32,
    scale: vec2f,
) -> vec4f {
    if scale.x == 0.0 || scale.y == 0.0 {
        return vec4f(0.0);
    }
    let tex_size = vec2f(textureDimensions(texture));
    let inv = render::math::scale_rotate_transform_anchored_inv(scale, rotation, offset, tex_size * 0.5);
    let tex_px = (inv * vec3f(pixel, 1.0)).xy;
    if any(tex_px < vec2f(0.0)) || any(tex_px >= tex_size) {
        return vec4f(0.0);
    }
    return image::texture_unpack::unpack_rgba8_texel(textureLoad(texture, vec2i(floor(tex_px)), 0));
}

fn paste_texture_wrap(
    texture: texture_2d<u32>,
    pixel: vec2f,
    offset: vec2f,
    rotation: f32,
    scale: vec2f,
) -> vec4f {
    if scale.x == 0.0 || scale.y == 0.0 {
        return vec4f(0.0);
    }
    let tex_dims = textureDimensions(texture);
    if tex_dims.x == 0u || tex_dims.y == 0u {
        return vec4f(0.0);
    }
    let tex_size_f = vec2f(tex_dims);
    let inv = render::math::scale_rotate_transform_anchored_inv(scale, rotation, offset, tex_size_f * 0.5);
    let tex_px = (inv * vec3f(pixel, 1.0)).xy;
    let tex_size = vec2i(tex_dims);
    let wrapped = ((vec2i(floor(tex_px)) % tex_size) + tex_size) % tex_size;
    return image::texture_unpack::unpack_rgba8_texel(textureLoad(texture, wrapped, 0));
}
