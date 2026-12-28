use std::fmt::Write as _;

use chrono::{DateTime, SecondsFormat, Utc};

use crate::model::{ActivityDocument, TrackPoint};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Gpx,
    Tcx,
    Csv,
    GeoJson,
    Kml,
}

impl ExportFormat {
    pub fn label(self) -> &'static str {
        match self {
            ExportFormat::Gpx => "GPX 1.1 (.gpx)",
            ExportFormat::Tcx => "TCX — Garmin Training Center (.tcx)",
            ExportFormat::Csv => "CSV — Registros (.csv)",
            ExportFormat::GeoJson => "GeoJSON (.geojson)",
            ExportFormat::Kml => "KML — Google Earth (.kml)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Gpx => "gpx",
            ExportFormat::Tcx => "tcx",
            ExportFormat::Csv => "csv",
            ExportFormat::GeoJson => "geojson",
            ExportFormat::Kml => "kml",
        }
    }

    pub fn filter_name(self) -> &'static str {
        match self {
            ExportFormat::Gpx => "GPX files",
            ExportFormat::Tcx => "TCX files",
            ExportFormat::Csv => "CSV files",
            ExportFormat::GeoJson => "GeoJSON files",
            ExportFormat::Kml => "KML files",
        }
    }

    pub fn all() -> [ExportFormat; 5] {
        [
            ExportFormat::Gpx,
            ExportFormat::Tcx,
            ExportFormat::Csv,
            ExportFormat::GeoJson,
            ExportFormat::Kml,
        ]
    }
}

/// Export either the full activity (`range = None`) or a selected trackpoint range (`Some((start, end))` inclusive).
pub fn export_activity(
    doc: &ActivityDocument,
    format: ExportFormat,
    range: Option<(usize, usize)>,
) -> String {
    let (start, end) = normalized_range(doc, range);
    match format {
        ExportFormat::Gpx => export_gpx(doc, start, end),
        ExportFormat::Tcx => export_tcx(doc, start, end),
        ExportFormat::Csv => export_csv(doc, start, end),
        ExportFormat::GeoJson => export_geojson(doc, start, end),
        ExportFormat::Kml => export_kml(doc, start, end),
    }
}

fn normalized_range(doc: &ActivityDocument, range: Option<(usize, usize)>) -> (usize, usize) {
    if doc.track.is_empty() {
        return (0, 0);
    }
    let last = doc.track.len() - 1;
    match range {
        Some((a, b)) => {
            let lo = a.min(b).min(last);
            let hi = a.max(b).min(last);
            (lo, hi)
        }
        None => (0, last),
    }
}

fn format_iso_utc(epoch_secs: f64) -> Option<String> {
    if !epoch_secs.is_finite() {
        return None;
    }
    let secs = epoch_secs.trunc() as i64;
    let nanos = ((epoch_secs.fract().abs()) * 1_000_000_000.0).round() as u32;
    let dt = DateTime::<Utc>::from_timestamp(secs, nanos.min(999_999_999))?;
    Some(dt.to_rfc3339_opts(SecondsFormat::Secs, true))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn sanitize_xml_tag(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for (i, ch) in name.chars().enumerate() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            if i == 0 && !ch.is_ascii_alphabetic() && ch != '_' {
                out.push('_');
            }
            out.push(ch);
        } else if ch == ' ' || ch == '.' || ch == '/' {
            out.push('_');
        }
    }
    if out.is_empty() {
        "field".to_string()
    } else {
        out
    }
}

fn export_gpx(doc: &ActivityDocument, start: usize, end: usize) -> String {
    let mut out = String::with_capacity(64 * 1024);
    out.push_str(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="Activity File Viewer"
  xmlns="http://www.topografix.com/GPX/1/1"
  xmlns:gpxtpx="http://www.garmin.com/xmlschemas/TrackPointExtension/v1"
  xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
"#,
    );

    let name = xml_escape(&doc.file_name);
    let _ = writeln!(out, "  <metadata>\n    <name>{}</name>", name);
    if let Some(first_ts) = doc.track.get(start).and_then(|p| p.timestamp_secs).and_then(format_iso_utc) {
        let _ = writeln!(out, "    <time>{}</time>", first_ts);
    }
    out.push_str("  </metadata>\n  <trk>\n");
    let _ = writeln!(out, "    <name>{}</name>", name);
    if let Some(ref sport) = doc.summary.sport {
        let _ = writeln!(out, "    <type>{}</type>", xml_escape(sport));
    }
    out.push_str("    <trkseg>\n");

    if !doc.track.is_empty() {
        let extra_keys: Vec<(String, String)> = doc
            .extra_series
            .keys()
            .map(|k| {
                let clean = k.split(" [").next().unwrap_or(k);
                (k.clone(), sanitize_xml_tag(clean))
            })
            .collect();

        for i in start..=end {
            let pt = &doc.track[i];
            let (Some(lat), Some(lon)) = (pt.lat, pt.lon) else {
                continue;
            };
            let _ = writeln!(out, "      <trkpt lat=\"{:.7}\" lon=\"{:.7}\">", lat, lon);
            if let Some(ele) = pt.altitude_m {
                let _ = writeln!(out, "        <ele>{:.2}</ele>", ele);
            }
            if let Some(ts) = pt.timestamp_secs.and_then(format_iso_utc) {
                let _ = writeln!(out, "        <time>{}</time>", ts);
            }

            let has_tpx = pt.heart_rate.is_some() || pt.cadence.is_some() || pt.temperature.is_some();
            let has_extra = extra_keys.iter().any(|(k, _)| {
                doc.extra_series
                    .get(k)
                    .and_then(|v| v.get(i))
                    .and_then(|x| *x)
                    .is_some()
            });

            if pt.power.is_some() || has_tpx || has_extra {
                out.push_str("        <extensions>\n");
                if let Some(pwr) = pt.power {
                    let _ = writeln!(out, "          <power>{:.0}</power>", pwr);
                }
                if has_tpx {
                    out.push_str("          <gpxtpx:TrackPointExtension>\n");
                    if let Some(temp) = pt.temperature {
                        let _ = writeln!(out, "            <gpxtpx:atemp>{:.1}</gpxtpx:atemp>", temp);
                    }
                    if let Some(hr) = pt.heart_rate {
                        let _ = writeln!(out, "            <gpxtpx:hr>{:.0}</gpxtpx:hr>", hr);
                    }
                    if let Some(cad) = pt.cadence {
                        let _ = writeln!(out, "            <gpxtpx:cad>{:.0}</gpxtpx:cad>", cad);
                    }
                    out.push_str("          </gpxtpx:TrackPointExtension>\n");
                }
                for (orig_key, tag) in &extra_keys {
                    if let Some(val) = doc
                        .extra_series
                        .get(orig_key)
                        .and_then(|v| v.get(i))
                        .and_then(|x| *x)
                    {
                        let _ = writeln!(out, "          <{}>{:.4}</{}>", tag, val, tag);
                    }
                }
                out.push_str("        </extensions>\n");
            }
            out.push_str("      </trkpt>\n");
        }
    }

    out.push_str("    </trkseg>\n  </trk>\n</gpx>\n");
    out
}

fn export_tcx(doc: &ActivityDocument, start: usize, end: usize) -> String {
    let mut out = String::with_capacity(64 * 1024);
    let sport = match doc.summary.sport.as_deref().map(|s| s.to_ascii_lowercase()) {
        Some(ref s) if s.contains("cycl") || s.contains("bik") => "Biking",
        Some(ref s) if s.contains("run") => "Running",
        _ => "Other",
    };

    out.push_str(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<TrainingCenterDatabase
  xmlns="http://www.garmin.com/xmlschemas/TrainingCenterDatabase/v2"
  xmlns:ns3="http://www.garmin.com/xmlschemas/ActivityExtension/v2">
  <Activities>
"#,
    );
    let _ = writeln!(out, "    <Activity Sport=\"{}\">", sport);

    let start_iso = doc
        .track
        .get(start)
        .and_then(|p| p.timestamp_secs)
        .and_then(format_iso_utc)
        .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string());

    let _ = writeln!(out, "      <Id>{}</Id>", start_iso);

    let (total_time, total_dist) = if !doc.track.is_empty() {
        let p0 = &doc.track[start];
        let p1 = &doc.track[end];
        (
            (p1.elapsed_secs - p0.elapsed_secs).max(0.0),
            (p1.distance_m - p0.distance_m).max(0.0),
        )
    } else {
        (0.0, 0.0)
    };

    let _ = writeln!(out, "      <Lap StartTime=\"{}\">", start_iso);
    let _ = writeln!(out, "        <TotalTimeSeconds>{:.2}</TotalTimeSeconds>", total_time);
    let _ = writeln!(out, "        <DistanceMeters>{:.2}</DistanceMeters>", total_dist);
    out.push_str("        <Intensity>Active</Intensity>\n");
    out.push_str("        <TriggerMethod>Manual</TriggerMethod>\n");
    out.push_str("        <Track>\n");

    if !doc.track.is_empty() {
        let base_dist = doc.track[start].distance_m;
        for pt in &doc.track[start..=end] {
            out.push_str("          <Trackpoint>\n");
            if let Some(ts) = pt.timestamp_secs.and_then(format_iso_utc) {
                let _ = writeln!(out, "            <Time>{}</Time>", ts);
            }
            if let (Some(lat), Some(lon)) = (pt.lat, pt.lon) {
                out.push_str("            <Position>\n");
                let _ = writeln!(out, "              <LatitudeDegrees>{:.7}</LatitudeDegrees>", lat);
                let _ = writeln!(out, "              <LongitudeDegrees>{:.7}</LongitudeDegrees>", lon);
                out.push_str("            </Position>\n");
            }
            if let Some(ele) = pt.altitude_m {
                let _ = writeln!(out, "            <AltitudeMeters>{:.2}</AltitudeMeters>", ele);
            }
            let rel_dist = (pt.distance_m - base_dist).max(0.0);
            let _ = writeln!(out, "            <DistanceMeters>{:.2}</DistanceMeters>", rel_dist);
            if let Some(hr) = pt.heart_rate {
                let _ = writeln!(
                    out,
                    "            <HeartRateBpm><Value>{:.0}</Value></HeartRateBpm>",
                    hr
                );
            }
            if let Some(cad) = pt.cadence {
                let _ = writeln!(out, "            <Cadence>{:.0}</Cadence>", cad);
            }
            if pt.speed_kmh.is_some() || pt.power.is_some() {
                out.push_str("            <Extensions>\n              <ns3:TPX>\n");
                if let Some(spd) = pt.speed_kmh {
                    let _ = writeln!(out, "                <ns3:Speed>{:.3}</ns3:Speed>", spd / 3.6);
                }
                if let Some(pwr) = pt.power {
                    let _ = writeln!(out, "                <ns3:Watts>{:.0}</ns3:Watts>", pwr);
                }
                out.push_str("              </ns3:TPX>\n            </Extensions>\n");
            }
            out.push_str("          </Trackpoint>\n");
        }
    }

    out.push_str("        </Track>\n      </Lap>\n    </Activity>\n  </Activities>\n</TrainingCenterDatabase>\n");
    out
}

fn export_csv(doc: &ActivityDocument, start: usize, end: usize) -> String {
    if let Some(p_idx) = doc.primary_table_idx {
        if let Some(table) = doc.tables.get(p_idx) {
            if !doc.track.is_empty() {
                let row_start = doc.track[start].record_row_idx;
                let row_end = doc.track[end].record_row_idx;
                return table.to_csv_range(row_start, row_end);
            }
            return table.to_csv();
        }
    }

    // Fallback CSV built directly from TrackPoint
    let mut out = String::from(
        "index,elapsed_s,distance_m,lat,lon,altitude_m,speed_kmh,heart_rate,power,cadence,temperature\n",
    );
    if !doc.track.is_empty() {
        for (idx, pt) in doc.track[start..=end].iter().enumerate() {
            let _ = writeln!(
                out,
                "{},{:.2},{:.2},{},{},{},{},{},{},{},{}",
                start + idx,
                pt.elapsed_secs,
                pt.distance_m,
                opt_fmt(pt.lat, 7),
                opt_fmt(pt.lon, 7),
                opt_fmt(pt.altitude_m, 2),
                opt_fmt(pt.speed_kmh, 2),
                opt_fmt(pt.heart_rate, 0),
                opt_fmt(pt.power, 0),
                opt_fmt(pt.cadence, 0),
                opt_fmt(pt.temperature, 1),
            );
        }
    }
    out
}

fn opt_fmt(v: Option<f64>, prec: usize) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{:.*}", prec, x),
        _ => String::new(),
    }
}

fn export_geojson(doc: &ActivityDocument, start: usize, end: usize) -> String {
    let coords: Vec<&TrackPoint> = if doc.track.is_empty() {
        Vec::new()
    } else {
        doc.track[start..=end]
            .iter()
            .filter(|p| p.lat.is_some() && p.lon.is_some())
            .collect()
    };

    let mut out = String::with_capacity(32 * 1024);
    out.push_str("{\n  \"type\": \"FeatureCollection\",\n  \"features\": [\n");
    out.push_str("    {\n      \"type\": \"Feature\",\n      \"properties\": {\n");
    let _ = writeln!(
        out,
        "        \"name\": \"{}\",",
        doc.file_name.replace('\\', "\\\\").replace('"', "\\\"")
    );
    if let Some(ref sport) = doc.summary.sport {
        let _ = writeln!(
            out,
            "        \"sport\": \"{}\",",
            sport.replace('\\', "\\\\").replace('"', "\\\"")
        );
    }
    let _ = writeln!(out, "        \"points\": {}", coords.len());
    out.push_str("      },\n      \"geometry\": {\n        \"type\": \"LineString\",\n        \"coordinates\": [\n");

    for (idx, pt) in coords.iter().enumerate() {
        let lat = pt.lat.unwrap();
        let lon = pt.lon.unwrap();
        let comma = if idx + 1 < coords.len() { "," } else { "" };
        if let Some(ele) = pt.altitude_m {
            let _ = writeln!(out, "          [{:.7}, {:.7}, {:.2}]{}", lon, lat, ele, comma);
        } else {
            let _ = writeln!(out, "          [{:.7}, {:.7}]{}", lon, lat, comma);
        }
    }

    out.push_str("        ]\n      }\n    }\n  ]\n}\n");
    out
}

fn export_kml(doc: &ActivityDocument, start: usize, end: usize) -> String {
    let coords: Vec<&TrackPoint> = if doc.track.is_empty() {
        Vec::new()
    } else {
        doc.track[start..=end]
            .iter()
            .filter(|p| p.lat.is_some() && p.lon.is_some())
            .collect()
    };

    let mut out = String::with_capacity(32 * 1024);
    out.push_str(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<kml xmlns="http://www.opengis.net/kml/2.2">
  <Document>
"#,
    );
    let _ = writeln!(out, "    <name>{}</name>", xml_escape(&doc.file_name));
    out.push_str(
        r#"    <Style id="trackStyle">
      <LineStyle>
        <color>ff1673f9</color>
        <width>4</width>
      </LineStyle>
    </Style>
    <Placemark>
      <name>Track</name>
      <styleUrl>#trackStyle</styleUrl>
      <LineString>
        <tessellate>1</tessellate>
        <coordinates>
"#,
    );
    for pt in &coords {
        let lat = pt.lat.unwrap();
        let lon = pt.lon.unwrap();
        let ele = pt.altitude_m.unwrap_or(0.0);
        let _ = writeln!(out, "          {:.7},{:.7},{:.2}", lon, lat, ele);
    }
    out.push_str("        </coordinates>\n      </LineString>\n    </Placemark>\n");

    if let Some(first) = coords.first() {
        let _ = writeln!(
            out,
            "    <Placemark><name>Inicio</name><Point><coordinates>{:.7},{:.7},{:.2}</coordinates></Point></Placemark>",
            first.lon.unwrap(),
            first.lat.unwrap(),
            first.altitude_m.unwrap_or(0.0)
        );
    }
    if let Some(last) = coords.last() {
        let _ = writeln!(
            out,
            "    <Placemark><name>Fin</name><Point><coordinates>{:.7},{:.7},{:.2}</coordinates></Point></Placemark>",
            last.lon.unwrap(),
            last.lat.unwrap(),
            last.altitude_m.unwrap_or(0.0)
        );
    }

    out.push_str("  </Document>\n</kml>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::gpx::parse_gpx_bytes;
    use std::path::PathBuf;

    #[test]
    fn exports_all_formats_full_and_section() {
        let sample = br#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="Test" xmlns="http://www.topografix.com/GPX/1/1" xmlns:gpxtpx="http://www.garmin.com/xmlschemas/TrackPointExtension/v1">
  <trk>
    <name>Test Ride</name>
    <trkseg>
      <trkpt lat="-34.6000" lon="-58.3800"><ele>25</ele><time>2026-01-01T10:00:00Z</time><extensions><power>200</power><gpxtpx:TrackPointExtension><gpxtpx:hr>140</gpxtpx:hr><gpxtpx:cad>85</gpxtpx:cad></gpxtpx:TrackPointExtension></extensions></trkpt>
      <trkpt lat="-34.6010" lon="-58.3810"><ele>30</ele><time>2026-01-01T10:00:10Z</time><extensions><power>250</power><gpxtpx:TrackPointExtension><gpxtpx:hr>150</gpxtpx:hr><gpxtpx:cad>90</gpxtpx:cad></gpxtpx:TrackPointExtension></extensions></trkpt>
      <trkpt lat="-34.6020" lon="-58.3820"><ele>28</ele><time>2026-01-01T10:00:20Z</time><extensions><power>220</power><gpxtpx:TrackPointExtension><gpxtpx:hr>145</gpxtpx:hr><gpxtpx:cad>88</gpxtpx:cad></gpxtpx:TrackPointExtension></extensions></trkpt>
    </trkseg>
  </trk>
</gpx>"#;
        let doc = parse_gpx_bytes(
            sample,
            "test.gpx".to_string(),
            PathBuf::from("test.gpx"),
            sample.len() as u64,
        )
        .expect("parse gpx");

        let gpx = export_activity(&doc, ExportFormat::Gpx, Some((1, 2)));
        assert!(gpx.contains("<trkpt"));
        assert!(gpx.contains("<power>250</power>"));
        assert!(!gpx.contains("<power>200</power>"));

        let tcx = export_activity(&doc, ExportFormat::Tcx, None);
        assert!(tcx.contains("<TrainingCenterDatabase"));
        assert!(tcx.contains("<ns3:Watts>250</ns3:Watts>"));

        let geojson = export_activity(&doc, ExportFormat::GeoJson, Some((0, 1)));
        assert!(geojson.contains("\"LineString\""));
        assert!(geojson.contains("\"points\": 2"));

        let kml = export_activity(&doc, ExportFormat::Kml, None);
        assert!(kml.contains("<kml"));
        assert!(kml.contains("<LineString>"));

        let csv = export_activity(&doc, ExportFormat::Csv, Some((1, 2)));
        assert_eq!(csv.lines().count(), 3); // header + 2 rows
    }
}
