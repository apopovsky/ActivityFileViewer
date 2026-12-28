use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileFormat {
    Fit,
    Gpx,
}

impl FileFormat {
    pub fn label(self) -> &'static str {
        match self {
            FileFormat::Fit => "FIT",
            FileFormat::Gpx => "GPX",
        }
    }
}

#[derive(Debug, Clone)]
pub enum CellValue {
    Empty,
    Text(String),
    Int(i64),
    Float(f64),
    Timestamp { epoch_secs: f64, formatted: String },
}

impl CellValue {
    pub fn is_empty(&self) -> bool {
        matches!(self, CellValue::Empty)
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            CellValue::Int(v) => Some(*v as f64),
            CellValue::Float(v) if v.is_finite() => Some(*v),
            CellValue::Timestamp { epoch_secs, .. } => Some(*epoch_secs),
            _ => None,
        }
    }

    pub fn display_string(&self) -> String {
        match self {
            CellValue::Empty => String::new(),
            CellValue::Text(s) => s.clone(),
            CellValue::Int(v) => v.to_string(),
            CellValue::Float(v) => format_float(*v),
            CellValue::Timestamp { formatted, .. } => formatted.clone(),
        }
    }
}

impl fmt::Display for CellValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display_string())
    }
}

#[derive(Debug, Clone)]
pub struct ColumnDef {
    pub name: String,
    pub units: String,
    pub is_extension: bool,
    pub dev_data_index: Option<u8>,
    pub field_def_num: Option<u8>,
}

impl ColumnDef {
    pub fn header_label(&self) -> String {
        if self.units.is_empty() {
            self.name.clone()
        } else {
            format!("{} [{}]", self.name, self.units)
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct DataRow {
    pub row_index: usize,
    pub timestamp_secs: Option<f64>,
    pub elapsed_secs: Option<f64>,
    pub distance_m: Option<f64>,
    pub lat_deg: Option<f64>,
    pub lon_deg: Option<f64>,
    pub values: Vec<CellValue>,
}

#[derive(Debug, Clone)]
pub struct DataTable {
    pub name: String,
    pub columns: Vec<ColumnDef>,
    pub rows: Vec<DataRow>,
}

impl DataTable {
    pub fn extension_column_count(&self) -> usize {
        self.columns.iter().filter(|c| c.is_extension).count()
    }

    pub fn to_csv(&self) -> String {
        let mut out = String::new();
        out.push_str("#");
        for col in &self.columns {
            out.push(',');
            out.push_str(&csv_escape(&col.header_label()));
        }
        out.push('\n');

        for row in &self.rows {
            out.push_str(&row.row_index.to_string());
            for val in &row.values {
                out.push(',');
                out.push_str(&csv_escape(&val.display_string()));
            }
            out.push('\n');
        }
        out
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct DeveloperFieldInfo {
    pub name: String,
    pub units: String,
    pub source_label: String,
    pub developer_data_index: Option<u8>,
    pub field_def_num: Option<u8>,
    pub native_mesg_num: Option<String>,
    pub sample_count: usize,
}

#[derive(Debug, Clone)]
pub struct TrackPoint {
    /// Index into the primary record/trackpoints table
    pub record_row_idx: usize,
    pub elapsed_secs: f64,
    pub timestamp_secs: Option<f64>,
    pub distance_m: f64,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub altitude_m: Option<f64>,
    pub speed_kmh: Option<f64>,
    pub heart_rate: Option<f64>,
    pub power: Option<f64>,
    pub cadence: Option<f64>,
    pub temperature: Option<f64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct LapMarker {
    pub index: usize,
    pub label: String,
    pub elapsed_secs: f64,
    pub distance_m: Option<f64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ActivitySummary {
    pub sport: Option<String>,
    pub start_time_str: Option<String>,
    pub duration_secs: Option<f64>,
    pub total_distance_m: Option<f64>,
    pub elevation_gain_m: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub avg_power: Option<f64>,
    pub max_power: Option<f64>,
    pub avg_speed_kmh: Option<f64>,
    pub avg_cadence: Option<f64>,
    pub total_records: usize,
    pub total_messages: usize,
    pub gps_points: usize,
    pub extension_fields_count: usize,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct ActivityDocument {
    pub file_name: String,
    pub file_path: PathBuf,
    pub file_size: u64,
    pub format: FileFormat,
    pub parse_time_ms: f64,
    pub warnings: Vec<String>,
    pub summary: ActivitySummary,
    pub tables: Vec<DataTable>,
    /// Index into `tables` for the primary time-series table ("record" for FIT, "trackpoints" for GPX)
    pub primary_table_idx: Option<usize>,
    pub developer_fields: Vec<DeveloperFieldInfo>,
    pub track: Vec<TrackPoint>,
    /// Extra numeric series keyed by display label (e.g. "WPrimePct [%]") aligned 1:1 with `track`
    pub extra_series: BTreeMap<String, Vec<Option<f64>>>,
    pub laps: Vec<LapMarker>,
    pub bounds: Option<GeoBounds>,
}

#[derive(Debug, Clone, Copy)]
pub struct GeoBounds {
    pub min_lat: f64,
    pub max_lat: f64,
    pub min_lon: f64,
    pub max_lon: f64,
}

impl GeoBounds {
    pub fn center(&self) -> (f64, f64) {
        (
            (self.min_lat + self.max_lat) * 0.5,
            (self.min_lon + self.max_lon) * 0.5,
        )
    }

    pub fn estimated_zoom(&self) -> f64 {
        let lat_span = (self.max_lat - self.min_lat).abs().max(0.0005);
        let lon_span = (self.max_lon - self.min_lon).abs().max(0.0005);
        let max_span = lat_span.max(lon_span);
        let zoom = (360.0 / (max_span * 1.6)).log2();
        zoom.clamp(2.0, 17.0)
    }
}

impl ActivityDocument {
    /// Find the closest trackpoint index for a given elapsed time (in seconds).
    pub fn nearest_track_idx_by_elapsed(&self, elapsed_secs: f64) -> Option<usize> {
        if self.track.is_empty() {
            return None;
        }
        let pos = self
            .track
            .partition_point(|p| p.elapsed_secs < elapsed_secs);
        if pos == 0 {
            Some(0)
        } else if pos >= self.track.len() {
            Some(self.track.len() - 1)
        } else {
            let prev = &self.track[pos - 1];
            let curr = &self.track[pos];
            if (elapsed_secs - prev.elapsed_secs).abs() <= (curr.elapsed_secs - elapsed_secs).abs()
            {
                Some(pos - 1)
            } else {
                Some(pos)
            }
        }
    }

    /// Find the closest trackpoint index for a given distance (in meters).
    pub fn nearest_track_idx_by_distance(&self, distance_m: f64) -> Option<usize> {
        if self.track.is_empty() {
            return None;
        }
        let pos = self.track.partition_point(|p| p.distance_m < distance_m);
        if pos == 0 {
            Some(0)
        } else if pos >= self.track.len() {
            Some(self.track.len() - 1)
        } else {
            let prev = &self.track[pos - 1];
            let curr = &self.track[pos];
            if (distance_m - prev.distance_m).abs() <= (curr.distance_m - distance_m).abs() {
                Some(pos - 1)
            } else {
                Some(pos)
            }
        }
    }

    /// Find the closest trackpoint index for a given Unix timestamp (seconds).
    pub fn nearest_track_idx_by_timestamp(&self, ts_secs: f64) -> Option<usize> {
        if self.track.is_empty() {
            return None;
        }
        let mut best_idx = None;
        let mut best_diff = f64::MAX;
        for (i, pt) in self.track.iter().enumerate() {
            if let Some(t) = pt.timestamp_secs {
                let d = (t - ts_secs).abs();
                if d < best_diff {
                    best_diff = d;
                    best_idx = Some(i);
                }
            }
        }
        best_idx
    }

    /// Find the closest trackpoint index to a given (lat, lon) coordinate.
    pub fn nearest_track_idx_by_geo(&self, lat: f64, lon: f64) -> Option<usize> {
        let mut best_idx = None;
        let mut best_dist_sq = f64::MAX;
        let cos_lat = lat.to_radians().cos();
        for (i, pt) in self.track.iter().enumerate() {
            if let (Some(plat), Some(plon)) = (pt.lat, pt.lon) {
                let dlat = plat - lat;
                let dlon = (plon - lon) * cos_lat;
                let dsq = dlat * dlat + dlon * dlon;
                if dsq < best_dist_sq {
                    best_dist_sq = dsq;
                    best_idx = Some(i);
                }
            }
        }
        best_idx
    }
}

pub fn format_float(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if (v - v.round()).abs() < 1e-6 && v.abs() < 1e12 {
        format!("{}", v.round() as i64)
    } else if v.abs() >= 100.0 {
        format!("{:.2}", v)
    } else if v.abs() >= 1.0 {
        format!("{:.3}", v)
    } else {
        format!("{:.5}", v)
    }
}

pub fn format_duration(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{:02}:{:02}:{:02}", h, m, s)
    } else {
        format!("{:02}:{:02}", m, s)
    }
}

pub fn format_distance(meters: f64) -> String {
    if meters >= 1000.0 {
        format!("{:.2} km", meters / 1000.0)
    } else {
        format!("{:.0} m", meters)
    }
}

pub fn format_file_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{} B", bytes)
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}
