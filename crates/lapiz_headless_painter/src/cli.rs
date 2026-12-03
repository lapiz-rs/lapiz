use std::{
    fs,
    ops::Range,
    path::{Path, PathBuf},
    str::FromStr,
};

use anyhow::{Context as _, Result, bail, ensure};
use clap::{ArgAction, Parser};
use glam::Vec4;
use lapiz_assets::{asset::UntypedAssetId, bundle::BundleId};
use lapiz_brush::{input_processing::RawPenInput, render::graph::CanvasResources};
use serde::de::DeserializeOwned;
use uuid::Uuid;

pub const DEFAULT_CANVAS_WIDTH: u32 = 512;
pub const DEFAULT_CANVAS_HEIGHT: u32 = 256;
pub const DEFAULT_BACKGROUND_COLOR: [u8; 4] = [0, 0, 0, 0];

#[derive(Debug, Parser)]
#[command(
    name = "lapiz_headless_painter",
    about = "Headless brush stroke painter"
)]
pub struct Cli {
    /// Brush specification: `<asset-uuid>`, `<bundle-uuid>:<relative/path>`, or `file:<path/to/brush>`.
    #[arg(long)]
    pub brush: BrushSpec,

    /// Override the Lapiz assets directory (defaults to the standard Lapiz assets directory).
    #[arg(long)]
    pub assets_dir: Option<PathBuf>,

    /// Canvas width in pixels (defaults to 512; conflicts with --background-image).
    #[arg(long, conflicts_with = "background_image")]
    pub canvas_width: Option<u32>,

    /// Canvas height in pixels (defaults to 256; conflicts with --background-image).
    #[arg(long, conflicts_with = "background_image")]
    pub canvas_height: Option<u32>,

    /// Initial canvas fill color in RRGGBBAA hex format (defaults to 00000000; conflicts with --background-image).
    #[arg(long, conflicts_with = "background_image")]
    pub background_color: Option<RgbaColor>,

    /// Path to a background image (conflicts with --canvas-width, --canvas-height, and --background-color).
    #[arg(
        long,
        conflicts_with_all = ["canvas_width", "canvas_height", "background_color"]
    )]
    pub background_image: Option<PathBuf>,

    /// Canvas resources (`foreground_color` / `background_color`) as raw JSON or path to a JSON file.
    #[arg(long)]
    pub canvas_resource: Option<String>,

    /// Stroke curve (`RawPenInput[]`) as raw JSON or path to a JSON file (defaults to predefined curve).
    #[arg(long)]
    pub curve: Option<String>,

    /// Output image file path.
    #[arg(long)]
    pub output_path: PathBuf,

    /// Clamp output to the canvas bounds (`false` preserves the full stroke extent).
    #[arg(
        long,
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = ArgAction::Set
    )]
    pub clamp_to_canvas: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RgbaColor(pub [u8; 4]);

impl FromStr for RgbaColor {
    type Err = anyhow::Error;

    fn from_str(raw: &str) -> Result<Self> {
        let hex = raw.strip_prefix('#').unwrap_or(raw);
        ensure!(
            hex.len() == 8 && hex.is_ascii(),
            "Expected 8-digit RRGGBBAA hex color, got '{raw}'"
        );

        let parse_channel = |range: Range<usize>| {
            u8::from_str_radix(&hex[range], 16)
                .with_context(|| format!("Invalid hex color '{raw}'"))
        };

        Ok(Self([
            parse_channel(0..2)?,
            parse_channel(2..4)?,
            parse_channel(4..6)?,
            parse_channel(6..8)?,
        ]))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BrushSpec {
    AssetId(UntypedAssetId),
    BundlePath {
        bundle_id: BundleId,
        relative_path: String,
    },
    File(PathBuf),
}

impl FromStr for BrushSpec {
    type Err = anyhow::Error;

    fn from_str(raw: &str) -> Result<Self> {
        if let Some(path) = raw.strip_prefix("file:") {
            ensure!(!path.is_empty(), "Brush file path cannot be empty");
            return Ok(Self::File(PathBuf::from(path)));
        }

        if let Some((bundle_part, rel_path)) = raw.split_once(':')
            && let Ok(bundle_uuid) = Uuid::parse_str(bundle_part)
        {
            let normalized = normalize_relative_path(rel_path);
            ensure!(
                !normalized.is_empty(),
                "Brush relative path cannot be empty in '{raw}'"
            );
            return Ok(Self::BundlePath {
                bundle_id: BundleId::new(bundle_uuid),
                relative_path: normalized,
            });
        }

        if let Ok(asset_uuid) = Uuid::parse_str(raw) {
            return Ok(Self::AssetId(UntypedAssetId::new(asset_uuid)));
        }

        bail!(
            "Invalid brush specification '{raw}'. Expected `<asset-uuid>`, `<bundle-uuid>:<relative/path>`, or `file:<path/to/brush>`"
        );
    }
}

pub fn normalize_relative_path(path: &str) -> String {
    let mut normalized = path.replace('\\', "/");
    while let Some(stripped) = normalized
        .strip_prefix("./")
        .or_else(|| normalized.strip_prefix('/'))
    {
        normalized = stripped.to_owned();
    }
    normalized
}

pub fn load_json_or_path<T: DeserializeOwned>(input: &str, label: &str) -> Result<T> {
    let trimmed = input.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return serde_json::from_str(trimmed)
            .with_context(|| format!("Failed to parse inline JSON for {label}"));
    }

    let path = Path::new(input);
    let content = fs::read_to_string(path)
        .with_context(|| format!("Failed to read {label} JSON file '{}'", path.display()))?;
    serde_json::from_str(&content)
        .with_context(|| format!("Failed to parse {label} JSON file '{}'", path.display()))
}

pub fn parse_canvas_resources(input: Option<&str>) -> Result<CanvasResources> {
    match input {
        Some(raw) => load_json_or_path(raw, "canvas_resource"),
        None => Ok(CanvasResources {
            foreground_color: Vec4::ONE,
            background_color: Vec4::ZERO,
        }),
    }
}

pub fn parse_curve(input: Option<&str>) -> Result<Option<Vec<RawPenInput>>> {
    let Some(raw) = input else {
        return Ok(None);
    };

    let samples = load_json_or_path::<Vec<RawPenInput>>(raw, "curve")?;
    ensure!(
        samples.len() >= 2,
        "Curve must contain at least 2 RawPenInput samples, got {}",
        samples.len()
    );

    for (index, sample) in samples.iter().enumerate() {
        ensure!(
            sample.time.now.is_finite(),
            "Curve sample {index} has non-finite time.now"
        );
        if index > 0 {
            let delta = sample.time.now - samples[index - 1].time.now;
            ensure!(
                delta >= 0.0,
                "Curve sample {index} has time.now ({}) earlier than sample {} ({})",
                sample.time.now,
                index - 1,
                samples[index - 1].time.now
            );
        }
    }

    Ok(Some(samples))
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf, str::FromStr as _};

    use clap::Parser as _;
    use glam::Vec4;
    use lapiz_assets::{asset::UntypedAssetId, bundle::BundleId};
    use tempfile::tempdir;
    use uuid::Uuid;

    use crate::cli::{BrushSpec, Cli, RgbaColor, parse_canvas_resources, parse_curve};

    #[test]
    fn parses_rgba_hex_color() {
        assert_eq!(
            RgbaColor::from_str("00000000").unwrap(),
            RgbaColor([0, 0, 0, 0])
        );
        assert_eq!(
            RgbaColor::from_str("ff8040cc").unwrap(),
            RgbaColor([0xff, 0x80, 0x40, 0xcc])
        );
        assert_eq!(
            RgbaColor::from_str("#11223344").unwrap(),
            RgbaColor([0x11, 0x22, 0x33, 0x44])
        );
        assert!(RgbaColor::from_str("ffffff").is_err());
        assert!(RgbaColor::from_str("zzzzzzzz").is_err());
    }

    #[test]
    fn parses_brush_spec_variants() {
        let asset_uuid = Uuid::new_v4();
        assert_eq!(
            BrushSpec::from_str(&asset_uuid.to_string()).unwrap(),
            BrushSpec::AssetId(UntypedAssetId::new(asset_uuid))
        );

        let bundle_uuid = Uuid::new_v4();
        assert_eq!(
            BrushSpec::from_str(&format!("{bundle_uuid}:./brushes\\round.lapiz")).unwrap(),
            BrushSpec::BundlePath {
                bundle_id: BundleId::new(bundle_uuid),
                relative_path: "brushes/round.lapiz".to_owned(),
            }
        );

        assert_eq!(
            BrushSpec::from_str("file:C:/brushes/ink.labr").unwrap(),
            BrushSpec::File(PathBuf::from("C:/brushes/ink.labr"))
        );

        assert!(BrushSpec::from_str("file:").is_err());
        assert!(BrushSpec::from_str("not-a-valid-spec").is_err());
    }

    #[test]
    fn background_image_conflicts_with_canvas_size_and_background_color() {
        let base = [
            "lapiz_headless_painter",
            "--brush",
            "file:a.lapiz",
            "--output-path",
            "out.png",
            "--background-image",
            "bg.png",
        ];

        assert!(Cli::try_parse_from(base).is_ok());

        for extra in [
            ["--canvas-width", "100"],
            ["--canvas-height", "100"],
            ["--background-color", "ffffffff"],
        ] {
            let args = base.into_iter().chain(extra);
            assert!(
                Cli::try_parse_from(args).is_err(),
                "expected conflict for {extra:?}"
            );
        }
    }

    #[test]
    fn clamp_flag_supports_explicit_boolean() {
        let cli = Cli::try_parse_from([
            "lapiz_headless_painter",
            "--brush",
            "file:a.lapiz",
            "--output-path",
            "out.png",
            "--clamp-to-canvas",
            "false",
        ])
        .unwrap();

        assert!(!cli.clamp_to_canvas);
    }

    #[test]
    fn loads_inline_and_file_json_for_curve_and_canvas_resource() {
        let dir = tempdir().unwrap();

        let res = parse_canvas_resources(Some(r#"{"foreground_color":[1,0,0,1]}"#)).unwrap();
        assert_eq!(res.foreground_color, Vec4::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(res.background_color, Vec4::ZERO);

        let curve_json = r#"[
            {"position":[0.0,0.0],"pressure":0.5,"tilt":[0.0,0.0],"angle":[0.0,0.0],"time":{"now":0.0,"stroke_begin":0.0}},
            {"position":[10.0,10.0],"pressure":1.0,"tilt":[0.0,0.0],"angle":[0.0,0.0],"time":{"now":0.25,"stroke_begin":0.0}}
        ]"#;
        let inline_curve = parse_curve(Some(curve_json)).unwrap().unwrap();
        assert_eq!(inline_curve.len(), 2);

        let curve_path = dir.path().join("curve.json");
        fs::write(&curve_path, curve_json).unwrap();
        let file_curve = parse_curve(Some(curve_path.to_str().unwrap()))
            .unwrap()
            .unwrap();
        assert_eq!(file_curve.len(), 2);
    }
}
