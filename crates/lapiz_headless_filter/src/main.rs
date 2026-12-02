use std::{
    fs::{self, File},
    path::Path,
    sync::Arc,
};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use bevy_math::IRect;
use clap::Parser as _;
use glam::{IVec2, UVec2};
use image::{GenericImageView as _, RgbaImage};
use lapiz_assets::{
    AssetAppExt as _, AssetsPlugin,
    asset::{Asset as _, UntypedAssetId},
    index_db::UntypedAssetFilter,
    loader::AssetSerializer as _,
    store::AssetRegistry,
};
use lapiz_effect::{EffectPlugin, shader_graph::ShaderGraphPlugin};
use lapiz_filter::{
    asset::{FilterPreset, FilterPresetSerializer},
    instance::FilterInstance,
    render::{FilterLayer, FilterRenderer, graph::filter_graph_resources},
};
use lapiz_image::{
    ImagePlugin,
    layer::LayerId,
    texel::TexelType,
    tile::{DynamicLayerStorage, GpuLayerInfo, GpuTileInfo, GpuTileStorage},
};
use lapiz_render::{RenderPlugin, render_context::RenderContextAppExt as _};
use lapiz_runtime::{Runtime, plugin::Plugin, renderer::global_render_context};
use wgpu::{
    Device, Extent3d, Origin3d, Queue, TexelCopyTextureInfo, TextureAspect, TextureDescriptor,
    TextureDimension, TextureUsages, util::DeviceExt as _,
};

use crate::cli::{Cli, FilterSpec, normalize_relative_path};

mod cli;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("warn,lapiz_headless_filter=info")
        .init();

    let cli = Cli::parse();
    smol::block_on(run(cli))
}

async fn run(cli: Cli) -> Result<()> {
    let input_img = image::open(&cli.background_image)
        .with_context(|| {
            format!(
                "Failed to open background image '{}'",
                cli.background_image.display()
            )
        })?
        .to_rgba8();
    let image_size = UVec2::new(input_img.width(), input_img.height());
    ensure!(
        image_size.x > 0 && image_size.y > 0,
        "Background image dimensions must be non-zero"
    );

    let assets_dir = cli
        .assets_dir
        .unwrap_or_else(|| lapiz_dirs::assets_dir().to_path_buf());
    let runtime = build_headless_runtime(&assets_dir);
    let globals = runtime.globals();
    let assets = globals.assets();
    let device = globals.render_device();
    let queue = globals.render_queue();

    let preset = load_filter(&cli.filter, assets)?;
    let (maybe_instance, errors) =
        FilterInstance::new(&preset, filter_graph_resources(assets.clone()));
    if !errors.is_empty() {
        log::warn!(
            "Filter preset '{}' deserialized with warnings/errors: {:?}",
            preset.metadata.name,
            errors
        );
    }
    let mut instance = maybe_instance.ok_or_else(|| {
        anyhow!(
            "Failed to create filter instance '{}'",
            preset.metadata.name
        )
    })?;
    instance.resync_parameters();

    let mut input_layer = DynamicLayerStorage::new(
        device.clone(),
        queue.clone(),
        GpuLayerInfo {
            texel_type: TexelType::RGBA8,
        },
    );
    upload_rgba_image_to_layer(device, queue, &mut input_layer, &input_img);

    let image_rect = IRect::from_corners(IVec2::ZERO, image_size.as_ivec2());
    let layer_id = LayerId::random();
    let renderer = FilterRenderer::from_context(&instance, device.clone(), queue.clone())?;
    let mut results = renderer.run_layers(
        vec![FilterLayer {
            id: layer_id,
            storage: input_layer,
            bounds: image_rect,
        }],
        instance.parameters().clone(),
    )?;
    let result = results
        .remove(&layer_id)
        .context("Filter renderer did not produce output for the target layer")?;

    let tile_size = GpuTileStorage::TILE_SIZE as i32;
    let tiles_to_readback = result
        .iter_tile_indices()
        .filter(|coord| *coord != GpuTileInfo::NULL.index)
        .filter(|coord| {
            if !cli.preserve_image_size {
                return true;
            }
            let origin = *coord * tile_size;
            let rect = IRect::from_corners(origin, origin + IVec2::splat(tile_size));
            !rect.intersect(image_rect).is_empty()
        })
        .collect::<Vec<_>>();

    let tile_map = result.readback(device, queue, tiles_to_readback).await?;
    let tiles = tile_map.into_iter().collect::<Vec<_>>();
    let output_img = compose_filter_output(image_size, &tiles, cli.preserve_image_size);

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
        .add_asset_serializer::<FilterPresetSerializer>();

    for plugin in plugins {
        plugin.finish(&mut runtime);
    }

    runtime
}

fn load_filter(spec: &FilterSpec, assets: &AssetRegistry) -> Result<Arc<FilterPreset>> {
    match spec {
        FilterSpec::File(path) => {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if ext != FilterPresetSerializer::file_extension() {
                bail!(
                    "Unsupported filter file extension '.{ext}' for '{}' (expected '.{}')",
                    path.display(),
                    FilterPresetSerializer::file_extension()
                );
            }

            let mut file = File::open(path)
                .with_context(|| format!("Failed to open filter file '{}'", path.display()))?;
            let preset = FilterPresetSerializer.read(path, &mut file)?;
            Ok(Arc::new(preset))
        }
        FilterSpec::AssetId(asset_id) => {
            let metadata = assets.index_db().get_asset(asset_id).with_context(|| {
                format!("Filter asset '{asset_id}' not found in asset registry")
            })?;
            load_filter_from_asset_metadata(metadata.asset_id, &metadata.ty, assets)
        }
        FilterSpec::BundlePath {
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
                    anyhow!("Filter asset '{relative_path}' not found in bundle '{bundle_id}'")
                })?;

            load_filter_from_asset_metadata(matched.asset_id, &matched.ty, assets)
        }
    }
}

fn load_filter_from_asset_metadata(
    asset_id: UntypedAssetId,
    asset_ty: &str,
    assets: &AssetRegistry,
) -> Result<Arc<FilterPreset>> {
    if asset_ty != FilterPreset::TYPE_NAME {
        bail!(
            "Asset '{asset_id}' has unsupported type '{asset_ty}' (expected '{}')",
            FilterPreset::TYPE_NAME
        );
    }

    assets.handle(asset_id.into_typed::<FilterPreset>())?.get()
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
                label: Some("headless filter input tile"),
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

fn compose_filter_output(
    image_size: UVec2,
    result_tiles: &[(IVec2, Vec<u8>)],
    preserve_image_size: bool,
) -> RgbaImage {
    let image_rect = IRect::from_corners(IVec2::ZERO, image_size.as_ivec2());
    let output_rect = if preserve_image_size {
        image_rect
    } else {
        compute_non_empty_bounds(result_tiles).unwrap_or(image_rect)
    };

    let out_width = output_rect.width() as usize;
    let out_height = output_rect.height() as usize;
    let mut output = RgbaImage::new(out_width as u32, out_height as u32);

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
    use image::Rgba;
    use lapiz_image::tile::GpuTileStorage;

    use super::compose_filter_output;

    fn make_tile_with_pixels(pixels: &[(usize, usize, [u8; 4])]) -> Vec<u8> {
        let tile_size = GpuTileStorage::TILE_SIZE as usize;
        let mut bytes = vec![0u8; tile_size * tile_size * 4];
        for &(lx, ly, rgba) in pixels {
            let offset = (ly * tile_size + lx) * 4;
            bytes[offset..offset + 4].copy_from_slice(&rgba);
        }
        bytes
    }

    #[test]
    fn preserve_image_size_crops_expanded_bounds() {
        let neg_tile = (
            IVec2::new(-1, -1),
            make_tile_with_pixels(&[(254, 253, [255, 0, 0, 255])]),
        );
        let base_tile = (
            IVec2::ZERO,
            make_tile_with_pixels(&[(2, 3, [0, 255, 0, 255])]),
        );

        let cropped = compose_filter_output(UVec2::new(10, 10), &[neg_tile, base_tile], true);
        assert_eq!(cropped.dimensions(), (10, 10));
        assert_eq!(*cropped.get_pixel(2, 3), Rgba([0, 255, 0, 255]));
    }

    #[test]
    fn unpreserved_preserves_expanded_and_shrunk_bounds() {
        // Expanded: (-2, -3) and (11, 12) => [-2..12, -3..13) = 14x16
        let neg_tile = (
            IVec2::new(-1, -1),
            make_tile_with_pixels(&[(254, 253, [255, 0, 0, 255])]),
        );
        let base_tile = (
            IVec2::ZERO,
            make_tile_with_pixels(&[(11, 12, [0, 0, 255, 255])]),
        );
        let expanded = compose_filter_output(UVec2::new(10, 10), &[neg_tile, base_tile], false);
        assert_eq!(expanded.dimensions(), (14, 16));
        assert_eq!(*expanded.get_pixel(0, 0), Rgba([255, 0, 0, 255]));
        assert_eq!(*expanded.get_pixel(13, 15), Rgba([0, 0, 255, 255]));

        // Shrunk: only (3, 4)..=(5, 6) inside a 10x10 image => 3x3
        let shrunk_tile = (
            IVec2::ZERO,
            make_tile_with_pixels(&[(3, 4, [10, 20, 30, 255]), (5, 6, [40, 50, 60, 255])]),
        );
        let shrunk = compose_filter_output(UVec2::new(10, 10), &[shrunk_tile], false);
        assert_eq!(shrunk.dimensions(), (3, 3));
        assert_eq!(*shrunk.get_pixel(0, 0), Rgba([10, 20, 30, 255]));
        assert_eq!(*shrunk.get_pixel(2, 2), Rgba([40, 50, 60, 255]));
    }
}
