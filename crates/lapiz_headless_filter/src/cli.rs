use std::{path::PathBuf, str::FromStr};

use anyhow::{Result, bail, ensure};
use clap::{ArgAction, Parser};
use lapiz_assets::{asset::UntypedAssetId, bundle::BundleId};
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(name = "lapiz_headless_filter", about = "Headless image filter runner")]
pub struct Cli {
    /// Path to the input background image.
    #[arg(long)]
    pub background_image: PathBuf,

    /// Filter specification: `<asset-uuid>`, `<bundle-uuid>:<relative/path>`, or `file:<path/to/filter.lfp>`.
    #[arg(long)]
    pub filter: FilterSpec,

    /// Output image file path.
    #[arg(long)]
    pub output_path: PathBuf,

    /// Override the Lapiz assets directory (defaults to the standard Lapiz assets directory).
    #[arg(long)]
    pub assets_dir: Option<PathBuf>,

    /// Crop/pad the filtered output to match the input image dimensions (`false` preserves expanded or shrunk filter bounds).
    #[arg(
        long,
        default_value_t = false,
        num_args = 0..=1,
        default_missing_value = "true",
        action = ArgAction::Set
    )]
    pub preserve_image_size: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FilterSpec {
    AssetId(UntypedAssetId),
    BundlePath {
        bundle_id: BundleId,
        relative_path: String,
    },
    File(PathBuf),
}

impl FromStr for FilterSpec {
    type Err = anyhow::Error;

    fn from_str(raw: &str) -> Result<Self> {
        if let Some(path) = raw.strip_prefix("file:") {
            ensure!(!path.is_empty(), "Filter file path cannot be empty");
            return Ok(Self::File(PathBuf::from(path)));
        }

        if let Some((bundle_part, rel_path)) = raw.split_once(':')
            && let Ok(bundle_uuid) = Uuid::parse_str(bundle_part)
        {
            let normalized = normalize_relative_path(rel_path);
            ensure!(
                !normalized.is_empty(),
                "Filter relative path cannot be empty in '{raw}'"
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
            "Invalid filter specification '{raw}'. Expected `<asset-uuid>`, `<bundle-uuid>:<relative/path>`, or `file:<path/to/filter.lfp>`"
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

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, str::FromStr as _};

    use clap::Parser as _;
    use lapiz_assets::{asset::UntypedAssetId, bundle::BundleId};
    use uuid::Uuid;

    use crate::cli::{Cli, FilterSpec};

    #[test]
    fn parses_filter_spec_variants() {
        let asset_uuid = Uuid::new_v4();
        assert_eq!(
            FilterSpec::from_str(&asset_uuid.to_string()).unwrap(),
            FilterSpec::AssetId(UntypedAssetId::new(asset_uuid))
        );

        let bundle_uuid = Uuid::new_v4();
        assert_eq!(
            FilterSpec::from_str(&format!("{bundle_uuid}:./filters\\blur.lfp")).unwrap(),
            FilterSpec::BundlePath {
                bundle_id: BundleId::new(bundle_uuid),
                relative_path: "filters/blur.lfp".to_owned(),
            }
        );

        assert_eq!(
            FilterSpec::from_str("file:C:/filters/invert.lfp").unwrap(),
            FilterSpec::File(PathBuf::from("C:/filters/invert.lfp"))
        );

        assert!(FilterSpec::from_str("file:").is_err());
        assert!(FilterSpec::from_str("not-a-valid-spec").is_err());
    }

    #[test]
    fn preserve_image_size_defaults_to_false_and_requires_mandatory_args() {
        let cli = Cli::try_parse_from([
            "lapiz_headless_filter",
            "--background-image",
            "in.png",
            "--filter",
            "file:blur.lfp",
            "--output-path",
            "out.png",
        ])
        .unwrap();
        assert!(!cli.preserve_image_size);

        let cli_flag = Cli::try_parse_from([
            "lapiz_headless_filter",
            "--background-image",
            "in.png",
            "--filter",
            "file:blur.lfp",
            "--output-path",
            "out.png",
            "--preserve-image-size",
        ])
        .unwrap();
        assert!(cli_flag.preserve_image_size);

        let cli_explicit = Cli::try_parse_from([
            "lapiz_headless_filter",
            "--background-image",
            "in.png",
            "--filter",
            "file:blur.lfp",
            "--output-path",
            "out.png",
            "--preserve-image-size",
            "true",
        ])
        .unwrap();
        assert!(cli_explicit.preserve_image_size);

        // Missing any of background-image / filter / output-path must fail.
        assert!(
            Cli::try_parse_from([
                "lapiz_headless_filter",
                "--filter",
                "file:blur.lfp",
                "--output-path",
                "out.png",
            ])
            .is_err()
        );
        assert!(
            Cli::try_parse_from([
                "lapiz_headless_filter",
                "--background-image",
                "in.png",
                "--output-path",
                "out.png",
            ])
            .is_err()
        );
        assert!(
            Cli::try_parse_from([
                "lapiz_headless_filter",
                "--background-image",
                "in.png",
                "--filter",
                "file:blur.lfp",
            ])
            .is_err()
        );
    }
}
