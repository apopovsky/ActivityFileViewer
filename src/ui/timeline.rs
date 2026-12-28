use eframe::egui::{self, Color32, PointerButton, RichText, Stroke, Ui};
use egui_plot::{HoverPosition, Legend, Line, LineStyle, Plot, PlotPoints, Span, VLine};

use crate::export::ExportFormat;
use crate::model::{ActivityDocument, format_distance, format_duration};

const SMOOTH_PRESETS: &[(usize, &str)] = &[
    (1, "Sin suav."),
    (3, "MA 3"),
    (5, "MA 5"),
    (10, "MA 10"),
    (15, "MA 15"),
    (30, "MA 30"),
    (60, "MA 60"),
];

const EXT_PALETTE: &[Color32] = &[
    Color32::from_rgb(168, 85, 247), // purple
    Color32::from_rgb(236, 72, 153), // pink
    Color32::from_rgb(20, 184, 166), // teal
    Color32::from_rgb(132, 204, 22), // lime
    Color32::from_rgb(99, 102, 241), // indigo
    Color32::from_rgb(6, 182, 212),  // cyan
];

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

    pub fn short_label(&self) -> String {
        match self {
            TimelineSeries::Elevation => "Elev".to_string(),
            TimelineSeries::HeartRate => "FC".to_string(),
            TimelineSeries::Power => "Pot".to_string(),
            TimelineSeries::Speed => "Vel".to_string(),
            TimelineSeries::Cadence => "Cad".to_string(),
            TimelineSeries::Temperature => "Temp".to_string(),
            TimelineSeries::Extension(name) => name.clone(),
        }
    }

    pub fn color(&self, ext_index: usize) -> Color32 {
        match self {
            TimelineSeries::Elevation => Color32::from_rgb(148, 163, 184),
            TimelineSeries::HeartRate => Color32::from_rgb(239, 68, 68),
            TimelineSeries::Power => Color32::from_rgb(245, 158, 11),
            TimelineSeries::Speed => Color32::from_rgb(56, 189, 248),
            TimelineSeries::Cadence => Color32::from_rgb(34, 197, 94),
            TimelineSeries::Temperature => Color32::from_rgb(251, 146, 60),
            TimelineSeries::Extension(_) => EXT_PALETTE[ext_index % EXT_PALETTE.len()],
        }
    }
}

#[derive(Debug, Clone)]
pub struct SeriesConfig {
    pub series: TimelineSeries,
    pub smooth_window: usize,
}

impl SeriesConfig {
    pub fn new(series: TimelineSeries) -> Self {
        Self {
            series,
            smooth_window: 1,
        }
    }
}

pub struct TimelineOutput {
    pub clicked_track_idx: Option<usize>,
    pub center_map_on_section: bool,
    pub export_section_format: Option<ExportFormat>,
}

pub struct TimelineState {
    pub x_axis: TimelineXAxis,
    pub active_series: Vec<SeriesConfig>,
    pub normalize_y: bool,
    pub show_laps: bool,
    /// Inclusive trackpoint range `(start_idx, end_idx)` selected by dragging on the chart.
    pub selected_range: Option<(usize, usize)>,
    drag_start_x: Option<f64>,
    drag_current_x: Option<f64>,
    pending_zoom_x: Option<(f64, f64)>,
    pending_reset_zoom: bool,
}

impl Default for TimelineState {
    fn default() -> Self {
        Self {
            x_axis: TimelineXAxis::Time,
            active_series: vec![SeriesConfig::new(TimelineSeries::Elevation)],
            normalize_y: false,
            show_laps: true,
            selected_range: None,
            drag_start_x: None,
            drag_current_x: None,
            pending_zoom_x: None,
            pending_reset_zoom: false,
        }
    }
}

impl TimelineState {
    pub fn pick_best_default_series(&mut self, doc: &ActivityDocument) {
        self.selected_range = None;
        self.drag_start_x = None;
        self.drag_current_x = None;
        self.pending_zoom_x = None;
        self.pending_reset_zoom = true;
        self.normalize_y = false;

        let available = available_series(doc);
        if available.is_empty() {
            self.active_series.clear();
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
                self.active_series = vec![SeriesConfig::new(preferred)];
                return;
            }
        }
        self.active_series = vec![SeriesConfig::new(available[0].clone())];
    }

    pub fn clear_selection(&mut self) {
        self.selected_range = None;
        self.drag_start_x = None;
        self.drag_current_x = None;
    }

    /// Renders the interactive timeline chart, section stats strip, and scrubber slider.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        doc: &ActivityDocument,
        selected_track_idx: Option<usize>,
    ) -> TimelineOutput {
        let mut output = TimelineOutput {
            clicked_track_idx: None,
            center_map_on_section: false,
            export_section_format: None,
        };

        if doc.track.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.weak("No hay registros de tiempo/trackpoints para mostrar el timeline.");
            });
            return output;
        }

        let available = available_series(doc);
        self.active_series
            .retain(|cfg| available.contains(&cfg.series));
        if self.active_series.is_empty() && !available.is_empty() {
            self.active_series.push(SeriesConfig::new(available[0].clone()));
        }

        // Top controls bar
        ui.horizontal_wrapped(|ui| {
            ui.strong("Timeline");
            ui.separator();

            // Multi-metric + per-metric smoothing menu
            let metrics_btn_label = format!("📊 Métricas ({}) ▾", self.active_series.len());
            ui.menu_button(metrics_btn_label, |ui| {
                ui.set_min_width(300.0);
                ui.label(
                    RichText::new("Elegí una o más métricas y su suavizado (Moving Average):")
                        .small()
                        .weak(),
                );
                ui.add_space(4.0);

                // Global smoothing quick buttons
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Todas:").small().weak());
                    for &(win, lbl) in &[(1, "Raw"), (5, "5"), (10, "10"), (30, "30"), (60, "60")] {
                        if ui.small_button(lbl).clicked() {
                            for cfg in &mut self.active_series {
                                cfg.smooth_window = win;
                            }
                        }
                    }
                });
                ui.separator();

                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .show(ui, |ui| {
                        let mut ext_idx = 0usize;
                        for s in &available {
                            let color = s.color(ext_idx);
                            if matches!(s, TimelineSeries::Extension(_)) {
                                ext_idx += 1;
                            }

                            let existing_pos =
                                self.active_series.iter().position(|c| &c.series == s);
                            let mut enabled = existing_pos.is_some();

                            ui.horizontal(|ui| {
                                let label_text = RichText::new(s.label()).color(color);
                                if ui.checkbox(&mut enabled, label_text).changed() {
                                    if enabled {
                                        self.active_series.push(SeriesConfig::new(s.clone()));
                                    } else if self.active_series.len() > 1 {
                                        if let Some(pos) = existing_pos {
                                            self.active_series.remove(pos);
                                        }
                                    }
                                }

                                if let Some(pos) =
                                    self.active_series.iter().position(|c| &c.series == s)
                                {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let cur_win = self.active_series[pos].smooth_window;
                                            let cur_lbl = smooth_label(cur_win);
                                            egui::ComboBox::from_id_salt((
                                                "smooth_series",
                                                s.label(),
                                            ))
                                            .selected_text(cur_lbl)
                                            .width(82.0)
                                            .show_ui(ui, |ui| {
                                                for &(w, lbl) in SMOOTH_PRESETS {
                                                    ui.selectable_value(
                                                        &mut self.active_series[pos].smooth_window,
                                                        w,
                                                        lbl,
                                                    );
                                                }
                                            });
                                        },
                                    );
                                }
                            });
                        }
                    });
            });

            if self.active_series.len() > 1 {
                ui.checkbox(&mut self.normalize_y, "0–100%")
                    .on_hover_text("Normalizar todas las curvas a 0–100% para comparar escalas distintas");
            }

            ui.separator();
            if ui
                .selectable_value(&mut self.x_axis, TimelineXAxis::Time, "Tiempo")
                .changed()
            {
                self.pending_reset_zoom = true;
            }
            if ui
                .selectable_value(&mut self.x_axis, TimelineXAxis::Distance, "Distancia")
                .changed()
            {
                self.pending_reset_zoom = true;
            }

            if !doc.laps.is_empty() {
                ui.checkbox(&mut self.show_laps, "Laps");
            }

            if ui
                .small_button("Reset zoom")
                .on_hover_text("Rueda del mouse: zoom · Click+arrastrar: seleccionar sección · Click der.+arrastrar: mover")
                .clicked()
            {
                self.pending_reset_zoom = true;
            }

            // Live selected point readout
            if let Some(sel) = selected_track_idx {
                if let Some(pt) = doc.track.get(sel) {
                    ui.separator();
                    let mut readout = format!(
                        "#{} | {} | {}",
                        pt.record_row_idx,
                        format_duration(pt.elapsed_secs),
                        format_distance(pt.distance_m),
                    );
                    for cfg in self.active_series.iter().take(3) {
                        if let Some(v) = series_value(doc, &cfg.series, sel) {
                            readout.push_str(&format!(" | {}: {:.1}", cfg.series.short_label(), v));
                        }
                    }
                    ui.label(RichText::new(readout).monospace().small());
                }
            }
        });

        // Active series chips with quick smoothing badge & remove
        let mut remove_idx: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            let mut ext_counter = 0usize;
            for (idx, cfg) in self.active_series.iter().enumerate() {
                let ext_i = if matches!(cfg.series, TimelineSeries::Extension(_)) {
                    let c = ext_counter;
                    ext_counter += 1;
                    c
                } else {
                    0
                };
                let color = cfg.series.color(ext_i);
                let chip_text = if cfg.smooth_window > 1 {
                    format!("● {} (MA {})", cfg.series.short_label(), cfg.smooth_window)
                } else {
                    format!("● {}", cfg.series.short_label())
                };
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 28))
                    .stroke(Stroke::new(1.0, color))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(5, 1))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(RichText::new(chip_text).small().color(color));
                            if self.active_series.len() > 1
                                && ui
                                    .add(
                                        egui::Button::new(RichText::new("×").small())
                                            .frame(false),
                                    )
                                    .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                        });
                    });
            }
        });
        if let Some(rm) = remove_idx {
            self.active_series.remove(rm);
        }

        ui.add_space(2.0);

        // Compute smoothed & decimated series
        let total = doc.track.len();
        let step = (total / 4000).max(1);
        let normalize = self.normalize_y && self.active_series.len() > 1;

        struct PreparedSeries {
            label: String,
            color: Color32,
            fill_elevation: bool,
            points: Vec<[f64; 2]>,
        }

        let mut prepared: Vec<PreparedSeries> = Vec::with_capacity(self.active_series.len());
        let mut ext_color_idx = 0usize;

        for cfg in &self.active_series {
            let color = cfg.series.color(ext_color_idx);
            if matches!(cfg.series, TimelineSeries::Extension(_)) {
                ext_color_idx += 1;
            }

            let raw: Vec<Option<f64>> = (0..total)
                .map(|i| series_value(doc, &cfg.series, i))
                .collect();
            let smoothed = apply_moving_average(&raw, cfg.smooth_window);

            let (min_v, max_v) = if normalize {
                let mut lo = f64::INFINITY;
                let mut hi = f64::NEG_INFINITY;
                for v in smoothed.iter().flatten() {
                    lo = lo.min(*v);
                    hi = hi.max(*v);
                }
                if lo.is_finite() && hi.is_finite() && (hi - lo).abs() > 1e-9 {
                    (lo, hi)
                } else {
                    (0.0, 1.0)
                }
            } else {
                (0.0, 1.0)
            };

            let mut pts = Vec::with_capacity((total / step) + 2);
            for i in (0..total).step_by(step) {
                if let Some(y) = smoothed[i] {
                    let x = track_x(doc, self.x_axis, i);
                    let y_plot = if normalize {
                        ((y - min_v) / (max_v - min_v)) * 100.0
                    } else {
                        y
                    };
                    pts.push([x, y_plot]);
                }
            }

            let mut label = cfg.series.label();
            if cfg.smooth_window > 1 {
                label.push_str(&format!(" (MA {})", cfg.smooth_window));
            }

            prepared.push(PreparedSeries {
                label,
                color,
                fill_elevation: !normalize
                    && self.active_series.len() == 1
                    && matches!(cfg.series, TimelineSeries::Elevation),
                points: pts,
            });
        }

        let selected_x = selected_track_idx.map(|i| track_x(doc, self.x_axis, i));
        let x_axis = self.x_axis;

        let section_bar_height = if self.selected_range.is_some() { 48.0 } else { 0.0 };
        let plot_height = (ui.available_height() - 32.0 - section_bar_height).max(95.0);

        let mut plot = Plot::new("activity_timeline_plot")
            .height(plot_height)
            .legend(Legend::default())
            .allow_scroll(false)
            .allow_zoom([true, false])
            .allow_drag([true, false])
            .pan_pointer_button(PointerButton::Secondary)
            .allow_boxed_zoom(false)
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
                let y_lbl = if normalize {
                    format!("{:.1}%", pos.y)
                } else {
                    format!("{:.2}", pos.y)
                };
                Some(if name.is_empty() {
                    format!("{} | {}", x_lbl, y_lbl)
                } else {
                    format!("{}\n{} | {}", name, x_lbl, y_lbl)
                })
            });

        if self.pending_reset_zoom {
            plot = plot.reset();
            self.pending_reset_zoom = false;
        }

        let active_span_x = match (self.drag_start_x, self.drag_current_x) {
            (Some(a), Some(b)) if (a - b).abs() > 1e-6 => Some((a.min(b), a.max(b))),
            _ => self.selected_range.map(|(lo, hi)| {
                let x0 = track_x(doc, x_axis, lo);
                let x1 = track_x(doc, x_axis, hi);
                (x0.min(x1), x0.max(x1))
            }),
        };

        let mut clicked_x: Option<f64> = None;
        let mut drag_started_at: Option<f64> = None;
        let mut drag_moved_to: Option<f64> = None;
        let mut drag_finished = false;
        let pending_zoom_x = self.pending_zoom_x.take();

        plot.show(ui, |plot_ui| {
            // Apply queued zoom-to-section
            if let Some((zx0, zx1)) = pending_zoom_x {
                if zx1 > zx0 {
                    let pad = (zx1 - zx0) * 0.04;
                    plot_ui.set_plot_bounds_x((zx0 - pad)..=(zx1 + pad));
                }
            }

            // Mouse wheel horizontal zoom centered on cursor (without requiring Ctrl)
            if plot_ui.response().contains_pointer() {
                let (scroll_y, ctrl) = plot_ui
                    .ctx()
                    .input(|i| (i.smooth_scroll_delta.y, i.modifiers.ctrl));
                if !ctrl && scroll_y.abs() > 0.01 {
                    let factor = (scroll_y * 0.0045).exp().clamp(0.5, 2.0);
                    plot_ui.zoom_bounds_around_hovered(egui::vec2(factor, 1.0));
                }
            }

            // Draw shaded selection span
            if let Some((sx0, sx1)) = active_span_x {
                plot_ui.span(
                    Span::new("Sección", sx0..=sx1)
                        .fill(Color32::from_rgba_unmultiplied(56, 189, 248, 38))
                        .border(Stroke::new(1.5, Color32::from_rgb(56, 189, 248))),
                );
            }

            // Draw all active metric curves
            for s in prepared {
                if !s.points.is_empty() {
                    let mut line = Line::new(s.label, PlotPoints::from(s.points))
                        .color(s.color)
                        .width(1.8);
                    if s.fill_elevation {
                        line = line.fill(0.0);
                    }
                    plot_ui.line(line);
                }
            }

            // Draw lap markers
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

            // Draw current point cursor
            if let Some(sx) = selected_x {
                plot_ui.vline(
                    VLine::new("Cursor", sx)
                        .stroke(Stroke::new(2.0, Color32::from_rgb(14, 165, 233))),
                );
            }

            // Primary drag -> select section; Primary click -> jump cursor
            let resp = plot_ui.response();
            if resp.drag_started_by(PointerButton::Primary) {
                drag_started_at = plot_ui.pointer_coordinate().map(|c| c.x);
            }
            if resp.dragged_by(PointerButton::Primary) {
                drag_moved_to = plot_ui.pointer_coordinate().map(|c| c.x);
            }
            if resp.drag_stopped_by(PointerButton::Primary) {
                drag_finished = true;
                if drag_moved_to.is_none() {
                    drag_moved_to = plot_ui.pointer_coordinate().map(|c| c.x);
                }
            }
            if resp.clicked_by(PointerButton::Primary) {
                clicked_x = plot_ui.pointer_coordinate().map(|c| c.x);
            }
        });

        // Update drag selection state
        if let Some(x0) = drag_started_at {
            self.drag_start_x = Some(x0);
            self.drag_current_x = Some(x0);
        }
        if let Some(x1) = drag_moved_to {
            self.drag_current_x = Some(x1);
        }
        if drag_finished {
            if let (Some(x0), Some(x1)) = (self.drag_start_x.take(), self.drag_current_x.take()) {
                if let (Some(i0), Some(i1)) = (
                    x_to_track_idx(doc, x_axis, x0),
                    x_to_track_idx(doc, x_axis, x1),
                ) {
                    if i0 != i1 {
                        let lo = i0.min(i1);
                        let hi = i0.max(i1);
                        self.selected_range = Some((lo, hi));
                        output.clicked_track_idx = Some(lo);
                    }
                }
            }
        } else if let Some(cx) = clicked_x {
            output.clicked_track_idx = x_to_track_idx(doc, x_axis, cx);
        }

        // Scoped section statistics strip
        if let Some((lo, hi)) = self.selected_range {
            if let Some(stats) = doc.section_stats(lo, hi) {
                ui.add_space(2.0);
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(14, 165, 233, 24))
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(56, 189, 248, 120)))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Sección ({}–{}, {} pts):",
                                    format_duration(stats.start_elapsed_secs),
                                    format_duration(stats.end_elapsed_secs),
                                    stats.point_count
                                ))
                                .strong()
                                .small()
                                .color(Color32::from_rgb(56, 189, 248)),
                            );

                            stat_chip(ui, "Δt", &format_duration(stats.duration_secs));
                            stat_chip(ui, "Dist", &format_distance(stats.distance_m));

                            if let Some(spd) = stats.avg_speed_kmh {
                                let max_s = stats
                                    .max_speed_kmh
                                    .map(|m| format!(" (máx {:.1})", m))
                                    .unwrap_or_default();
                                stat_chip(ui, "Vel", &format!("{:.1} km/h{}", spd, max_s));
                            }
                            if stats.elevation_gain_m > 0.5 || stats.elevation_loss_m > 0.5 {
                                let grade = stats
                                    .avg_grade_pct
                                    .map(|g| format!(" ({:+.1}%)", g))
                                    .unwrap_or_default();
                                stat_chip(
                                    ui,
                                    "Elev",
                                    &format!(
                                        "+{:.0}/-{:.0} m{}",
                                        stats.elevation_gain_m, stats.elevation_loss_m, grade
                                    ),
                                );
                            }
                            if let Some(hr) = stats.avg_hr {
                                let max_h = stats
                                    .max_hr
                                    .map(|m| format!("/{:.0}", m))
                                    .unwrap_or_default();
                                stat_chip(ui, "FC", &format!("{:.0}{} bpm", hr, max_h));
                            }
                            if let Some(pwr) = stats.avg_power {
                                let max_p = stats
                                    .max_power
                                    .map(|m| format!("/{:.0}", m))
                                    .unwrap_or_default();
                                stat_chip(ui, "Pot", &format!("{:.0}{} W", pwr, max_p));
                            }
                            if let Some(cad) = stats.avg_cadence {
                                stat_chip(ui, "Cad", &format!("{:.0} rpm", cad));
                            }
                            if let Some(temp) = stats.avg_temp {
                                stat_chip(ui, "Temp", &format!("{:.1} °C", temp));
                            }

                            // Also show scoped average for any active Extension series
                            for cfg in &self.active_series {
                                if let TimelineSeries::Extension(ref name) = cfg.series {
                                    if let Some(vec) = doc.extra_series.get(name) {
                                        let mut sum = 0.0;
                                        let mut cnt = 0usize;
                                        for i in lo..=hi {
                                            if let Some(Some(v)) = vec.get(i) {
                                                sum += *v;
                                                cnt += 1;
                                            }
                                        }
                                        if cnt > 0 {
                                            stat_chip(
                                                ui,
                                                name,
                                                &format!("{:.1}", sum / cnt as f64),
                                            );
                                        }
                                    }
                                }
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button("✕")
                                        .on_hover_text("Limpiar selección de sección")
                                        .clicked()
                                    {
                                        self.clear_selection();
                                    }
                                    ui.menu_button("💾 Exportar ▾", |ui| {
                                        for fmt in ExportFormat::all() {
                                            if ui.button(fmt.label()).clicked() {
                                                output.export_section_format = Some(fmt);
                                                ui.close();
                                            }
                                        }
                                    });
                                    if stats.bounds.is_some()
                                        && ui
                                            .small_button("🗺 Mapa")
                                            .on_hover_text("Centrar el mapa en esta sección")
                                            .clicked()
                                    {
                                        output.center_map_on_section = true;
                                    }
                                    if ui
                                        .small_button("🔍 Zoom")
                                        .on_hover_text("Hacer zoom del gráfico a esta sección")
                                        .clicked()
                                    {
                                        let x0 = track_x(doc, x_axis, lo);
                                        let x1 = track_x(doc, x_axis, hi);
                                        self.pending_zoom_x = Some((x0.min(x1), x0.max(x1)));
                                    }
                                },
                            );
                        });
                    });
            }
        }

        // Fast scrubber slider underneath the chart
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let max_idx = doc.track.len().saturating_sub(1);
            let mut cur = selected_track_idx.unwrap_or(0).min(max_idx);

            if ui.small_button("⏮").on_hover_text("Primer registro").clicked() {
                cur = 0;
                output.clicked_track_idx = Some(0);
            }
            if ui.small_button("◀").on_hover_text("Registro anterior").clicked() {
                cur = cur.saturating_sub(1);
                output.clicked_track_idx = Some(cur);
            }

            let slider = egui::Slider::new(&mut cur, 0..=max_idx)
                .show_value(false)
                .trailing_fill(true);
            let slider_width = (ui.available_width() - 135.0).max(80.0);
            let resp = ui.add_sized([slider_width, 18.0], slider);
            if resp.changed() {
                output.clicked_track_idx = Some(cur);
            }

            if ui.small_button("▶").on_hover_text("Registro siguiente").clicked() {
                cur = (cur + 1).min(max_idx);
                output.clicked_track_idx = Some(cur);
            }
            if ui.small_button("⏭").on_hover_text("Último registro").clicked() {
                cur = max_idx;
                output.clicked_track_idx = Some(max_idx);
            }

            ui.label(
                RichText::new(format!("{}/{}", cur + 1, doc.track.len()))
                    .monospace()
                    .small(),
            );
        });

        output
    }
}

fn stat_chip(ui: &mut Ui, label: &str, value: &str) {
    ui.label(
        RichText::new(format!("{}: {}", label, value))
            .small()
            .monospace(),
    );
}

fn smooth_label(window: usize) -> String {
    if window <= 1 {
        "Sin suav.".to_string()
    } else {
        format!("MA {}", window)
    }
}

fn track_x(doc: &ActivityDocument, x_axis: TimelineXAxis, idx: usize) -> f64 {
    let pt = &doc.track[idx.min(doc.track.len().saturating_sub(1))];
    match x_axis {
        TimelineXAxis::Time => pt.elapsed_secs,
        TimelineXAxis::Distance => pt.distance_m / 1000.0,
    }
}

fn x_to_track_idx(doc: &ActivityDocument, x_axis: TimelineXAxis, x: f64) -> Option<usize> {
    match x_axis {
        TimelineXAxis::Time => doc.nearest_track_idx_by_elapsed(x),
        TimelineXAxis::Distance => doc.nearest_track_idx_by_distance(x * 1000.0),
    }
}

/// O(N) centered moving average that ignores `None` gaps cleanly.
pub fn apply_moving_average(values: &[Option<f64>], window: usize) -> Vec<Option<f64>> {
    let n = values.len();
    if window <= 1 || n == 0 {
        return values.to_vec();
    }

    let mut prefix_sum = vec![0.0_f64; n + 1];
    let mut prefix_cnt = vec![0usize; n + 1];
    for (i, v) in values.iter().enumerate() {
        prefix_sum[i + 1] = prefix_sum[i];
        prefix_cnt[i + 1] = prefix_cnt[i];
        if let Some(x) = v {
            if x.is_finite() {
                prefix_sum[i + 1] += x;
                prefix_cnt[i + 1] += 1;
            }
        }
    }

    let half_left = (window - 1) / 2;
    let half_right = window / 2;
    let mut out = Vec::with_capacity(n);

    for i in 0..n {
        if values[i].is_none() {
            out.push(None);
            continue;
        }
        let lo = i.saturating_sub(half_left);
        let hi = (i + half_right).min(n - 1);
        let cnt = prefix_cnt[hi + 1] - prefix_cnt[lo];
        if cnt > 0 {
            out.push(Some((prefix_sum[hi + 1] - prefix_sum[lo]) / cnt as f64));
        } else {
            out.push(None);
        }
    }

    out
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_average_smooths_and_preserves_none() {
        let input = vec![Some(10.0), Some(20.0), Some(30.0), None, Some(50.0)];
        let raw = apply_moving_average(&input, 1);
        assert_eq!(raw, input);

        let ma3 = apply_moving_average(&input, 3);
        assert!((ma3[0].unwrap() - 15.0).abs() < 1e-9); // avg(10, 20)
        assert!((ma3[1].unwrap() - 20.0).abs() < 1e-9); // avg(10, 20, 30)
        assert!((ma3[2].unwrap() - 25.0).abs() < 1e-9); // avg(20, 30) ignoring None
        assert!(ma3[3].is_none());
        assert!((ma3[4].unwrap() - 50.0).abs() < 1e-9);
    }
}
