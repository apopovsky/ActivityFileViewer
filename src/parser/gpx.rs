use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::DateTime;
use quick_xml::{Reader, XmlVersion};
use quick_xml::events::{BytesStart, Event};

use crate::model::{
    ActivityDocument, ActivitySummary, CellValue, ColumnDef, DataRow, DataTable,
    DeveloperFieldInfo, FileFormat, TrackPoint,
};
use crate::parser::fit::fill_track_summary_fallbacks;
use crate::parser::{compute_bounds, haversine_m};

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
struct RawPoint {
    track_idx: usize,
    seg_idx: usize,
    lat: Option<f64>,
    lon: Option<f64>,
    ele: Option<f64>,
    time_str: Option<String>,
    time_secs: Option<f64>,
    name: Option<String>,
    desc: Option<String>,
    sym: Option<String>,
    extra_std: Vec<(String, String)>,
    extensions: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PointKind {
    TrackPoint,
    Waypoint,
    RoutePoint,
}

pub fn parse_gpx_bytes(
    bytes: &[u8],
    file_name: String,
    file_path: PathBuf,
    file_size: u64,
) -> Result<ActivityDocument> {
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::with_capacity(4096);

    let mut trackpoints: Vec<RawPoint> = Vec::new();
    let mut waypoints: Vec<RawPoint> = Vec::new();
    let mut routepoints: Vec<RawPoint> = Vec::new();
    let mut metadata_entries: Vec<(String, String, bool)> = Vec::new();
    let mut track_names: Vec<String> = Vec::new();
    let mut sport: Option<String> = None;

    let mut current_point: Option<(PointKind, RawPoint)> = None;
    let mut in_metadata = false;
    let mut in_trk = false;
    let mut in_extensions_depth: usize = 0;
    let mut ext_path: Vec<String> = Vec::new();
    let mut current_tag: Option<String> = None;
    let mut track_idx: usize = 0;
    let mut seg_idx: usize = 0;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let full_name = e.name().as_ref().to_string();
                let local = local_name(&full_name).to_string();

                if local == "gpx" {
                    for attr in e.attributes().flatten() {
                        let k = attr.key.as_ref().to_string();
                        if k == "creator" || k == "version" {
                            if let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0) {
                                metadata_entries.push((k, v.to_string(), false));
                            }
                        }
                    }
                } else if in_extensions_depth > 0 {
                    in_extensions_depth += 1;
                    ext_path.push(full_name.clone());
                    // Capture attributes on extension elements too
                    for attr in e.attributes().flatten() {
                        let ak = attr.key.as_ref().to_string();
                        if let Ok(av) = attr.normalized_value(XmlVersion::Implicit1_0) {
                            let key = format!("{}@{}", ext_path.join("/"), ak);
                            if let Some((_, ref mut pt)) = current_point {
                                pt.extensions.push((key, av.to_string()));
                            } else if in_metadata {
                                metadata_entries.push((format!("ext:{}", key), av.to_string(), true));
                            }
                        }
                    }
                } else if local == "extensions" {
                    in_extensions_depth = 1;
                    ext_path.clear();
                } else if local == "metadata" {
                    in_metadata = true;
                } else if local == "trk" {
                    in_trk = true;
                    track_idx += 1;
                    seg_idx = 0;
                } else if local == "trkseg" {
                    seg_idx += 1;
                } else if local == "trkpt" {
                    let (lat, lon) = parse_lat_lon(e);
                    current_point = Some((
                        PointKind::TrackPoint,
                        RawPoint {
                            track_idx,
                            seg_idx,
                            lat,
                            lon,
                            ..Default::default()
                        },
                    ));
                } else if local == "wpt" {
                    let (lat, lon) = parse_lat_lon(e);
                    current_point = Some((
                        PointKind::Waypoint,
                        RawPoint {
                            lat,
                            lon,
                            ..Default::default()
                        },
                    ));
                } else if local == "rtept" {
                    let (lat, lon) = parse_lat_lon(e);
                    current_point = Some((
                        PointKind::RoutePoint,
                        RawPoint {
                            lat,
                            lon,
                            ..Default::default()
                        },
                    ));
                } else {
                    current_tag = Some(local);
                }
            }
            Ok(Event::Empty(ref e)) => {
                let full_name = e.name().as_ref().to_string();
                let local = local_name(&full_name).to_string();
                if in_extensions_depth > 0 {
                    for attr in e.attributes().flatten() {
                        let ak = attr.key.as_ref().to_string();
                        if let Ok(av) = attr.normalized_value(XmlVersion::Implicit1_0) {
                            let mut path = ext_path.clone();
                            path.push(full_name.clone());
                            let key = format!("{}@{}", path.join("/"), ak);
                            if let Some((_, ref mut pt)) = current_point {
                                pt.extensions.push((key, av.to_string()));
                            }
                        }
                    }
                } else if local == "trkpt" {
                    let (lat, lon) = parse_lat_lon(e);
                    trackpoints.push(RawPoint {
                        track_idx,
                        seg_idx,
                        lat,
                        lon,
                        ..Default::default()
                    });
                } else if local == "wpt" {
                    let (lat, lon) = parse_lat_lon(e);
                    waypoints.push(RawPoint {
                        lat,
                        lon,
                        ..Default::default()
                    });
                } else if local == "rtept" {
                    let (lat, lon) = parse_lat_lon(e);
                    routepoints.push(RawPoint {
                        lat,
                        lon,
                        ..Default::default()
                    });
                }
            }
            Ok(Event::Text(ref e)) => {
                let text = e.xml10_content().trim().to_string();
                if text.is_empty() {
                    buf.clear();
                    continue;
                }

                if in_extensions_depth > 0 && !ext_path.is_empty() {
                    let key = compact_ext_key(&ext_path);
                    if let Some((_, ref mut pt)) = current_point {
                        pt.extensions.push((key, text));
                    } else if in_metadata || in_trk {
                        metadata_entries.push((format!("ext:{}", key), text, true));
                    }
                } else if let Some((_, ref mut pt)) = current_point {
                    if let Some(ref tag) = current_tag {
                        match tag.as_str() {
                            "ele" => pt.ele = text.parse::<f64>().ok(),
                            "time" => {
                                pt.time_secs = parse_iso8601(&text);
                                pt.time_str = Some(text);
                            }
                            "name" => pt.name = Some(text),
                            "desc" => pt.desc = Some(text),
                            "sym" => pt.sym = Some(text),
                            other => pt.extra_std.push((other.to_string(), text)),
                        }
                    }
                } else if in_metadata {
                    if let Some(ref tag) = current_tag {
                        metadata_entries.push((tag.clone(), text, false));
                    }
                } else if in_trk {
                    if let Some(ref tag) = current_tag {
                        match tag.as_str() {
                            "name" => {
                                track_names.push(text.clone());
                                metadata_entries.push(("track_name".to_string(), text, false));
                            }
                            "type" => {
                                sport = Some(text.clone());
                                metadata_entries.push(("sport/type".to_string(), text, false));
                            }
                            "desc" => {
                                metadata_entries.push(("track_desc".to_string(), text, false));
                            }
                            _ => {}
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let full_name = e.name().as_ref().to_string();
                let local = local_name(&full_name);

                if in_extensions_depth > 0 {
                    in_extensions_depth -= 1;
                    if !ext_path.is_empty() {
                        ext_path.pop();
                    }
                } else if local == "metadata" {
                    in_metadata = false;
                } else if local == "trk" {
                    in_trk = false;
                } else if local == "trkpt" || local == "wpt" || local == "rtept" {
                    if let Some((kind, pt)) = current_point.take() {
                        match kind {
                            PointKind::TrackPoint => trackpoints.push(pt),
                            PointKind::Waypoint => waypoints.push(pt),
                            PointKind::RoutePoint => routepoints.push(pt),
                        }
                    }
                }
                current_tag = None;
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(e).with_context(|| {
                    format!(
                        "Error al parsear XML GPX en byte {}",
                        reader.error_position()
                    )
                });
            }
            _ => {}
        }
        buf.clear();
    }

    // Discover all unique extension keys and extra standard keys across trackpoints
    let mut ext_keys_order: Vec<String> = Vec::new();
    let mut ext_counts: HashMap<String, usize> = HashMap::new();
    let mut extra_std_keys: Vec<String> = Vec::new();

    for pt in &trackpoints {
        for (k, _) in &pt.extra_std {
            if !extra_std_keys.contains(k) {
                extra_std_keys.push(k.clone());
            }
        }
        for (k, _) in &pt.extensions {
            *ext_counts.entry(k.clone()).or_insert(0) += 1;
            if !ext_keys_order.contains(k) {
                ext_keys_order.push(k.clone());
            }
        }
    }

    // Build trackpoints table + unified TrackPoint vector
    let mut columns = vec![
        ColumnDef {
            name: "time".into(),
            units: "".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "elapsed".into(),
            units: "s".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "lat".into(),
            units: "deg".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "lon".into(),
            units: "deg".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "elevation".into(),
            units: "m".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "distance".into(),
            units: "m".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "speed".into(),
            units: "km/h".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "grade".into(),
            units: "%".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "segment".into(),
            units: "".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
    ];

    let extra_std_offset = columns.len();
    for k in &extra_std_keys {
        columns.push(ColumnDef {
            name: k.clone(),
            units: "".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        });
    }

    let ext_offset = columns.len();
    for k in &ext_keys_order {
        columns.push(ColumnDef {
            name: k.clone(),
            units: guess_gpx_ext_unit(k).into(),
            is_extension: true,
            dev_data_index: None,
            field_def_num: None,
        });
    }

    let mut rows: Vec<DataRow> = Vec::with_capacity(trackpoints.len());
    let mut track: Vec<TrackPoint> = Vec::with_capacity(trackpoints.len());
    let mut extra_series_raw: BTreeMap<String, Vec<(usize, f64)>> = BTreeMap::new();

    let first_ts = trackpoints.iter().find_map(|p| p.time_secs);
    let first_ts_str = trackpoints.iter().find_map(|p| p.time_str.clone());
    let mut cum_dist_m = 0.0;
    let mut prev_pos: Option<(f64, f64, Option<f64>, Option<f64>)> = None;

    for (idx, pt) in trackpoints.iter().enumerate() {
        let elapsed = match (first_ts, pt.time_secs) {
            (Some(start), Some(cur)) => (cur - start).max(0.0),
            _ => idx as f64,
        };

        let mut speed_kmh = None;
        let mut grade_pct = None;

        if let (Some(lat), Some(lon)) = (pt.lat, pt.lon) {
            if let Some((plat, plon, pele, pts)) = prev_pos {
                let seg_dist = haversine_m(plat, plon, lat, lon);
                cum_dist_m += seg_dist;
                if let (Some(t1), Some(t2)) = (pts, pt.time_secs) {
                    let dt = t2 - t1;
                    if dt > 0.0 {
                        let spd = (seg_dist / dt) * 3.6;
                        if spd < 180.0 {
                            speed_kmh = Some(spd);
                        }
                    }
                }
                if let (Some(e1), Some(e2)) = (pele, pt.ele) {
                    if seg_dist > 1.0 {
                        grade_pct = Some(((e2 - e1) / seg_dist) * 100.0);
                    }
                }
            }
            prev_pos = Some((lat, lon, pt.ele, pt.time_secs));
        }

        let mut values = vec![CellValue::Empty; columns.len()];
        if let Some(ts) = pt.time_secs {
            values[0] = CellValue::Timestamp {
                epoch_secs: ts,
                formatted: pt.time_str.clone().unwrap_or_default(),
            };
        } else if let Some(ref s) = pt.time_str {
            values[0] = CellValue::Text(s.clone());
        }
        values[1] = CellValue::Float(elapsed);
        if let Some(lat) = pt.lat {
            values[2] = CellValue::Float(lat);
        }
        if let Some(lon) = pt.lon {
            values[3] = CellValue::Float(lon);
        }
        if let Some(ele) = pt.ele {
            values[4] = CellValue::Float(ele);
        }
        values[5] = CellValue::Float(cum_dist_m);
        if let Some(spd) = speed_kmh {
            values[6] = CellValue::Float(spd);
        }
        if let Some(gr) = grade_pct {
            values[7] = CellValue::Float(gr);
        }
        values[8] = CellValue::Int(pt.seg_idx as i64);

        for (k, v) in &pt.extra_std {
            if let Some(pos) = extra_std_keys.iter().position(|x| x == k) {
                values[extra_std_offset + pos] = parse_cell_value(v);
            }
        }

        let mut hr = None;
        let mut power = None;
        let mut cadence = None;
        let mut temp = None;

        for (k, v) in &pt.extensions {
            if let Some(pos) = ext_keys_order.iter().position(|x| x == k) {
                let cell = parse_cell_value(v);
                if let Some(num) = cell.as_f64() {
                    let lower = local_name(k).to_ascii_lowercase();
                    match lower.as_str() {
                        "hr" | "heartrate" | "heart_rate" => hr = Some(num),
                        "power" | "watts" => power = Some(num),
                        "cad" | "cadence" => cadence = Some(num),
                        "atemp" | "temp" | "temperature" => temp = Some(num),
                        _ => {
                            let unit = guess_gpx_ext_unit(k);
                            let label = if unit.is_empty() {
                                k.clone()
                            } else {
                                format!("{} [{}]", k, unit)
                            };
                            extra_series_raw.entry(label).or_default().push((idx, num));
                        }
                    }
                }
                values[ext_offset + pos] = cell;
            }
        }

        track.push(TrackPoint {
            record_row_idx: idx,
            elapsed_secs: elapsed,
            timestamp_secs: pt.time_secs,
            distance_m: cum_dist_m,
            lat: pt.lat,
            lon: pt.lon,
            altitude_m: pt.ele,
            speed_kmh,
            heart_rate: hr,
            power,
            cadence,
            temperature: temp,
        });

        rows.push(DataRow {
            row_index: idx,
            timestamp_secs: pt.time_secs,
            elapsed_secs: Some(elapsed),
            distance_m: Some(cum_dist_m),
            lat_deg: pt.lat,
            lon_deg: pt.lon,
            values,
        });
    }

    let mut tables = Vec::new();
    let primary_table_idx = if !rows.is_empty() {
        tables.push(DataTable {
            name: "trackpoints".to_string(),
            columns,
            rows,
        });
        Some(0)
    } else {
        None
    };

    if !waypoints.is_empty() {
        tables.push(build_aux_points_table("waypoints", &waypoints));
    }
    if !routepoints.is_empty() {
        tables.push(build_aux_points_table("routepoints", &routepoints));
    }
    if !metadata_entries.is_empty() {
        tables.push(build_metadata_table(&metadata_entries));
    }

    // Build dense extra_series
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

    let developer_fields: Vec<DeveloperFieldInfo> = ext_keys_order
        .iter()
        .map(|k| DeveloperFieldInfo {
            name: k.clone(),
            units: guess_gpx_ext_unit(k).to_string(),
            source_label: "GPX <extensions>".to_string(),
            developer_data_index: None,
            field_def_num: None,
            native_mesg_num: Some("trkpt".to_string()),
            sample_count: ext_counts.get(k).copied().unwrap_or(0),
        })
        .collect();

    let total_messages = tables.iter().map(|t| t.rows.len()).sum();
    let gps_points = track
        .iter()
        .filter(|p| p.lat.is_some() && p.lon.is_some())
        .count();

    let mut summary = ActivitySummary {
        sport,
        start_time_str: first_ts_str,
        duration_secs: track.last().map(|p| p.elapsed_secs),
        total_distance_m: track.last().map(|p| p.distance_m),
        total_records: track.len(),
        total_messages,
        gps_points,
        extension_fields_count: developer_fields.len(),
        ..Default::default()
    };
    fill_track_summary_fallbacks(&mut summary, &track);

    let bounds = compute_bounds(&track);

    Ok(ActivityDocument {
        file_name,
        file_path,
        file_size,
        format: FileFormat::Gpx,
        parse_time_ms: 0.0,
        warnings: Vec::new(),
        summary,
        tables,
        primary_table_idx,
        developer_fields,
        track,
        extra_series,
        laps: Vec::new(),
        bounds,
    })
}

fn build_aux_points_table(name: &str, pts: &[RawPoint]) -> DataTable {
    let mut ext_keys: Vec<String> = Vec::new();
    for pt in pts {
        for (k, _) in &pt.extensions {
            if !ext_keys.contains(k) {
                ext_keys.push(k.clone());
            }
        }
    }

    let mut columns = vec![
        ColumnDef {
            name: "name".into(),
            units: "".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "lat".into(),
            units: "deg".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "lon".into(),
            units: "deg".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "elevation".into(),
            units: "m".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "desc".into(),
            units: "".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "sym".into(),
            units: "".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
    ];
    let ext_offset = columns.len();
    for k in &ext_keys {
        columns.push(ColumnDef {
            name: k.clone(),
            units: guess_gpx_ext_unit(k).into(),
            is_extension: true,
            dev_data_index: None,
            field_def_num: None,
        });
    }

    let rows = pts
        .iter()
        .enumerate()
        .map(|(i, pt)| {
            let mut values = vec![CellValue::Empty; columns.len()];
            if let Some(ref s) = pt.name {
                values[0] = CellValue::Text(s.clone());
            }
            if let Some(lat) = pt.lat {
                values[1] = CellValue::Float(lat);
            }
            if let Some(lon) = pt.lon {
                values[2] = CellValue::Float(lon);
            }
            if let Some(ele) = pt.ele {
                values[3] = CellValue::Float(ele);
            }
            if let Some(ref s) = pt.desc {
                values[4] = CellValue::Text(s.clone());
            }
            if let Some(ref s) = pt.sym {
                values[5] = CellValue::Text(s.clone());
            }
            for (k, v) in &pt.extensions {
                if let Some(pos) = ext_keys.iter().position(|x| x == k) {
                    values[ext_offset + pos] = parse_cell_value(v);
                }
            }
            DataRow {
                row_index: i,
                timestamp_secs: pt.time_secs,
                elapsed_secs: None,
                distance_m: None,
                lat_deg: pt.lat,
                lon_deg: pt.lon,
                values,
            }
        })
        .collect();

    DataTable {
        name: name.to_string(),
        columns,
        rows,
    }
}

fn build_metadata_table(entries: &[(String, String, bool)]) -> DataTable {
    let columns = vec![
        ColumnDef {
            name: "key".into(),
            units: "".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "value".into(),
            units: "".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
        ColumnDef {
            name: "source".into(),
            units: "".into(),
            is_extension: false,
            dev_data_index: None,
            field_def_num: None,
        },
    ];
    let rows = entries
        .iter()
        .enumerate()
        .map(|(i, (k, v, is_ext))| DataRow {
            row_index: i,
            timestamp_secs: None,
            elapsed_secs: None,
            distance_m: None,
            lat_deg: None,
            lon_deg: None,
            values: vec![
                CellValue::Text(k.clone()),
                CellValue::Text(v.clone()),
                CellValue::Text(if *is_ext { "extension" } else { "standard" }.to_string()),
            ],
        })
        .collect();
    DataTable {
        name: "metadata".to_string(),
        columns,
        rows,
    }
}

fn parse_lat_lon(e: &BytesStart<'_>) -> (Option<f64>, Option<f64>) {
    let mut lat = None;
    let mut lon = None;
    for attr in e.attributes().flatten() {
        let key = attr.key.as_ref();
        if key == "lat" {
            if let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0) {
                lat = v.parse::<f64>().ok();
            }
        } else if key == "lon" {
            if let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0) {
                lon = v.parse::<f64>().ok();
            }
        }
    }
    (lat, lon)
}

fn parse_iso8601(s: &str) -> Option<f64> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|dt| dt.timestamp() as f64 + (dt.timestamp_subsec_millis() as f64 / 1000.0))
}

fn local_name(full: &str) -> &str {
    full.rsplit(':').next().unwrap_or(full)
}

fn compact_ext_key(path: &[String]) -> String {
    if path.len() == 1 {
        path[0].clone()
    } else if path.len() >= 2 && local_name(&path[0]).eq_ignore_ascii_case("TrackPointExtension") {
        path[1..].join("/")
    } else {
        path.join("/")
    }
}

fn parse_cell_value(s: &str) -> CellValue {
    if let Ok(i) = s.parse::<i64>() {
        CellValue::Int(i)
    } else if let Ok(f) = s.parse::<f64>() {
        if f.is_finite() {
            CellValue::Float(f)
        } else {
            CellValue::Text(s.to_string())
        }
    } else {
        CellValue::Text(s.to_string())
    }
}

fn guess_gpx_ext_unit(key: &str) -> &'static str {
    match local_name(key).to_ascii_lowercase().as_str() {
        "hr" | "heartrate" | "heart_rate" => "bpm",
        "cad" | "cadence" => "rpm",
        "power" | "watts" => "W",
        "atemp" | "temp" | "temperature" => "°C",
        "speed" => "m/s",
        "distance" => "m",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gpx_with_standard_and_custom_extensions() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="TestUnit"
  xmlns="http://www.topografix.com/GPX/1/1"
  xmlns:gpxtpx="http://www.garmin.com/xmlschemas/TrackPointExtension/v1">
  <metadata>
    <name>Morning Ride</name>
  </metadata>
  <wpt lat="-34.6037" lon="-58.3816">
    <ele>25.0</ele>
    <name>Obelisco</name>
  </wpt>
  <trk>
    <name>Ride 1</name>
    <type>cycling</type>
    <trkseg>
      <trkpt lat="-34.6037" lon="-58.3816">
        <ele>25.0</ele>
        <time>2026-01-01T10:00:00Z</time>
        <extensions>
          <power>210</power>
          <WPrimePct>98.5</WPrimePct>
          <gpxtpx:TrackPointExtension>
            <gpxtpx:hr>142</gpxtpx:hr>
            <gpxtpx:cad>88</gpxtpx:cad>
            <gpxtpx:atemp>21.5</gpxtpx:atemp>
          </gpxtpx:TrackPointExtension>
        </extensions>
      </trkpt>
      <trkpt lat="-34.6027" lon="-58.3816">
        <ele>28.0</ele>
        <time>2026-01-01T10:00:15Z</time>
        <extensions>
          <power>260</power>
          <WPrimePct>94.0</WPrimePct>
          <gpxtpx:TrackPointExtension>
            <gpxtpx:hr>156</gpxtpx:hr>
            <gpxtpx:cad>92</gpxtpx:cad>
            <gpxtpx:atemp>21.5</gpxtpx:atemp>
          </gpxtpx:TrackPointExtension>
        </extensions>
      </trkpt>
    </trkseg>
  </trk>
</gpx>"#;

        let doc = parse_gpx_bytes(
            xml,
            "test.gpx".to_string(),
            PathBuf::from("test.gpx"),
            xml.len() as u64,
        )
        .expect("GPX should parse");

        assert_eq!(doc.format, FileFormat::Gpx);
        assert_eq!(doc.track.len(), 2);
        assert_eq!(doc.summary.sport.as_deref(), Some("cycling"));
        assert!(doc.summary.total_distance_m.unwrap() > 100.0);
        assert_eq!(doc.track[0].heart_rate, Some(142.0));
        assert_eq!(doc.track[1].power, Some(260.0));
        assert_eq!(doc.track[0].cadence, Some(88.0));
        assert_eq!(doc.track[0].temperature, Some(21.5));

        // Custom numeric extension should be available as a plottable extra_series
        assert!(doc.extra_series.contains_key("WPrimePct"));
        assert_eq!(doc.extra_series["WPrimePct"], vec![Some(98.5), Some(94.0)]);

        // Tables: trackpoints, waypoints, metadata
        assert!(doc.tables.iter().any(|t| t.name == "trackpoints"));
        assert!(doc.tables.iter().any(|t| t.name == "waypoints"));
        assert!(doc.tables.iter().any(|t| t.name == "metadata"));

        // Nearest lookups
        assert_eq!(doc.nearest_track_idx_by_elapsed(14.0), Some(1));
        assert_eq!(doc.nearest_track_idx_by_elapsed(2.0), Some(0));
        assert_eq!(doc.nearest_track_idx_by_geo(-34.6028, -58.3816), Some(1));

        // CSV export
        let csv = doc.tables[0].to_csv();
        assert!(csv.contains("WPrimePct"));
        assert!(csv.contains("98.5"));
    }
}

