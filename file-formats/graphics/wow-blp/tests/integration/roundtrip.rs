//! Real-file round-trip verification for BLP files.

use std::fs;
use std::path::PathBuf;

use wow_blp::encode::encode_blp;
use wow_blp::parser::parse_blp;

fn test_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test-data")
}

#[test]
fn test_real_blp_files_round_trip() {
    let dir = test_data_dir();
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .expect("read test-data dir")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("blp"))
        .collect();
    entries.sort();
    assert!(!entries.is_empty());

    for path in entries {
        let data = fs::read(&path).expect("read BLP fixture");
        let parsed = parse_blp(&data).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
        let encoded =
            encode_blp(&parsed).unwrap_or_else(|e| panic!("encode {}: {e}", path.display()));
        let reparsed =
            parse_blp(&encoded).unwrap_or_else(|e| panic!("reparse {}: {e}", path.display()));
        assert_eq!(
            parsed,
            reparsed,
            "round-trip mismatch for {}",
            path.display()
        );
    }
}

#[test]
fn test_real_blp2_fixture_round_trip() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/wotlk/ForestTrollMaleFaceLower00_00.blp");
    if !path.exists() {
        eprintln!("skipping missing BLP2 fixture: {}", path.display());
        return;
    }
    let data = fs::read(&path).expect("read BLP2 fixture");
    let parsed = parse_blp(&data).unwrap();
    let encoded = encode_blp(&parsed).unwrap();
    let reparsed = parse_blp(&encoded).unwrap();
    assert_eq!(parsed, reparsed);
}

fn pixel_error(a: &image::RgbaImage, b: &image::RgbaImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let mut sum = 0u64;
    let mut count = 0u64;
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        for c in 0..4 {
            sum += u64::from(pa[c].abs_diff(pb[c]));
            count += 1;
        }
    }
    sum as f64 / count.max(1) as f64
}

#[test]
fn test_real_blp_conversions() {
    use wow_blp::convert::{
        AlphaBits, Blp2Format, BlpOldFormat, BlpTarget, FilterType, blp_to_image, image_to_blp,
    };

    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data");
    let sources = [
        "vanilla/DwarfMaleSkin00_00.blp",
        "tbc/BloodElfMaleSkin00_00.blp",
        "wotlk/BrokenMaleFaceLower00_00.blp",
        "wotlk/ForestTrollMaleFaceLower00_00.blp",
    ];
    let mut tested = 0usize;
    for rel in sources {
        let path = dir.join(rel);
        if !path.exists() {
            eprintln!("skipping missing BLP fixture: {}", path.display());
            continue;
        }
        let data = fs::read(&path).unwrap();
        let source = parse_blp(&data).unwrap_or_else(|e| panic!("parse {rel}: {e}"));
        let base = blp_to_image(&source, 0).unwrap().to_rgba8();
        let (w, h) = base.dimensions();
        let source_has_alpha = source.header.alpha_bits() > 0;
        let targets = [
            (
                "blp1/raw1",
                BlpTarget::Blp1(BlpOldFormat::Raw1 {
                    alpha_bits: if source_has_alpha {
                        AlphaBits::Bit8
                    } else {
                        AlphaBits::NoAlpha
                    },
                }),
            ),
            (
                "blp1/jpeg",
                BlpTarget::Blp1(BlpOldFormat::Jpeg {
                    has_alpha: source_has_alpha,
                }),
            ),
            ("blp2/raw3", BlpTarget::Blp2(Blp2Format::Raw3)),
            (
                "blp2/dxt1",
                BlpTarget::Blp2(Blp2Format::Dxt1 {
                    has_alpha: false,
                    compress_algorithm: Default::default(),
                }),
            ),
            (
                "blp2/dxt5",
                BlpTarget::Blp2(Blp2Format::Dxt5 {
                    has_alpha: true,
                    compress_algorithm: Default::default(),
                }),
            ),
        ];
        for (label, target) in targets {
            let expected_version = match &target {
                BlpTarget::Blp1(_) => wow_blp::types::BlpVersion::Blp1,
                BlpTarget::Blp2(_) => wow_blp::types::BlpVersion::Blp2,
                BlpTarget::Blp0(_) => wow_blp::types::BlpVersion::Blp0,
            };
            let encoded = image_to_blp(
                image::DynamicImage::ImageRgba8(base.clone()),
                true,
                target,
                FilterType::Nearest,
            )
            .unwrap_or_else(|e| panic!("{rel} -> {label}: convert failed: {e}"));
            let bytes =
                encode_blp(&encoded).unwrap_or_else(|e| panic!("{rel} -> {label}: encode: {e}"));
            let reparsed = parse_blp(&bytes)
                .unwrap_or_else(|e| panic!("{rel} -> {label}: reparse failed: {e}"));
            assert_eq!(
                reparsed.header.version, expected_version,
                "{rel} -> {label}: version"
            );
            assert_eq!(reparsed.header.width, w, "{rel} -> {label}: width");
            assert_eq!(reparsed.header.height, h, "{rel} -> {label}: height");
            assert!(
                reparsed.header.has_mipmaps(),
                "{rel} -> {label}: mipmaps flag"
            );
            assert!(
                reparsed.image_count() > 1,
                "{rel} -> {label}: expected generated mipmaps, got {}",
                reparsed.image_count()
            );
            let decoded = blp_to_image(&reparsed, 0)
                .unwrap_or_else(|e| panic!("{rel} -> {label}: decode failed: {e}"))
                .to_rgba8();
            let error = pixel_error(&base, &decoded);
            let threshold = match label {
                "blp2/raw3" => 0.0,
                "blp1/raw1" => 12.0,
                _ => 24.0,
            };
            assert!(
                error <= threshold,
                "{rel} -> {label}: mean channel error {error:.2} exceeds {threshold}"
            );
            // Mipmap chain must decode too.
            let small = blp_to_image(&reparsed, 1)
                .unwrap_or_else(|e| panic!("{rel} -> {label}: mipmap 1 decode failed: {e}"));
            assert_eq!(
                small.width(),
                (w / 2).max(1),
                "{rel} -> {label}: mip1 width"
            );
            assert_eq!(
                small.height(),
                (h / 2).max(1),
                "{rel} -> {label}: mip1 height"
            );
            tested += 1;
        }
    }
    if tested == 0 {
        eprintln!("no real BLP fixtures present under {}", dir.display());
    }
}
