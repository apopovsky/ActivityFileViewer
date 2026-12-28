use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use anyhow::{Context, Result};
use fitparser::de::{DecodeOption, from_bytes_with_options};
use fitparser::profile::MesgNum;
use fitparser::{FitDataField, FitDataRecord, Value};

use crate::model::{
    ActivityDocument, ActivitySummary, CellValue, ColumnDef, DataRow, DataTable,
    DeveloperFieldInfo, FileFormat, LapMarker, TrackPoint,
};
use crate::parser::{compute_bounds, haversine_m};

const SEMICIRCLES_TO_DEGREES: f64 = 180.0 / 2_147_483_648.0;

#[derive(Debug, Clone)]
struct DevFieldMeta {
    name: String,
    units: String,
    dev_data_index: u8,
    field_def_num: u8,
    native_mesg_num: Option<String>,
}

struct TableBuilder {
    name: String,
    columns: Vec<ColumnDef>,
    col_lookup: HashMap<String, usize>,
    rows: Vec<DataRow>,
}

impl TableBuilder {
    fn new(name: String) -> Self {
        Self {
            name,
            columns: Vec::new(),
            col_lookup: HashMap::new(),
            rows: Vec::new(),
        }
    }

    fn get_or_insert_col(
        &mut self,
        name: &str,
        units: &str,
        is_extension: bool,
        dev_data_index: Option<u8>,
        field_def_num: Option<u8>,
    ) -> usize {
        if let Some(&idx) = self.col_lookup.get(name) {
            if self.columns[idx].units.is_empty() && !units.is_empty() {
                self.columns[idx].units = units.to_string();
            }
            if is_extension && !self.columns[idx].is_extension {
                self.columns[idx].is_extension = true;
                self.columns[idx].dev_data_index = dev_data_index;
                self.columns[idx].field_def_num = field_def_num;
            }
            return idx;
        }
        let idx = self.columns.len();
        self.columns.push(ColumnDef {
            name: name.to_string(),
            units: units.to_string(),
            is_extension,
            dev_data_index,
            field_def_num,
        });
        self.col_lookup.insert(name.to_string(), idx);
        idx
    }

    fn finish(mut self) -> DataTable {
        let num_cols = self.columns.len();
        for row in &mut self.rows {
            if row.values.len() < num_cols {
                row.values.resize(num_cols, CellValue::Empty);
            }
        }
        DataTable {
            name: self.name,
            columns: self.columns,
            rows: self.rows,
        }
    }
}

pub fn parse_fit_bytes(
    bytes: &[u8],
    file_name: String,
    file_path: PathBuf,
    file_size: u64,
) -> Result<ActivityDocument> {
    let mut warnings = Vec::new();

    let records: Vec<FitDataRecord> = match fitparser::from_bytes(bytes) {
        Ok(r) => r,
        Err(first_err) => {
            let opts: HashSet<DecodeOption> = [
                DecodeOption::SkipHeaderCrcValidation,
                DecodeOption::SkipDataCrcValidation,
            ]
            .into_iter()
            .collect();
            match from_bytes_with_options(bytes, &opts) {
                Ok(r) => {
                    warnings.push(format!(
                        "CRC ignorado para poder abrir el archivo ({})",
                        first_err
                    ));
                    r
                }
                Err(e) => {
                    return Err(e).context("Error al parsear archivo FIT");
                }
            }
        }
    };

    // Pass 1: Discover developer_data_id and field_description metadata
    let mut dev_apps: HashMap<u8, String> = HashMap::new();
    let mut dev_fields_by_name: HashMap<String, DevFieldMeta> = HashMap::new();
    let mut dev_fields_list: Vec<DevFieldMeta> = Vec::new();

    for rec in &records {
        match rec.kind() {
            MesgNum::DeveloperDataId => {
                let mut idx: Option<u8> = None;
                let mut app_id = String::new();
                let mut manufacturer = String::new();
                for f in rec.fields() {
                    match f.name() {
                        "developer_data_index" => {
                            if let Some(v) = value_as_u8(f.value()) {
                                idx = Some(v);
                            }
                        }
                        "application_id" => {
                            app_id = format_app_id(f.value());
                        }
                        "manufacturer_id" => {
                            manufacturer = f.value().to_string();
                        }
                        _ => {}
                    }
                }
                if let Some(i) = idx {
                    let label = match (manufacturer.is_empty(), app_id.is_empty()) {
                        (false, false) => format!("Dev #{} ({} / {})", i, manufacturer, app_id),
                        (true, false) => format!("Dev #{} ({})", i, app_id),
                        (false, true) => format!("Dev #{} ({})", i, manufacturer),
                        (true, true) => format!("Dev #{}", i),
                    };
                    dev_apps.insert(i, label);
                }
            }
            MesgNum::FieldDescription => {
                let mut dev_idx: u8 = 0;
                let mut field_def_num: u8 = 0;
                let mut field_name = String::new();
                let mut units = String::new();
                let mut native_mesg: Option<String> = None;
                for f in rec.fields() {
                    match f.name() {
                        "developer_data_index" => {
                            if let Some(v) = value_as_u8(f.value()) {
                                dev_idx = v;
                            }
                        }
                        "field_definition_number" => {
                            if let Some(v) = value_as_u8(f.value()) {
                                field_def_num = v;
                            }
                        }
                        "field_name" => {
                            field_name = f.value().to_string().trim().to_string();
                        }
                        "units" => {
                            units = f.value().to_string().trim().to_string();
                        }
                        "native_mesg_num" => {
                            let s = f.value().to_string();
                            if !s.is_empty() {
                                native_mesg = Some(s);
                            }
                        }
                        _ => {}
                    }
                }
                if !field_name.is_empty() {
                    let meta = DevFieldMeta {
                        name: field_name.clone(),
                        units,
                        dev_data_index: dev_idx,
                        field_def_num,
                        native_mesg_num: native_mesg,
                    };
                    dev_fields_by_name.insert(field_name, meta.clone());
                    dev_fields_list.push(meta);
                }
            }
            _ => {}
        }
    }

    // Pass 2: Build tables, trackpoints, laps, and summary
    let mut builders: HashMap<String, TableBuilder> = HashMap::new();
    let mut dev_sample_counts: HashMap<String, usize> = HashMap::new();
    let mut track: Vec<TrackPoint> = Vec::new();
    let mut extra_series_raw: BTreeMap<String, Vec<(usize, f64)>> = BTreeMap::new();
    let mut laps_raw: Vec<(Option<f64>, Option<f64>)> = Vec::new();

    let mut first_record_ts: Option<f64> = None;
    let mut last_record_ts: Option<f64> = None;
    let mut first_record_ts_str: Option<String> = None;
    let mut last_lat_lon: Option<(f64, f64)> = None;
    let mut computed_dist_m: f64 = 0.0;

    let mut summary = ActivitySummary {
        total_messages: records.len(),
        ..Default::default()
    };

    for rec in &records {
        let table_name = rec.kind().to_string();
        let builder = builders
            .entry(table_name.clone())
            .or_insert_with(|| TableBuilder::new(table_name.clone()));

        let row_index = builder.rows.len();
        let mut values: Vec<CellValue> = Vec::new();

        let mut ts_secs: Option<f64> = None;
        let mut ts_str: Option<String> = None;
        let mut dist_m: Option<f64> = None;
        let mut lat_deg: Option<f64> = None;
        let mut lon_deg: Option<f64> = None;
        let mut alt_m: Option<f64> = None;
        let mut speed_mps: Option<f64> = None;
        let mut hr: Option<f64> = None;
        let mut power: Option<f64> = None;
        let mut cadence: Option<f64> = None;
        let mut temp: Option<f64> = None;
        let mut row_dev_numerics: Vec<(String, f64)> = Vec::new();

        for field in rec.fields() {
            let fname = field.name();
            let dev_meta = dev_fields_by_name.get(fname);
            let is_unknown = fname.starts_with("unknown_field_");
            let is_ext = dev_meta.is_some() || is_unknown;

            if is_ext {
                *dev_sample_counts.entry(fname.to_string()).or_insert(0) += 1;
            }

            let (cell, col_units) = convert_fit_field(field);
            let units = if !col_units.is_empty() {
                col_units
            } else if let Some(m) = dev_meta {
                m.units.clone()
            } else {
                field.units().to_string()
            };

            let col_idx = builder.get_or_insert_col(
                fname,
                &units,
                is_ext,
                dev_meta.map(|m| m.dev_data_index),
                dev_meta.map(|m| m.field_def_num).or(Some(field.number())),
            );
            if values.len() <= col_idx {
                values.resize(col_idx + 1, CellValue::Empty);
            }

            if is_ext {
                if let Some(num) = cell.as_f64() {
                    let label = if units.is_empty() {
                        fname.to_string()
                    } else {
                        format!("{} [{}]", fname, units)
                    };
                    row_dev_numerics.push((label, num));
                }
            }

            // Extract semantic fields for map/timeline/summary
            match fname {
                "timestamp" => {
                    if let CellValue::Timestamp {
                        epoch_secs,
                        ref formatted,
                    } = cell
                    {
                        ts_secs = Some(epoch_secs);
                        ts_str = Some(formatted.clone());
                    }
                }
                "distance" | "total_distance" => {
                    if let Some(v) = cell.as_f64() {
                        dist_m = Some(v);
                    }
                }
                "position_lat" => {
                    if let Some(v) = cell.as_f64() {
                        lat_deg = Some(v);
                    }
                }
                "position_long" => {
                    if let Some(v) = cell.as_f64() {
                        lon_deg = Some(v);
                    }
                }
                "enhanced_altitude" => {
                    if let Some(v) = cell.as_f64() {
                        alt_m = Some(v);
                    }
                }
                "altitude" => {
                    if alt_m.is_none() {
                        alt_m = cell.as_f64();
                    }
                }
                "enhanced_speed" => {
                    if let Some(v) = cell.as_f64() {
                        speed_mps = Some(v);
                    }
                }
                "speed" => {
                    if speed_mps.is_none() {
                        speed_mps = cell.as_f64();
                    }
                }
                "heart_rate" => {
                    hr = cell.as_f64();
                }
                "power" => {
                    power = cell.as_f64();
                }
                "cadence" => {
                    cadence = cell.as_f64();
                }
                "temperature" => {
                    temp = cell.as_f64();
                }
                _ => {}
            }

            values[col_idx] = cell;
        }

        // Session summary extraction
        if rec.kind() == MesgNum::Session {
            for field in rec.fields() {
                match field.name() {
                    "sport" => summary.sport = Some(field.value().to_string()),
                    "total_elapsed_time" | "total_timer_time" => {
                        if summary.duration_secs.is_none() {
                            summary.duration_secs = value_as_f64(field.value());
                        }
                    }
                    "total_distance" => {
                        summary.total_distance_m = value_as_f64(field.value());
                    }
                    "total_ascent" => {
                        summary.elevation_gain_m = value_as_f64(field.value());
                    }
                    "avg_heart_rate" => summary.avg_hr = value_as_f64(field.value()),
                    "max_heart_rate" => summary.max_hr = value_as_f64(field.value()),
                    "avg_power" => summary.avg_power = value_as_f64(field.value()),
                    "max_power" => summary.max_power = value_as_f64(field.value()),
                    "enhanced_avg_speed" | "avg_speed" => {
                        if let Some(mps) = value_as_f64(field.value()) {
                            summary.avg_speed_kmh = Some(mps * 3.6);
                        }
                    }
                    "avg_cadence" => summary.avg_cadence = value_as_f64(field.value()),
                    _ => {}
                }
            }
        }

        if rec.kind() == MesgNum::Lap {
            let mut lap_start_ts = None;
            let mut lap_dist = None;
            for field in rec.fields() {
                match field.name() {
                    "start_time" | "timestamp" => {
                        if lap_start_ts.is_none() {
                            if let Value::Timestamp(dt) = field.value() {
                                lap_start_ts = Some(dt.timestamp() as f64);
                            }
                        }
                    }
                    "total_distance" => {
                        lap_dist = value_as_f64(field.value());
                    }
                    _ => {}
                }
            }
            laps_raw.push((lap_start_ts, lap_dist));
        }

        let elapsed_secs = match (first_record_ts, ts_secs) {
            (Some(start), Some(cur)) => Some((cur - start).max(0.0)),
            _ => None,
        };

        if rec.kind() == MesgNum::Record {
            if let Some(ts) = ts_secs {
                if first_record_ts.is_none() {
                    first_record_ts = Some(ts);
                    first_record_ts_str = ts_str.clone();
                }
                last_record_ts = Some(ts);
            }

            if let (Some(lat), Some(lon)) = (lat_deg, lon_deg) {
                if let Some((prev_lat, prev_lon)) = last_lat_lon {
                    let step = haversine_m(prev_lat, prev_lon, lat, lon);
                    if step < 5000.0 {
                        computed_dist_m += step;
                    }
                }
                last_lat_lon = Some((lat, lon));
                summary.gps_points += 1;
            }

            let effective_dist = dist_m.unwrap_or(computed_dist_m);
            let effective_elapsed = match (first_record_ts, ts_secs) {
                (Some(start), Some(cur)) => (cur - start).max(0.0),
                _ => track.len() as f64,
            };

            let track_idx = track.len();
            for (label, num) in row_dev_numerics {
                extra_series_raw
                    .entry(label)
                    .or_default()
                    .push((track_idx, num));
            }

            track.push(TrackPoint {
                record_row_idx: row_index,
                elapsed_secs: effective_elapsed,
                timestamp_secs: ts_secs,
                distance_m: effective_dist,
                lat: lat_deg,
                lon: lon_deg,
                altitude_m: alt_m,
                speed_kmh: speed_mps.map(|s| s * 3.6),
                heart_rate: hr,
                power,
                cadence,
                temperature: temp,
            });
        }

        builder.rows.push(DataRow {
            row_index,
            timestamp_secs: ts_secs,
            elapsed_secs,
            distance_m: dist_m,
            lat_deg,
            lon_deg,
            values,
        });
    }

    // Build dense extra_series aligned with track
    let track_len = track.len();
    let mut extra_series: BTreeMap<String, Vec<Option<f64>>> = BTreeMap::new();
    for (label, pairs) in extra_series_raw {
        let mut series = vec![None; track_len];
        for (idx, val) in pairs {
            if idx < track_len {
                series[idx] = Some(val);
            }
        }
        extra_series.insert(label, series);
    }

    // Build lap markers
    let mut laps = Vec::new();
    let mut cum_lap_dist = 0.0;
    for (i, (start_ts, lap_dist)) in laps_raw.into_iter().enumerate() {
        if let (Some(first), Some(st)) = (first_record_ts, start_ts) {
            let elapsed = (st - first).max(0.0);
            laps.push(LapMarker {
                index: i + 1,
                label: format!("Lap {}", i + 1),
                elapsed_secs: elapsed,
                distance_m: if i == 0 { Some(0.0) } else { Some(cum_lap_dist) },
            });
        }
        if let Some(d) = lap_dist {
            cum_lap_dist += d;
        }
    }

    // Fill fallback summary metrics from trackpoints if session didn't have them
    summary.total_records = track.len();
    if summary.start_time_str.is_none() {
        summary.start_time_str = first_record_ts_str;
    }
    if summary.duration_secs.is_none() {
        if let (Some(a), Some(b)) = (first_record_ts, last_record_ts) {
            summary.duration_secs = Some((b - a).max(0.0));
        }
    }
    if summary.total_distance_m.is_none() {
        summary.total_distance_m = track.last().map(|p| p.distance_m);
    }
    fill_track_summary_fallbacks(&mut summary, &track);

    // Build developer fields summary list
    let developer_fields: Vec<DeveloperFieldInfo> = dev_fields_list
        .into_iter()
        .map(|m| {
            let source_label = dev_apps
                .get(&m.dev_data_index)
                .cloned()
                .unwrap_or_else(|| format!("Dev #{}", m.dev_data_index));
            let sample_count = dev_sample_counts.get(&m.name).copied().unwrap_or(0);
            DeveloperFieldInfo {
                name: m.name,
                units: m.units,
                source_label,
                developer_data_index: Some(m.dev_data_index),
                field_def_num: Some(m.field_def_num),
                native_mesg_num: m.native_mesg_num,
                sample_count,
            }
        })
        .collect();
    summary.extension_fields_count = developer_fields.len();

    // Sort tables with most useful FIT messages first (just like fitfileviewer.com)
    let mut tables: Vec<DataTable> = builders.into_values().map(|b| b.finish()).collect();
    tables.sort_by(|a, b| {
        table_priority(&a.name)
            .cmp(&table_priority(&b.name))
            .then_with(|| a.name.cmp(&b.name))
    });

    let primary_table_idx = tables.iter().position(|t| t.name == "record");
    let bounds = compute_bounds(&track);

    Ok(ActivityDocument {
        file_name,
        file_path,
        file_size,
        format: FileFormat::Fit,
        parse_time_ms: 0.0,
        warnings,
        summary,
        tables,
        primary_table_idx,
        developer_fields,
        track,
        extra_series,
        laps,
        bounds,
    })
}

fn table_priority(name: &str) -> u8 {
    match name {
        "record" => 0,
        "session" => 1,
        "lap" => 2,
        "event" => 3,
        "activity" => 4,
        "file_id" => 5,
        "device_info" => 6,
        "developer_data_id" => 7,
        "field_description" => 8,
        "hrv" => 9,
        _ => 20,
    }
}

fn convert_fit_field(field: &FitDataField) -> (CellValue, String) {
    let fname = field.name();
    let units = field.units();

    // Convert FIT semicircles to readable degrees
    if units == "semicircles"
        || fname == "position_lat"
        || fname == "position_long"
        || fname.ends_with("_lat")
        || fname.ends_with("_long")
    {
        if let Some(raw) = value_as_f64(field.value()) {
            let deg = raw * SEMICIRCLES_TO_DEGREES;
            if (-180.0..=180.0).contains(&deg) {
                return (CellValue::Float(deg), "deg".to_string());
            }
        }
    }

    let cell = match field.value() {
        Value::Timestamp(dt) => CellValue::Timestamp {
            epoch_secs: dt.timestamp() as f64,
            formatted: dt.format("%Y-%m-%d %H:%M:%S").to_string(),
        },
        Value::Byte(v) => CellValue::Int(*v as i64),
        Value::Enum(v) => CellValue::Int(*v as i64),
        Value::SInt8(v) => CellValue::Int(*v as i64),
        Value::UInt8(v) | Value::UInt8z(v) => CellValue::Int(*v as i64),
        Value::SInt16(v) => CellValue::Int(*v as i64),
        Value::UInt16(v) | Value::UInt16z(v) => CellValue::Int(*v as i64),
        Value::SInt32(v) => CellValue::Int(*v as i64),
        Value::UInt32(v) | Value::UInt32z(v) => CellValue::Int(*v as i64),
        Value::SInt64(v) => CellValue::Int(*v),
        Value::UInt64(v) | Value::UInt64z(v) => CellValue::Int(*v as i64),
        Value::Float32(v) => CellValue::Float(*v as f64),
        Value::Float64(v) => CellValue::Float(*v),
        Value::String(s) => CellValue::Text(s.clone()),
        Value::Array(arr) => {
            let joined = arr
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            CellValue::Text(format!("[{}]", joined))
        }
        Value::Invalid => CellValue::Empty,
    };

    (cell, units.to_string())
}

fn value_as_u8(val: &Value) -> Option<u8> {
    match val {
        Value::Byte(v) | Value::Enum(v) | Value::UInt8(v) | Value::UInt8z(v) => Some(*v),
        Value::UInt16(v) | Value::UInt16z(v) => u8::try_from(*v).ok(),
        _ => None,
    }
}

fn value_as_f64(val: &Value) -> Option<f64> {
    match val {
        Value::Byte(v) | Value::Enum(v) | Value::UInt8(v) | Value::UInt8z(v) => Some(*v as f64),
        Value::SInt8(v) => Some(*v as f64),
        Value::SInt16(v) => Some(*v as f64),
        Value::UInt16(v) | Value::UInt16z(v) => Some(*v as f64),
        Value::SInt32(v) => Some(*v as f64),
        Value::UInt32(v) | Value::UInt32z(v) => Some(*v as f64),
        Value::SInt64(v) => Some(*v as f64),
        Value::UInt64(v) | Value::UInt64z(v) => Some(*v as f64),
        Value::Float32(v) => Some(*v as f64),
        Value::Float64(v) => Some(*v),
        _ => None,
    }
}

fn format_app_id(val: &Value) -> String {
    if let Value::Array(bytes) = val {
        let hex: Vec<String> = bytes
            .iter()
            .filter_map(value_as_u8)
            .map(|b| format!("{:02x}", b))
            .collect();
        if hex.len() == 16 {
            return format!(
                "{}-{}-{}-{}-{}",
                hex[0..4].concat(),
                hex[4..6].concat(),
                hex[6..8].concat(),
                hex[8..10].concat(),
                hex[10..16].concat(),
            );
        }
        return hex.concat();
    }
    val.to_string()
}

pub fn fill_track_summary_fallbacks(summary: &mut ActivitySummary, track: &[TrackPoint]) {
    if track.is_empty() {
        return;
    }

    if summary.elevation_gain_m.is_none() {
        let mut gain = 0.0;
        let mut prev_alt: Option<f64> = None;
        for pt in track {
            if let Some(alt) = pt.altitude_m {
                if let Some(p) = prev_alt {
                    let diff = alt - p;
                    if diff > 0.0 {
                        gain += diff;
                    }
                }
                prev_alt = Some(alt);
            }
        }
        if prev_alt.is_some() {
            summary.elevation_gain_m = Some(gain);
        }
    }

    if summary.avg_hr.is_none() || summary.max_hr.is_none() {
        let (mut sum, mut count, mut max_v) = (0.0, 0usize, f64::NEG_INFINITY);
        for pt in track {
            if let Some(v) = pt.heart_rate {
                sum += v;
                count += 1;
                max_v = max_v.max(v);
            }
        }
        if count > 0 {
            summary.avg_hr.get_or_insert(sum / count as f64);
            summary.max_hr.get_or_insert(max_v);
        }
    }

    if summary.avg_power.is_none() || summary.max_power.is_none() {
        let (mut sum, mut count, mut max_v) = (0.0, 0usize, f64::NEG_INFINITY);
        for pt in track {
            if let Some(v) = pt.power {
                sum += v;
                count += 1;
                max_v = max_v.max(v);
            }
        }
        if count > 0 {
            summary.avg_power.get_or_insert(sum / count as f64);
            summary.max_power.get_or_insert(max_v);
        }
    }

    if summary.avg_speed_kmh.is_none() {
        let (mut sum, mut count) = (0.0, 0usize);
        for pt in track {
            if let Some(v) = pt.speed_kmh {
                sum += v;
                count += 1;
            }
        }
        if count > 0 {
            summary.avg_speed_kmh = Some(sum / count as f64);
        }
    }

    if summary.avg_cadence.is_none() {
        let (mut sum, mut count) = (0.0, 0usize);
        for pt in track {
            if let Some(v) = pt.cadence {
                sum += v;
                count += 1;
            }
        }
        if count > 0 {
            summary.avg_cadence = Some(sum / count as f64);
        }
    }
}
