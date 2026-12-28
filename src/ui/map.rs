use std::cell::Cell;

use eframe::egui::{self, Color32, Pos2, Stroke, Ui};
use walkers::{HttpTiles, Map, MapMemory, Plugin, Position, Projector, lat_lon, sources};

use crate::model::{ActivityDocument, GeoBounds};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapColorMode {
    Solid,
    Speed,
    HeartRate,
    Power,
    Elevation,
}

impl MapColorMode {
    pub fn label(self) -> &'static str {
        match self {
            MapColorMode::Solid => "Sólido",
            MapColorMode::Speed => "Velocidad",
            MapColorMode::HeartRate => "Frec. Cardíaca",
            MapColorMode::Power => "Potencia",
            MapColorMode::Elevation => "Elevación",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BasemapStyle {
    OpenStreetMap,
    OpenTopoMap,
}

impl BasemapStyle {
    pub fn label(self) -> &'static str {
        match self {
            BasemapStyle::OpenStreetMap => "OSM",
            BasemapStyle::OpenTopoMap => "Topo",
        }
    }
}

pub struct MapState {
    pub memory: MapMemory,
    pub tiles_osm: HttpTiles,
    pub tiles_topo: HttpTiles,
    pub basemap: BasemapStyle,
    pub color_mode: MapColorMode,
    pub follow_selected: bool,
    pub needs_fit: bool,
}

impl MapState {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            memory: MapMemory::default(),
            tiles_osm: HttpTiles::new(sources::OpenStreetMap, ctx.clone()),
            tiles_topo: HttpTiles::new(sources::OpenTopoMap(sources::OpenTopoServer::A), ctx.clone()),
            basemap: BasemapStyle::OpenStreetMap,
            color_mode: MapColorMode::Solid,
            follow_selected: false,
            needs_fit: true,
        }
    }

    pub fn fit_to_bounds(&mut self, bounds: GeoBounds) {
        let (lat, lon) = bounds.center();
        self.memory.center_at(lat_lon(lat, lon));
        let _ = self.memory.set_zoom(bounds.estimated_zoom());
        self.needs_fit = false;
    }

    pub fn fit_to_document(&mut self, doc: &ActivityDocument) {
        if let Some(bounds) = doc.bounds {
            self.fit_to_bounds(bounds);
        } else {
            self.needs_fit = false;
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        doc: &ActivityDocument,
        selected_track_idx: Option<usize>,
        selected_range: Option<(usize, usize)>,
    ) -> Option<usize> {
        let mut clicked_track_idx: Option<usize> = None;

        // Compact map toolbar
        ui.horizontal_wrapped(|ui| {
            ui.strong("Mapa");
            ui.separator();

            if ui
                .small_button("Centrar ruta")
                .on_hover_text("Ajustar el zoom para ver todo el recorrido")
                .clicked()
            {
                self.fit_to_document(doc);
            }

            if let Some((lo, hi)) = selected_range {
                if ui
                    .small_button("Centrar sección")
                    .on_hover_text("Ajustar el zoom a la sección seleccionada en el gráfico")
                    .clicked()
                {
                    if let Some(stats) = doc.section_stats(lo, hi) {
                        if let Some(b) = stats.bounds {
                            self.fit_to_bounds(b);
                        }
                    }
                }
            }

            if ui.small_button("+").clicked() {
                let _ = self.memory.zoom_in();
            }
            if ui.small_button("−").clicked() {
                let _ = self.memory.zoom_out();
            }

            ui.checkbox(&mut self.follow_selected, "Seguir punto");

            ui.separator();
            egui::ComboBox::from_id_salt("map_color_mode")
                .selected_text(self.color_mode.label())
                .width(105.0)
                .show_ui(ui, |ui| {
                    for mode in [
                        MapColorMode::Solid,
                        MapColorMode::Speed,
                        MapColorMode::HeartRate,
                        MapColorMode::Power,
                        MapColorMode::Elevation,
                    ] {
                        ui.selectable_value(&mut self.color_mode, mode, mode.label());
                    }
                });

            egui::ComboBox::from_id_salt("map_basemap")
                .selected_text(self.basemap.label())
                .width(65.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.basemap,
                        BasemapStyle::OpenStreetMap,
                        BasemapStyle::OpenStreetMap.label(),
                    );
                    ui.selectable_value(
                        &mut self.basemap,
                        BasemapStyle::OpenTopoMap,
                        BasemapStyle::OpenTopoMap.label(),
                    );
                });
        });

        ui.add_space(2.0);

        let Some(bounds) = doc.bounds else {
            ui.centered_and_justified(|ui| {
                ui.weak("Esta actividad no contiene coordenadas GPS.");
            });
            return None;
        };

        if self.needs_fit {
            self.fit_to_document(doc);
        }

        let default_pos = {
            let (lat, lon) = bounds.center();
            lat_lon(lat, lon)
        };

        let my_position = selected_track_idx
            .and_then(|i| doc.track.get(i))
            .and_then(|p| match (p.lat, p.lon) {
                (Some(lat), Some(lon)) => Some(lat_lon(lat, lon)),
                _ => None,
            })
            .unwrap_or(default_pos);

        if self.follow_selected {
            self.memory.center_at(my_position);
        }

        let clicked_cell = Cell::new(None);

        let tiles: &mut dyn walkers::Tiles = match self.basemap {
            BasemapStyle::OpenStreetMap => &mut self.tiles_osm,
            BasemapStyle::OpenTopoMap => &mut self.tiles_topo,
        };

        let map = Map::new(Some(tiles), &mut self.memory, my_position)
            .zoom_with_ctrl(false)
            .with_plugin(TrackOverlayPlugin {
                doc,
                selected_track_idx,
                selected_range,
                color_mode: self.color_mode,
                clicked_out: &clicked_cell,
            });

        ui.add(map);

        if let Some(idx) = clicked_cell.get() {
            clicked_track_idx = Some(idx);
        }

        clicked_track_idx
    }
}

struct TrackOverlayPlugin<'a> {
    doc: &'a ActivityDocument,
    selected_track_idx: Option<usize>,
    selected_range: Option<(usize, usize)>,
    color_mode: MapColorMode,
    clicked_out: &'a Cell<Option<usize>>,
}

impl<'a> Plugin for TrackOverlayPlugin<'a> {
    fn run(
        self: Box<Self>,
        ui: &mut Ui,
        response: &egui::Response,
        projector: &Projector,
        _map_memory: &MapMemory,
    ) {
        let painter = ui.painter();

        // Compute min/max for color gradient if needed
        let (min_val, max_val) = metric_range(self.doc, self.color_mode);

        // Decimate step for very large tracks to keep 60fps smooth
        let total = self.doc.track.len();
        let step = (total / 2500).max(1);

        let mut prev_screen: Option<Pos2> = None;
        let mut first_pos: Option<Pos2> = None;
        let mut last_pos: Option<Pos2> = None;

        let normalized_range = self.selected_range.map(|(a, b)| (a.min(b), a.max(b)));

        for (i, pt) in self.doc.track.iter().enumerate() {
            let is_edge = i == 0 || i + 1 == total;
            let in_range = normalized_range.is_some_and(|(lo, hi)| i >= lo && i <= hi);
            let is_range_edge = normalized_range.is_some_and(|(lo, hi)| i == lo || i == hi);
            if !is_edge && !is_range_edge && i % step != 0 {
                continue;
            }
            let (Some(lat), Some(lon)) = (pt.lat, pt.lon) else {
                prev_screen = None;
                continue;
            };
            if lat == 0.0 && lon == 0.0 {
                prev_screen = None;
                continue;
            }

            let screen = projector.project(lat_lon(lat, lon)).to_pos2();
            if first_pos.is_none() {
                first_pos = Some(screen);
            }
            last_pos = Some(screen);

            if let Some(prev) = prev_screen {
                let base_color = match self.color_mode {
                    MapColorMode::Solid => Color32::from_rgb(249, 115, 22), // vibrant orange
                    _ => {
                        let val = metric_value(pt, self.color_mode);
                        match val {
                            Some(v) if max_val > min_val => {
                                let t = ((v - min_val) / (max_val - min_val)).clamp(0.0, 1.0);
                                gradient_color(t as f32)
                            }
                            _ => Color32::from_rgb(148, 163, 184),
                        }
                    }
                };
                if normalized_range.is_some() {
                    if in_range {
                        painter.line_segment(
                            [prev, screen],
                            Stroke::new(6.5, Color32::from_rgba_unmultiplied(56, 189, 248, 120)),
                        );
                        painter.line_segment([prev, screen], Stroke::new(3.8, base_color));
                    } else {
                        let dimmed = Color32::from_rgba_unmultiplied(
                            base_color.r(),
                            base_color.g(),
                            base_color.b(),
                            75,
                        );
                        painter.line_segment([prev, screen], Stroke::new(2.2, dimmed));
                    }
                } else {
                    painter.line_segment([prev, screen], Stroke::new(3.0, base_color));
                }
            }
            prev_screen = Some(screen);
        }

        // Start marker (green)
        if let Some(p) = first_pos {
            painter.circle_filled(p, 6.0, Color32::from_rgb(34, 197, 94));
            painter.circle_stroke(p, 6.0, Stroke::new(1.5, Color32::WHITE));
        }

        // Finish marker (red)
        if let Some(p) = last_pos {
            painter.circle_filled(p, 6.0, Color32::from_rgb(239, 68, 68));
            painter.circle_stroke(p, 6.0, Stroke::new(1.5, Color32::WHITE));
        }

        // Selected point marker (cyan/blue ring)
        if let Some(sel) = self.selected_track_idx {
            if let Some(pt) = self.doc.track.get(sel) {
                if let (Some(lat), Some(lon)) = (pt.lat, pt.lon) {
                    let screen = projector.project(lat_lon(lat, lon)).to_pos2();
                    painter.circle_filled(
                        screen,
                        11.0,
                        Color32::from_rgba_unmultiplied(56, 189, 248, 80),
                    );
                    painter.circle_filled(screen, 6.5, Color32::from_rgb(14, 165, 233));
                    painter.circle_stroke(screen, 6.5, Stroke::new(2.0, Color32::WHITE));
                }
            }
        }

        // Click on map -> jump to nearest trackpoint
        if response.clicked() {
            if let Some(click_pos) = response.interact_pointer_pos() {
                let geo: Position = projector.unproject(click_pos.to_vec2());
                if let Some(nearest) = self.doc.nearest_track_idx_by_geo(geo.y(), geo.x()) {
                    self.clicked_out.set(Some(nearest));
                }
            }
        }
    }
}

fn metric_value(pt: &crate::model::TrackPoint, mode: MapColorMode) -> Option<f64> {
    match mode {
        MapColorMode::Solid => None,
        MapColorMode::Speed => pt.speed_kmh,
        MapColorMode::HeartRate => pt.heart_rate,
        MapColorMode::Power => pt.power,
        MapColorMode::Elevation => pt.altitude_m,
    }
}

fn metric_range(doc: &ActivityDocument, mode: MapColorMode) -> (f64, f64) {
    if mode == MapColorMode::Solid {
        return (0.0, 1.0);
    }
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for pt in &doc.track {
        if let Some(v) = metric_value(pt, mode) {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
    }
    if min_v.is_finite() && max_v.is_finite() {
        (min_v, max_v)
    } else {
        (0.0, 1.0)
    }
}

fn gradient_color(t: f32) -> Color32 {
    // Blue -> Green -> Yellow -> Red
    let t = t.clamp(0.0, 1.0);
    let (r, g, b) = if t < 0.33 {
        let k = t / 0.33;
        (59.0 + (34.0 - 59.0) * k, 130.0 + (197.0 - 130.0) * k, 246.0 + (94.0 - 246.0) * k)
    } else if t < 0.66 {
        let k = (t - 0.33) / 0.33;
        (34.0 + (234.0 - 34.0) * k, 197.0 + (179.0 - 197.0) * k, 94.0 + (8.0 - 94.0) * k)
    } else {
        let k = (t - 0.66) / 0.34;
        (234.0 + (239.0 - 234.0) * k, 179.0 + (68.0 - 179.0) * k, 8.0 + (68.0 - 8.0) * k)
    };
    Color32::from_rgb(r as u8, g as u8, b as u8)
}
