use std::{
    fs::{self, File},
    path::Path,
    sync::Arc,
};

use anyhow::{Context as _, Result, anyhow, bail};
use bevy_math::IRect;
use clap::Parser as _;
use glam::{IVec2, UVec2};
use image::{GenericImageView as _, Rgba, RgbaImage};
use lapiz_abr_bridge::AbrBridgePlugin;
use lapiz_assets::{
    AssetAppExt as _, AssetsPlugin,
    asset::{Asset as _, UntypedAssetId},
    index_db::UntypedAssetFilter,
    loader::AssetSerializer as _,
    store::AssetRegistry,
};
use lapiz_brush::{
    asset::{BrushPreset, BrushPresetSerializer},
    instance::BrushPresetInstance,
    render::stroke_preview::{predefined_curve_samples, render_stroke_on_target_with},
};
use lapiz_effect::{EffectPlugin, shader_graph::ShaderGraphPlugin};
use lapiz_image::{
    ImagePlugin,
    texel::TexelType,
    tile::{DynamicLayerStorage, GpuLayerInfo, GpuTileInfo, GpuTileStorage},
};
use lapiz_photoshop_brush_engine::{
    asset::PhotoshopBrushSerializer, parameter::PhotoshopBrushPreset,
};
use lapiz_render::{RenderPlugin, render_context::RenderContextAppExt as _};
use lapiz_runtime::{Runtime, plugin::Plugin, renderer::global_render_context};
use wgpu::{
    Device, Extent3d, Origin3d, Queue, TexelCopyTextureInfo, TextureAspect, TextureDescriptor,
    TextureDimension, TextureUsages, util::DeviceExt as _,
};

use crate::cli::{
    BrushSpec, Cli, DEFAULT_BACKGROUND_COLOR, DEFAULT_CANVAS_HEIGHT, DEFAULT_CANVAS_WIDTH,
    normalize_relative_path, parse_canvas_resources, parse_curve,
};

mod cli;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("warn,lapiz_headless_painter=info")
        .init();

    let cli = Cli::parse();
    smol::block_on(run(cli))
}

async fn run(cli: Cli) -> Result<()> {
    let (canvas_size, background) = load_canvas_background(&cli)?;
    if canvas_size == UVec2::ZERO {
        bail!(
            "Canvas dimensions must be non-zero, got {}x{}",
            canvas_size.x,
            canvas_size.y
        );
    }

    let canvas_resources = parse_canvas_resources(cli.canvas_resource.as_deref())?;
    let samples = match parse_curve(cli.curve.as_deref())? {
        Some(samples) => samples,
        None => predefined_curve_samples(canvas_size.x, canvas_size.y).to_vec(),
    };

    let assets_dir = cli
        .assets_dir
        .unwrap_or_else(|| lapiz_dirs::assets_dir().to_path_buf());
    let runtime = build_headless_runtime(&assets_dir);
    let globals = runtime.globals();
    let assets = globals.assets();
    let device = globals.render_device();
    let queue = globals.render_queue();

    let (preset, asset_id) = load_brush(&cli.brush, assets)?;
    let (maybe_instance, errors) = BrushPresetInstance::new(&preset, asset_id, assets.clone());
    if !errors.is_empty() {
        log::warn!(
            "Brush preset '{}' deserialized with warnings/errors: {:?}",
            preset.metadata.name,
            errors
        );
    }
    let instance = maybe_instance.ok_or_else(|| {
        anyhow!(
            "Failed to create brush preset instance '{}'",
            preset.metadata.name
        )
    })?;

    let mut target_layer = DynamicLayerStorage::new(
        device.clone(),
        queue.clone(),
        GpuLayerInfo {
            texel_type: TexelType::RGBA8,
        },
    );
    if let Some(bg) = &background {
        upload_rgba_image_to_layer(device, queue, &mut target_layer, bg);
    }

    let result = render_stroke_on_target_with(
        &instance,
        &samples,
        device,
        queue,
        &canvas_resources,
        target_layer,
    )
    .await?;

    let canvas_rect = IRect::from_corners(IVec2::ZERO, canvas_size.as_ivec2());
    let tile_size = GpuTileStorage::TILE_SIZE as i32;
    let tiles_to_readback = result
        .iter_tile_indices()
        .filter(|coord| *coord != GpuTileInfo::NULL.index)
        .filter(|coord| {
            if !cli.clamp_to_canvas {
                return true;
            }
            let origin = *coord * tile_size;
            let rect = IRect::from_corners(origin, origin + IVec2::splat(tile_size));
            !rect.intersect(canvas_rect).is_empty()
        })
        .collect::<Vec<_>>();

    let tile_map = result.readback(device, queue, tiles_to_readback).await?;
    let tiles = tile_map.into_iter().collect::<Vec<_>>();
    let output_img = compose_output_image(
        canvas_size,
        background.as_ref(),
        &tiles,
        cli.clamp_to_canvas,
    );

    if let Some(parent) = cli.output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create output directory '{}'", parent.display()))?;
    }

    output_img.save(&cli.output_path).with_context(|| {
        format!(
            "Failed to save output image '{}'",
            cli.output_path.display()
        )
    })?;

    Ok(())
}

fn build_headless_runtime(assets_dir: &Path) -> Runtime {
    let mut runtime = Runtime::default();
    runtime.add_global_instance(global_render_context());

    let plugins: Vec<Box<dyn Plugin>> = vec![
        Box::new(AssetsPlugin::new(assets_dir)),
        Box::new(AbrBridgePlugin),
        Box::new(RenderPlugin),
        Box::new(ShaderGraphPlugin),
        Box::new(EffectPlugin),
        Box::new(ImagePlugin),
    ];

    for plugin in &plugins {
        plugin.build(&mut runtime);
    }

    runtime
        .globals_mut()
        .add_asset_serializer::<BrushPresetSerializer>();
    runtime
        .globals_mut()
        .add_asset_serializer::<PhotoshopBrushSerializer>();

    for plugin in plugins {
        plugin.finish(&mut runtime);
    }

    runtime
}

fn load_canvas_background(cli: &Cli) -> Result<(UVec2, Option<RgbaImage>)> {
    if let Some(path) = &cli.background_image {
        let img = image::open(path)
            .with_context(|| format!("Failed to open background image '{}'", path.display()))?
            .to_rgba8();
        let size = UVec2::new(img.width(), img.height());
        return Ok((size, Some(img)));
    }

    let width = cli.canvas_width.unwrap_or(DEFAULT_CANVAS_WIDTH);
    let height = cli.canvas_height.unwrap_or(DEFAULT_CANVAS_HEIGHT);
    let color = cli
        .background_color
        .map_or(DEFAULT_BACKGROUND_COLOR, |c| c.0);

    let bg = (color != [0, 0, 0, 0]).then(|| RgbaImage::from_pixel(width, height, Rgba(color)));
    Ok((UVec2::new(width, height), bg))
}

fn load_brush(
    spec: &BrushSpec,
    assets: &AssetRegistry,
) -> Result<(Arc<BrushPreset>, Option<UntypedAssetId>)> {
    match spec {
        BrushSpec::File(path) => {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            let mut file = File::open(path)
                .with_context(|| format!("Failed to open brush file '{}'", path.display()))?;

            if ext == BrushPresetSerializer::file_extension() {
                let preset = BrushPresetSerializer.read(path, &mut file)?;
                Ok((Arc::new(preset), None))
            } else if ext == PhotoshopBrushSerializer::file_extension() {
                let ps_brush = PhotoshopBrushSerializer.read(path, &mut file)?;
                let preset = ps_brush.compile()?;
                Ok((Arc::new(preset), None))
            } else {
                bail!(
                    "Unsupported brush file extension '.{ext}' for '{}' (expected '.{}' or '.{}')",
                    path.display(),
                    BrushPresetSerializer::file_extension(),
                    PhotoshopBrushSerializer::file_extension()
                );
            }
        }
        BrushSpec::AssetId(asset_id) => {
            let metadata = assets
                .index_db()
                .get_asset(asset_id)
                .with_context(|| format!("Brush asset '{asset_id}' not found in asset registry"))?;
            load_brush_from_asset_metadata(metadata.asset_id, &metadata.ty, assets)
        }
        BrushSpec::BundlePath {
            bundle_id,
            relative_path,
        } => {
            let candidates = assets.index_db().get_assets(UntypedAssetFilter {
                bundle: Some(*bundle_id),
                ..Default::default()
            })?;

            let matched = candidates
                .into_iter()
                .find(|meta| normalize_relative_path(&meta.relative_path) == *relative_path)
                .ok_or_else(|| {
                    anyhow!("Brush asset '{relative_path}' not found in bundle '{bundle_id}'")
                })?;

            load_brush_from_asset_metadata(matched.asset_id, &matched.ty, assets)
        }
    }
}

fn load_brush_from_asset_metadata(
    asset_id: UntypedAssetId,
    asset_ty: &str,
    assets: &AssetRegistry,
) -> Result<(Arc<BrushPreset>, Option<UntypedAssetId>)> {
    if asset_ty == BrushPreset::TYPE_NAME {
        let preset = assets.handle(asset_id.into_typed::<BrushPreset>())?.get()?;
        Ok((preset, Some(asset_id)))
    } else if asset_ty == PhotoshopBrushPreset::TYPE_NAME {
        let ps_brush = assets
            .handle(asset_id.into_typed::<PhotoshopBrushPreset>())?
            .get()?;
        let preset = ps_brush.compile()?;
        Ok((Arc::new(preset), Some(asset_id)))
    } else {
        bail!(
            "Asset '{asset_id}' has unsupported type '{asset_ty}' (expected '{}' or '{}')",
            BrushPreset::TYPE_NAME,
            PhotoshopBrushPreset::TYPE_NAME
        );
    }
}

fn upload_rgba_image_to_layer(
    device: &Device,
    queue: &Queue,
    layer: &mut DynamicLayerStorage,
    img: &RgbaImage,
) {
    let width = img.width();
    let height = img.height();
    let n_tiles = GpuTileStorage::calc_tile_count(UVec2::new(width, height));
    let tiles = (0..n_tiles.y)
        .flat_map(|y| (0..n_tiles.x).map(move |x| IVec2::new(x as i32, y as i32)))
        .collect::<Vec<_>>();

    layer.allocate_tiles_batch(&tiles);

    let mut encoder = device.create_command_encoder(&Default::default());
    for tile_index in tiles {
        let tile = layer.get_tile(tile_index).unwrap();
        let tile_layer = layer.get_tile_layer(tile_index).unwrap();
        let origin = tile_index.as_uvec2() * GpuTileStorage::TILE_SIZE;
        let sub_width = GpuTileStorage::TILE_SIZE.min(width - origin.x);
        let sub_height = GpuTileStorage::TILE_SIZE.min(height - origin.y);

        let sub_img = img
            .view(origin.x, origin.y, sub_width, sub_height)
            .to_image();
        let temp_texture = device.create_texture_with_data(
            queue,
            &TextureDescriptor {
                label: Some("headless painter background tile"),
                size: Extent3d {
                    width: sub_width,
                    height: sub_height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TexelType::RGBA8.wgpu_format(),
                usage: TextureUsages::COPY_SRC | TextureUsages::COPY_DST,
                view_formats: &[],
            },
            Default::default(),
            sub_img.as_raw(),
        );

        encoder.copy_texture_to_texture(
            temp_texture.as_image_copy(),
            TexelCopyTextureInfo {
                texture: tile.texture(),
                mip_level: 0,
                origin: Origin3d {
                    x: 0,
                    y: 0,
                    z: tile_layer,
                },
                aspect: TextureAspect::All,
            },
            Extent3d {
                width: sub_width,
                height: sub_height,
                depth_or_array_layers: 1,
            },
        );
    }

    queue.submit([encoder.finish()]);
}

fn compose_output_image(
    canvas_size: UVec2,
    background: Option<&RgbaImage>,
    result_tiles: &[(IVec2, Vec<u8>)],
    clamp_to_canvas: bool,
) -> RgbaImage {
    let canvas_rect = IRect::from_corners(IVec2::ZERO, canvas_size.as_ivec2());
    let output_rect = if clamp_to_canvas {
        canvas_rect
    } else if let Some(stroke_bounds) = compute_non_empty_bounds(result_tiles) {
        IRect {
            min: canvas_rect.min.min(stroke_bounds.min),
            max: canvas_rect.max.max(stroke_bounds.max),
        }
    } else {
        canvas_rect
    };

    let out_width = output_rect.width() as usize;
    let out_height = output_rect.height() as usize;
    let mut output = RgbaImage::new(out_width as u32, out_height as u32);

    if let Some(bg) = background {
        let copy_rect = canvas_rect.intersect(output_rect);
        if !copy_rect.is_empty() {
            let bg_width = bg.width() as usize;
            let bg_raw = bg.as_raw();
            let out_raw = &mut *output;
            let copy_width = copy_rect.width() as usize;

            for y in copy_rect.min.y..copy_rect.max.y {
                let src_row = y as usize;
                let dst_row = (y - output_rect.min.y) as usize;
                let src_x = copy_rect.min.x as usize;
                let dst_x = (copy_rect.min.x - output_rect.min.x) as usize;

                let src_offset = (src_row * bg_width + src_x) * 4;
                let dst_offset = (dst_row * out_width + dst_x) * 4;
                out_raw[dst_offset..dst_offset + copy_width * 4]
                    .copy_from_slice(&bg_raw[src_offset..src_offset + copy_width * 4]);
            }
        }
    }

    let tile_size = GpuTileStorage::TILE_SIZE as i32;
    let tile_stride = GpuTileStorage::TILE_SIZE as usize * 4;
    let out_raw = &mut *output;

    for (tile_coord, tile_bytes) in result_tiles {
        if *tile_coord == GpuTileInfo::NULL.index {
            continue;
        }

        let tile_origin = *tile_coord * tile_size;
        let tile_rect = IRect::from_corners(tile_origin, tile_origin + IVec2::splat(tile_size));
        let copy_rect = tile_rect.intersect(output_rect);
        if copy_rect.is_empty() {
            continue;
        }

        let copy_width = copy_rect.width() as usize;
        for y in copy_rect.min.y..copy_rect.max.y {
            let src_y = (y - tile_origin.y) as usize;
            let src_x = (copy_rect.min.x - tile_origin.x) as usize;
            let dst_y = (y - output_rect.min.y) as usize;
            let dst_x = (copy_rect.min.x - output_rect.min.x) as usize;

            let src_offset = src_y * tile_stride + src_x * 4;
            let dst_offset = (dst_y * out_width + dst_x) * 4;
            out_raw[dst_offset..dst_offset + copy_width * 4]
                .copy_from_slice(&tile_bytes[src_offset..src_offset + copy_width * 4]);
        }
    }

    output
}

fn compute_non_empty_bounds(result_tiles: &[(IVec2, Vec<u8>)]) -> Option<IRect> {
    let tile_size = GpuTileStorage::TILE_SIZE as usize;
    let mut min = IVec2::splat(i32::MAX);
    let mut max = IVec2::splat(i32::MIN);
    let mut found = false;

    for (tile_coord, tile_bytes) in result_tiles {
        if *tile_coord == GpuTileInfo::NULL.index {
            continue;
        }

        let origin = *tile_coord * tile_size as i32;
        for ly in 0..tile_size {
            let row_offset = ly * tile_size * 4;
            for lx in 0..tile_size {
                if tile_bytes[row_offset + lx * 4 + 3] > 0 {
                    let pos = origin + IVec2::new(lx as i32, ly as i32);
                    min = min.min(pos);
                    max = max.max(pos + IVec2::ONE);
                    found = true;
                }
            }
        }
    }

    found.then_some(IRect { min, max })
}

#[cfg(test)]
mod tests {
    use glam::{IVec2, UVec2};
    use image::{Rgba, RgbaImage};
    use lapiz_image::tile::GpuTileStorage;

    use super::compose_output_image;

    fn make_tile_with_pixel(lx: usize, ly: usize, rgba: [u8; 4]) -> Vec<u8> {
        let tile_size = GpuTileStorage::TILE_SIZE as usize;
        let mut bytes = vec![0u8; tile_size * tile_size * 4];
        let offset = (ly * tile_size + lx) * 4;
        bytes[offset..offset + 4].copy_from_slice(&rgba);
        bytes
    }

    #[test]
    fn compose_clamps_to_canvas_when_enabled() {
        let bg = RgbaImage::from_pixel(10, 10, Rgba([10, 20, 30, 255]));
        let neg_tile = (
            IVec2::new(-1, -1),
            make_tile_with_pixel(250, 250, [255, 0, 0, 255]),
        );

        let out = compose_output_image(UVec2::new(10, 10), Some(&bg), &[neg_tile], true);
        assert_eq!(out.dimensions(), (10, 10));
        assert_eq!(*out.get_pixel(0, 0), Rgba([10, 20, 30, 255]));
    }

    #[test]
    fn compose_expands_to_union_bounds_when_unclamped() {
        let bg = RgbaImage::from_pixel(10, 10, Rgba([10, 20, 30, 255]));
        // Pixel at (-2, -3) in tile (-1, -1): local (254, 253)
        let neg_tile = (
            IVec2::new(-1, -1),
            make_tile_with_pixel(254, 253, [255, 0, 0, 255]),
        );

        let out = compose_output_image(UVec2::new(10, 10), Some(&bg), &[neg_tile], false);
        // Union of [0..10, 0..10) and [-2..-1, -3..-2) is [-2..10, -3..10) => 12x13
        assert_eq!(out.dimensions(), (12, 13));
        // (-2, -3) maps to (0, 0)
        assert_eq!(*out.get_pixel(0, 0), Rgba([255, 0, 0, 255]));
        // Canvas origin (0, 0) maps to (2, 3)
        assert_eq!(*out.get_pixel(2, 3), Rgba([10, 20, 30, 255]));
    }
}
