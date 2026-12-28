use eframe::egui::{self, Color32, Stroke, Ui};
use egui_plot::{HoverPosition, Legend, Line, LineStyle, Plot, PlotPoints, VLine};

use crate::model::{ActivityDocument, format_distance, format_duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineXAxis {
    Time,
    Distance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineSeries {
    Elevation,
    HeartRate,
    Power,
    Speed,
    Cadence,
    Temperature,
    Extension(String),
}

impl TimelineSeries {
    pub fn label(&self) -> String {
        match self {
            TimelineSeries::Elevation => "Elevación [m]".to_string(),
            TimelineSeries::HeartRate => "FC [bpm]".to_string(),
            TimelineSeries::Power => "Potencia [W]".to_string(),
            TimelineSeries::Speed => "Velocidad [km/h]".to_string(),
            TimelineSeries::Cadence => "Cadencia [rpm]".to_string(),
            TimelineSeries::Temperature => "Temp [°C]".to_string(),
            TimelineSeries::Extension(name) => format!("EXT: {}", name),
        }
    }

    pub fn color(&self) -> Color32 {
        match self {
            TimelineSeries::Elevation => Color32::from_rgb(148, 163, 184),
            TimelineSeries::HeartRate => Color32::from_rgb(239, 68, 68),
            TimelineSeries::Power => Color32::from_rgb(245, 158, 11),
            TimelineSeries::Speed => Color32::from_rgb(56, 189, 248),
            TimelineSeries::Cadence => Color32::from_rgb(34, 197, 94),
            TimelineSeries::Temperature => Color32::from_rgb(251, 146, 60),
            TimelineSeries::Extension(_) => Color32::from_rgb(168, 85, 247),
        }
    }
}

pub struct TimelineState {
    pub x_axis: TimelineXAxis,
    pub selected_series: TimelineSeries,
    pub show_laps: bool,
}

impl Default for TimelineState {
    fn default() -> Self {
        Self {
            x_axis: TimelineXAxis::Time,
            selected_series: TimelineSeries::Elevation,
            show_laps: true,
        }
    }
}

impl TimelineState {
    pub fn pick_best_default_series(&mut self, doc: &ActivityDocument) {
        let available = available_series(doc);
        if available.is_empty() {
            return;
        }
        // Prefer Power > HeartRate > Speed > Elevation > first Extension
        for preferred in [
            TimelineSeries::Power,
            TimelineSeries::HeartRate,
            TimelineSeries::Speed,
            TimelineSeries::Elevation,
        ] {
            if available.contains(&preferred) {
                self.selected_series = preferred;
                return;
            }
        }
        self.selected_series = available[0].clone();
    }

    /// Renders the interactive timeline chart + fast scrubber slider.
    /// Returns `Some(track_idx)` if the user clicked/scrubbed to a new record.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        doc: &ActivityDocument,
        selected_track_idx: Option<usize>,
    ) -> Option<usize> {
        if doc.track.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.weak("No hay registros de tiempo/trackpoints para mostrar el timeline.");
            });
            return None;
        }

        let mut new_selection: Option<usize> = None;
        let available = available_series(doc);
        if !available.is_empty() && !available.contains(&self.selected_series) {
            self.selected_series = available[0].clone();
        }

        // Top controls bar
        ui.horizontal_wrapped(|ui| {
            ui.strong("Timeline");
            ui.separator();

            // Metric selector
            egui::ComboBox::from_id_salt("timeline_series_combo")
                .selected_text(self.selected_series.label())
                .width(180.0)
                .show_ui(ui, |ui| {
                    for s in &available {
                        let is_ext = matches!(s, TimelineSeries::Extension(_));
                        let text = if is_ext {
                            egui::RichText::new(s.label()).color(Color32::from_rgb(192, 132, 252))
                        } else {
                            egui::RichText::new(s.label())
                        };
                        ui.selectable_value(&mut self.selected_series, s.clone(), text);
                    }
                });

            ui.separator();
            ui.selectable_value(&mut self.x_axis, TimelineXAxis::Time, "Tiempo");
            ui.selectable_value(&mut self.x_axis, TimelineXAxis::Distance, "Distancia");

            if !doc.laps.is_empty() {
                ui.checkbox(&mut self.show_laps, "Laps");
            }

            // Live selected point readout
            if let Some(sel) = selected_track_idx {
                if let Some(pt) = doc.track.get(sel) {
                    ui.separator();
                    let val_str = series_value(doc, &self.selected_series, sel)
                        .map(|v| format!("{:.1}", v))
                        .unwrap_or_else(|| "—".to_string());
                    ui.label(
                        egui::RichText::new(format!(
                            "Reg #{} | {} | {} | {}",
                            pt.record_row_idx,
                            format_duration(pt.elapsed_secs),
                            format_distance(pt.distance_m),
                            val_str
                        ))
                        .monospace()
                        .small(),
                    );
                }
            }
        });

        ui.add_space(2.0);

        // Build decimated plot points for crisp 60fps performance
        let total = doc.track.len();
        let step = (total / 4000).max(1);
        let mut points: Vec<[f64; 2]> = Vec::with_capacity((total / step) + 2);

        for i in (0..total).step_by(step) {
            if let Some(y) = series_value(doc, &self.selected_series, i) {
                let x = match self.x_axis {
                    TimelineXAxis::Time => doc.track[i].elapsed_secs,
                    TimelineXAxis::Distance => doc.track[i].distance_m / 1000.0,
                };
                points.push([x, y]);
            }
        }

        let selected_x = selected_track_idx.and_then(|i| doc.track.get(i)).map(|pt| {
            match self.x_axis {
                TimelineXAxis::Time => pt.elapsed_secs,
                TimelineXAxis::Distance => pt.distance_m / 1000.0,
            }
        });

        let x_axis = self.x_axis;
        let plot_height = (ui.available_height() - 30.0).max(110.0);

        let plot = Plot::new("activity_timeline_plot")
            .height(plot_height)
            .legend(Legend::default())
            .allow_boxed_zoom(true)
            .x_axis_formatter(move |mark, _range| match x_axis {
                TimelineXAxis::Time => format_duration(mark.value),
                TimelineXAxis::Distance => format!("{:.1} km", mark.value),
            })
            .label_formatter(move |hover| {
                let (name, pos) = match hover {
                    HoverPosition::NearDataPoint {
                        plot_name,
                        position,
                        ..
                    } => (*plot_name, *position),
                    HoverPosition::Elsewhere { position } => ("", *position),
                };
                let x_lbl = match x_axis {
                    TimelineXAxis::Time => format_duration(pos.x),
                    TimelineXAxis::Distance => format!("{:.2} km", pos.x),
                };
                Some(if name.is_empty() {
                    format!("{} | {:.2}", x_lbl, pos.y)
                } else {
                    format!("{}\n{} | {:.2}", name, x_lbl, pos.y)
                })
            });

        let series_label = self.selected_series.label();
        let series_color = self.selected_series.color();

        let plot_resp = plot.show(ui, |plot_ui| {
            if !points.is_empty() {
                let mut line = Line::new(series_label, PlotPoints::from(points))
                    .color(series_color)
                    .width(1.8);
                if matches!(self.selected_series, TimelineSeries::Elevation) {
                    line = line.fill(0.0);
                }
                plot_ui.line(line);
            }

            if self.show_laps {
                for lap in &doc.laps {
                    let lx = match x_axis {
                        TimelineXAxis::Time => Some(lap.elapsed_secs),
                        TimelineXAxis::Distance => lap.distance_m.map(|d| d / 1000.0),
                    };
                    if let Some(x) = lx {
                        plot_ui.vline(
                            VLine::new(&lap.label, x)
                                .stroke(Stroke::new(
                                    1.0,
                                    Color32::from_rgba_unmultiplied(148, 163, 184, 110),
                                ))
                                .style(LineStyle::Dashed { length: 4.0 }),
                        );
                    }
                }
            }

            if let Some(sx) = selected_x {
                plot_ui.vline(
                    VLine::new("Selección", sx)
                        .stroke(Stroke::new(2.0, Color32::from_rgb(14, 165, 233))),
                );
            }

            // Click on plot -> jump to that timestamp/distance
            if plot_ui.response().clicked() {
                if let Some(coord) = plot_ui.pointer_coordinate() {
                    return Some(coord.x);
                }
            }
            None
        });

        if let Some(clicked_x) = plot_resp.inner {
            new_selection = match self.x_axis {
                TimelineXAxis::Time => doc.nearest_track_idx_by_elapsed(clicked_x),
                TimelineXAxis::Distance => doc.nearest_track_idx_by_distance(clicked_x * 1000.0),
            };
        }

        // Fast scrubber slider underneath the chart for instant jumping across records
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let max_idx = doc.track.len().saturating_sub(1);
            let mut cur = selected_track_idx.unwrap_or(0).min(max_idx);

            if ui.small_button("⏮").on_hover_text("Primer registro").clicked() {
                cur = 0;
                new_selection = Some(0);
            }
            if ui.small_button("◀").on_hover_text("Registro anterior").clicked() {
                cur = cur.saturating_sub(1);
                new_selection = Some(cur);
            }

            let slider = egui::Slider::new(&mut cur, 0..=max_idx)
                .show_value(false)
                .trailing_fill(true);
            let slider_width = (ui.available_width() - 135.0).max(80.0);
            let resp = ui.add_sized([slider_width, 18.0], slider);
            if resp.changed() {
                new_selection = Some(cur);
            }

            if ui.small_button("▶").on_hover_text("Registro siguiente").clicked() {
                cur = (cur + 1).min(max_idx);
                new_selection = Some(cur);
            }
            if ui.small_button("⏭").on_hover_text("Último registro").clicked() {
                cur = max_idx;
                new_selection = Some(max_idx);
            }

            ui.label(
                egui::RichText::new(format!("{}/{}", cur + 1, doc.track.len()))
                    .monospace()
                    .small(),
            );
        });

        new_selection
    }
}

pub fn available_series(doc: &ActivityDocument) -> Vec<TimelineSeries> {
    let mut out = Vec::new();
    if doc.track.iter().any(|p| p.altitude_m.is_some()) {
        out.push(TimelineSeries::Elevation);
    }
    if doc.track.iter().any(|p| p.heart_rate.is_some()) {
        out.push(TimelineSeries::HeartRate);
    }
    if doc.track.iter().any(|p| p.power.is_some()) {
        out.push(TimelineSeries::Power);
    }
    if doc.track.iter().any(|p| p.speed_kmh.is_some()) {
        out.push(TimelineSeries::Speed);
    }
    if doc.track.iter().any(|p| p.cadence.is_some()) {
        out.push(TimelineSeries::Cadence);
    }
    if doc.track.iter().any(|p| p.temperature.is_some()) {
        out.push(TimelineSeries::Temperature);
    }
    for name in doc.extra_series.keys() {
        out.push(TimelineSeries::Extension(name.clone()));
    }
    out
}

fn series_value(doc: &ActivityDocument, series: &TimelineSeries, idx: usize) -> Option<f64> {
    let pt = doc.track.get(idx)?;
    match series {
        TimelineSeries::Elevation => pt.altitude_m,
        TimelineSeries::HeartRate => pt.heart_rate,
        TimelineSeries::Power => pt.power,
        TimelineSeries::Speed => pt.speed_kmh,
        TimelineSeries::Cadence => pt.cadence,
        TimelineSeries::Temperature => pt.temperature,
        TimelineSeries::Extension(name) => doc.extra_series.get(name)?.get(idx).copied().flatten(),
    }
}
