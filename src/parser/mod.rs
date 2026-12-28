pub mod fit;
pub mod gpx;

use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, bail};

use crate::model::{ActivityDocument, GeoBounds, TrackPoint};

pub fn parse_file(path: &Path) -> Result<ActivityDocument> {
    let start = Instant::now();
    let bytes = std::fs::read(path)
        .with_context(|| format!("No se pudo leer el archivo: {}", path.display()))?;
    let file_size = bytes.len() as u64;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("activity")
        .to_string();

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let is_fit_magic = bytes.len() >= 12 && &bytes[8..12] == b".FIT";
    let is_xml = bytes
        .iter()
        .take(64)
        .position(|&b| !b.is_ascii_whitespace())
        .map(|i| bytes[i] == b'<')
        .unwrap_or(false);

    let mut doc = if ext == "fit" || is_fit_magic {
        fit::parse_fit_bytes(&bytes, file_name, path.to_path_buf(), file_size)?
    } else if ext == "gpx" || is_xml {
        gpx::parse_gpx_bytes(&bytes, file_name, path.to_path_buf(), file_size)?
    } else {
        bail!(
            "Formato no soportado ('.{}'). Se esperan archivos .fit o .gpx.",
            ext
        );
    };

    doc.parse_time_ms = start.elapsed().as_secs_f64() * 1000.0;
    Ok(doc)
}

/// Haversine distance in meters between two WGS84 coordinates in degrees.
pub fn haversine_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const R: f64 = 6_371_000.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat * 0.5).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon * 0.5).sin().powi(2);
    let c = 2.0 * a.sqrt().atan2((1.0 - a).sqrt());
    R * c
}

pub fn compute_bounds(track: &[TrackPoint]) -> Option<GeoBounds> {
    let mut min_lat = f64::INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    let mut min_lon = f64::INFINITY;
    let mut max_lon = f64::NEG_INFINITY;
    let mut found = false;

    for pt in track {
        if let (Some(lat), Some(lon)) = (pt.lat, pt.lon) {
            if lat.is_finite()
                && lon.is_finite()
                && (-90.0..=90.0).contains(&lat)
                && (-180.0..=180.0).contains(&lon)
                && !(lat == 0.0 && lon == 0.0)
            {
                min_lat = min_lat.min(lat);
                max_lat = max_lat.max(lat);
                min_lon = min_lon.min(lon);
                max_lon = max_lon.max(lon);
                found = true;
            }
        }
    }

    if found {
        Some(GeoBounds {
            min_lat,
            max_lat,
            min_lon,
            max_lon,
        })
    } else {
        None
    }
}
