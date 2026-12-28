use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText};

use crate::export::{ExportFormat, export_activity};
use crate::model::{
    ActivityDocument, format_distance, format_duration, format_file_size,
};
use crate::parser::parse_file;
use crate::ui::map::MapState;
use crate::ui::table::TableViewState;
use crate::ui::timeline::TimelineState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidebarTab {
    Tables,
    Extensions,
    Inspector,
}

pub struct ActivityViewerApp {
    doc: Option<ActivityDocument>,
    error_message: Option<String>,
    status_message: Option<String>,
    selected_table_idx: usize,
    selected_track_idx: Option<usize>,
    sidebar_tab: SidebarTab,
    table_filter: String,
    show_map: bool,
    show_timeline: bool,
    dark_mode: bool,
    recent_files: Vec<PathBuf>,
    map_state: MapState,
    timeline_state: TimelineState,
    table_state: TableViewState,
}

impl ActivityViewerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_file: Option<PathBuf>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut app = Self {
            doc: None,
            error_message: None,
            status_message: None,
            selected_table_idx: 0,
            selected_track_idx: None,
            sidebar_tab: SidebarTab::Tables,
            table_filter: String::new(),
            show_map: true,
            show_timeline: true,
            dark_mode: true,
            recent_files: Vec::new(),
            map_state: MapState::new(&cc.egui_ctx),
            timeline_state: TimelineState::default(),
            table_state: TableViewState::default(),
        };

        if let Some(path) = initial_file {
            app.load_file(&path);
        }

        app
    }

    fn open_file_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Activity files (FIT, GPX)", &["fit", "FIT", "gpx", "GPX"])
            .add_filter("FIT files", &["fit", "FIT"])
            .add_filter("GPX files", &["gpx", "GPX"])
            .pick_file()
        {
            self.load_file(&path);
        }
    }

    fn load_file(&mut self, path: &Path) {
        match parse_file(path) {
            Ok(doc) => {
                let primary_idx = doc.primary_table_idx.unwrap_or(0);
                self.selected_table_idx = primary_idx;
                self.selected_track_idx = if doc.track.is_empty() { None } else { Some(0) };
                self.timeline_state.pick_best_default_series(&doc);
                self.map_state.needs_fit = true;
                self.table_state = TableViewState::default();
                if let Some(t_idx) = self.selected_track_idx {
                    if let Some(pt) = doc.track.get(t_idx) {
                        self.table_state.selected_row_idx = Some(pt.record_row_idx);
                    }
                }
                self.error_message = None;
                self.status_message = Some(format!(
                    "Cargado {} ({}) en {:.1} ms",
                    doc.file_name,
                    format_file_size(doc.file_size),
                    doc.parse_time_ms
                ));

                let pb = path.to_path_buf();
                self.recent_files.retain(|p| p != &pb);
                self.recent_files.insert(0, pb);
                self.recent_files.truncate(8);

                self.doc = Some(doc);
            }
            Err(err) => {
                self.error_message = Some(format!("{:#}", err));
            }
        }
    }

    fn select_track_point(&mut self, track_idx: usize) {
        let Some(ref doc) = self.doc else { return };
        if track_idx >= doc.track.len() {
            return;
        }
        self.selected_track_idx = Some(track_idx);
        let row_idx = doc.track[track_idx].record_row_idx;

        // If viewing the primary table, jump & scroll directly to this row!
        if doc.primary_table_idx == Some(self.selected_table_idx) {
            self.table_state.jump_to_row(row_idx);
        }
    }

    fn handle_keyboard(&mut self, ctx: &egui::Context) {
        // Don't hijack arrows while typing in a text box
        if ctx.egui_wants_keyboard_input() {
            return;
        }

        let (open_shortcut, step_delta) = ctx.input(|i| {
            let open = i.modifiers.command && i.key_pressed(egui::Key::O);
            let step: isize = if i.modifiers.shift { 10 } else { 1 };
            let delta = if i.key_pressed(egui::Key::ArrowRight) {
                step
            } else if i.key_pressed(egui::Key::ArrowLeft) {
                -step
            } else {
                0
            };
            (open, delta)
        });

        if open_shortcut {
            self.open_file_dialog();
        }

        if step_delta != 0 {
            if let Some(ref doc) = self.doc {
                if !doc.track.is_empty() {
                    let cur = self.selected_track_idx.unwrap_or(0) as isize;
                    let next = (cur + step_delta).clamp(0, (doc.track.len() - 1) as isize) as usize;
                    self.select_track_point(next);
                }
            }
        }
    }

    fn handle_drag_and_drop(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if let Some(first) = dropped.first() {
            self.load_file(first);
        }

        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering {
            let screen = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("drop_overlay"),
            ));
            painter.rect_filled(
                screen,
                0.0,
                Color32::from_rgba_unmultiplied(15, 23, 42, 190),
            );
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                "Soltá tu archivo .FIT o .GPX para abrirlo",
                egui::FontId::proportional(24.0),
                Color32::WHITE,
            );
        }
    }

    fn export_activity_dialog(&mut self, format: ExportFormat, range: Option<(usize, usize)>) {
        let Some(ref doc) = self.doc else { return };
        let stem = Path::new(&doc.file_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("activity");
        let suffix = if range.is_some() { "_seccion" } else { "" };
        let default_name = format!("{}{}.{}", stem, suffix, format.extension());

        if let Some(dest) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter(format.filter_name(), &[format.extension()])
            .save_file()
        {
            let content = export_activity(doc, format, range);
            match std::fs::write(&dest, content) {
                Ok(_) => {
                    let scope = if range.is_some() { " (sección)" } else { "" };
                    self.status_message = Some(format!(
                        "Exportado{}{} a {}",
                        scope,
                        format!(" {}", format.extension().to_uppercase()),
                        dest.display()
                    ));
                    self.error_message = None;
                }
                Err(e) => {
                    self.error_message = Some(format!("Error al exportar: {}", e));
                }
            }
        }
    }

    fn export_current_table_csv(&mut self) {
        let Some(ref doc) = self.doc else { return };
        let Some(table) = doc.tables.get(self.selected_table_idx) else {
            return;
        };
        let default_name = format!("{}_{}.csv", doc.file_name, table.name);
        if let Some(dest) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("CSV", &["csv"])
            .save_file()
        {
            let csv = table.to_csv();
            match std::fs::write(&dest, csv) {
                Ok(_) => {
                    self.status_message = Some(format!("CSV exportado a {}", dest.display()));
                }
                Err(e) => {
                    self.error_message = Some(format!("Error al guardar CSV: {}", e));
                }
            }
        }
    }
}

impl eframe::App for ActivityViewerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_keyboard(&ctx);
        self.handle_drag_and_drop(&ctx);

        let mut pending_export: Option<(ExportFormat, Option<(usize, usize)>)> = None;

        // Top toolbar
        egui::Panel::top("top_toolbar").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("📂 Abrir FIT / GPX").clicked() {
                    self.open_file_dialog();
                }

                if let Some(ref doc) = self.doc {
                    ui.menu_button("💾 Exportar ▾", |ui| {
                        ui.label(RichText::new("Actividad completa").small().weak());
                        for fmt in ExportFormat::all() {
                            if ui.button(fmt.label()).clicked() {
                                pending_export = Some((fmt, None));
                                ui.close();
                            }
                        }
                        if let Some(range) = self.timeline_state.selected_range {
                            ui.separator();
                            ui.label(
                                RichText::new("Sección seleccionada")
                                    .small()
                                    .color(Color32::from_rgb(56, 189, 248)),
                            );
                            for fmt in ExportFormat::all() {
                                if ui.button(fmt.label()).clicked() {
                                    pending_export = Some((fmt, Some(range)));
                                    ui.close();
                                }
                            }
                        }
                    });

                    ui.separator();
                    let badge_bg = match doc.format {
                        crate::model::FileFormat::Fit => Color32::from_rgb(37, 99, 235),
                        crate::model::FileFormat::Gpx => Color32::from_rgb(22, 163, 74),
                    };
                    ui.label(
                        RichText::new(format!(" {} ", doc.format.label()))
                            .strong()
                            .color(Color32::WHITE)
                            .background_color(badge_bg),
                    );
                    ui.strong(&doc.file_name);
                    ui.label(
                        RichText::new(format!(
                            "{} · {:.1} ms",
                            format_file_size(doc.file_size),
                            doc.parse_time_ms
                        ))
                        .small()
                        .weak(),
                    );

                    ui.separator();
                    render_summary_pills(ui, doc);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let theme_label = if self.dark_mode { "☀ Claro" } else { "🌙 Oscuro" };
                    if ui.small_button(theme_label).clicked() {
                        self.dark_mode = !self.dark_mode;
                        ctx.set_visuals(if self.dark_mode {
                            egui::Visuals::dark()
                        } else {
                            egui::Visuals::light()
                        });
                    }
                    ui.toggle_value(&mut self.show_timeline, "📈 Timeline");
                    ui.toggle_value(&mut self.show_map, "🗺 Mapa");
                });
            });

            if let Some(ref err) = self.error_message {
                ui.colored_label(Color32::from_rgb(248, 113, 113), format!("⚠ {}", err));
            }
            if let Some(ref doc) = self.doc {
                for w in &doc.warnings {
                    ui.colored_label(Color32::from_rgb(250, 204, 21), format!("⚠ {}", w));
                }
            }
        });

        // Bottom status bar
        egui::Panel::bottom("status_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(ref msg) = self.status_message {
                    ui.label(RichText::new(msg).small().weak());
                } else {
                    ui.label(
                        RichText::new("Arrastrá un archivo .fit o .gpx a la ventana, o presioná Ctrl+O")
                            .small()
                            .weak(),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new("Rueda: zoom mapa/gráfico · Arrastrar en gráfico: seleccionar sección · Click der.: mover · ←/→: paso")
                            .small()
                            .weak(),
                    );
                });
            });
        });

        // Empty state when no document is loaded
        if self.doc.is_none() {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.25);
                    ui.heading("Activity File Viewer (FIT & GPX)");
                    ui.add_space(8.0);
                    ui.label(
                        "Visor nativo ultrarrápido en Rust con soporte completo para campos estándar, FIT Developer Fields y GPX <extensions>.",
                    );
                    ui.add_space(16.0);
                    if ui
                        .add_sized([220.0, 42.0], egui::Button::new("📂 Abrir archivo .FIT o .GPX"))
                        .clicked()
                    {
                        self.open_file_dialog();
                    }
                    ui.add_space(10.0);
                    ui.weak("También podés arrastrar y soltar un archivo directamente en esta ventana.");

                    if !self.recent_files.is_empty() {
                        ui.add_space(24.0);
                        ui.strong("Archivos recientes:");
                        let mut to_open = None;
                        for p in &self.recent_files {
                            let label = p
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("archivo");
                            if ui.link(label).clicked() {
                                to_open = Some(p.clone());
                            }
                        }
                        if let Some(p) = to_open {
                            self.load_file(&p);
                        }
                    }
                });
            });
            return;
        }

        // Left Sidebar: Tables / Extensions / Point Inspector
        let mut switch_table: Option<usize> = None;

        egui::Panel::left("left_sidebar")
            .resizable(true)
            .default_size(250.0)
            .min_size(180.0)
            .max_size(420.0)
            .show(ui, |ui| {
                let doc = self.doc.as_ref().unwrap();
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.sidebar_tab,
                        SidebarTab::Tables,
                        format!("Tablas ({})", doc.tables.len()),
                    );
                    ui.selectable_value(
                        &mut self.sidebar_tab,
                        SidebarTab::Extensions,
                        format!("Ext ({})", doc.developer_fields.len()),
                    );
                    ui.selectable_value(&mut self.sidebar_tab, SidebarTab::Inspector, "Punto");
                });
                ui.separator();

                match self.sidebar_tab {
                    SidebarTab::Tables => {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.table_filter)
                                .hint_text("Filtrar mensajes/tablas...")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(4.0);

                        let q = self.table_filter.trim().to_ascii_lowercase();
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for (idx, tbl) in doc.tables.iter().enumerate() {
                                if !q.is_empty() && !tbl.name.to_ascii_lowercase().contains(&q) {
                                    continue;
                                }
                                let is_sel = idx == self.selected_table_idx;
                                let ext_n = tbl.extension_column_count();
                                let label = if ext_n > 0 {
                                    format!("{} ({}) [+{} ext]", tbl.name, tbl.rows.len(), ext_n)
                                } else {
                                    format!("{} ({})", tbl.name, tbl.rows.len())
                                };
                                if ui.selectable_label(is_sel, label).clicked() {
                                    switch_table = Some(idx);
                                }
                            }
                        });
                    }
                    SidebarTab::Extensions => {
                        render_extensions_sidebar(ui, doc);
                    }
                    SidebarTab::Inspector => {
                        render_point_inspector(ui, doc, self.selected_track_idx);
                    }
                }
            });

        if let Some(new_tbl) = switch_table {
            self.selected_table_idx = new_tbl;
            self.table_state.selected_row_idx = None;
            self.table_state.scroll_to_row = None;
            if let Some(ref doc) = self.doc {
                if doc.primary_table_idx == Some(new_tbl) {
                    if let Some(t_idx) = self.selected_track_idx {
                        if let Some(pt) = doc.track.get(t_idx) {
                            self.table_state.jump_to_row(pt.record_row_idx);
                        }
                    }
                }
            }
        }

        // Main Central Panel: Top (Map + Timeline) + Bottom (Virtualized Table)
        let mut jump_track: Option<usize> = None;
        let mut clicked_table_row: Option<usize> = None;
        let mut export_csv = false;
        let mut center_map_on_section = false;

        egui::CentralPanel::default().show(ui, |ui| {
            let doc = self.doc.as_ref().unwrap();
            let show_top = (self.show_map || self.show_timeline) && !doc.track.is_empty();
            let selected_range = self.timeline_state.selected_range;

            if show_top {
                let top_h = (ui.available_height() * 0.48).clamp(240.0, 460.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), top_h),
                    egui::Layout::left_to_right(egui::Align::Min),
                    |ui| {
                        let total_w = ui.available_width();
                        if self.show_map && self.show_timeline {
                            let map_w = (total_w * 0.40).max(220.0);
                            let timeline_w = (total_w - map_w - 10.0).max(260.0);

                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.set_min_size(egui::vec2(map_w - 14.0, top_h - 14.0));
                                ui.set_max_size(egui::vec2(map_w - 14.0, top_h - 14.0));
                                ui.vertical(|ui| {
                                    if let Some(idx) = self.map_state.show(
                                        ui,
                                        doc,
                                        self.selected_track_idx,
                                        selected_range,
                                    ) {
                                        jump_track = Some(idx);
                                    }
                                });
                            });

                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.set_min_size(egui::vec2(timeline_w - 14.0, top_h - 14.0));
                                ui.set_max_size(egui::vec2(timeline_w - 14.0, top_h - 14.0));
                                ui.vertical(|ui| {
                                    let out = self.timeline_state.show(
                                        ui,
                                        doc,
                                        self.selected_track_idx,
                                    );
                                    if let Some(idx) = out.clicked_track_idx {
                                        jump_track = Some(idx);
                                    }
                                    if out.center_map_on_section {
                                        center_map_on_section = true;
                                    }
                                    if let Some(fmt) = out.export_section_format {
                                        pending_export =
                                            Some((fmt, self.timeline_state.selected_range));
                                    }
                                });
                            });
                        } else if self.show_map {
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.set_min_size(egui::vec2(total_w - 14.0, top_h - 14.0));
                                ui.set_max_size(egui::vec2(total_w - 14.0, top_h - 14.0));
                                ui.vertical(|ui| {
                                    if let Some(idx) = self.map_state.show(
                                        ui,
                                        doc,
                                        self.selected_track_idx,
                                        selected_range,
                                    ) {
                                        jump_track = Some(idx);
                                    }
                                });
                            });
                        } else if self.show_timeline {
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.set_min_size(egui::vec2(total_w - 14.0, top_h - 14.0));
                                ui.set_max_size(egui::vec2(total_w - 14.0, top_h - 14.0));
                                ui.vertical(|ui| {
                                    let out = self.timeline_state.show(
                                        ui,
                                        doc,
                                        self.selected_track_idx,
                                    );
                                    if let Some(idx) = out.clicked_track_idx {
                                        jump_track = Some(idx);
                                    }
                                    if out.center_map_on_section {
                                        center_map_on_section = true;
                                    }
                                    if let Some(fmt) = out.export_section_format {
                                        pending_export =
                                            Some((fmt, self.timeline_state.selected_range));
                                    }
                                });
                            });
                        }
                    },
                );
                ui.add_space(6.0);
            }

            // Data Table
            if let Some(table) = doc.tables.get(self.selected_table_idx) {
                let section_row_range = if doc.primary_table_idx == Some(self.selected_table_idx) {
                    self.timeline_state.selected_range.and_then(|(lo, hi)| {
                        let r0 = doc.track.get(lo)?.record_row_idx;
                        let r1 = doc.track.get(hi)?.record_row_idx;
                        Some((r0.min(r1), r0.max(r1)))
                    })
                } else {
                    None
                };
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    let action = self.table_state.show(ui, table, section_row_range);
                    clicked_table_row = action.clicked_row_idx;
                    export_csv = action.export_csv_requested;
                });
            }
        });

        if center_map_on_section {
            if let (Some(doc), Some((lo, hi))) = (&self.doc, self.timeline_state.selected_range) {
                if let Some(stats) = doc.section_stats(lo, hi) {
                    if let Some(b) = stats.bounds {
                        self.map_state.fit_to_bounds(b);
                    }
                }
            }
        }

        if let Some(track_idx) = jump_track {
            self.select_track_point(track_idx);
        } else if let Some(row_idx) = clicked_table_row {
            // Sync map & timeline when user clicks a row in any table!
            let target_track = self.doc.as_ref().and_then(|doc| {
                if doc.primary_table_idx == Some(self.selected_table_idx) {
                    doc.track.iter().position(|p| p.record_row_idx == row_idx)
                } else {
                    let row = doc.tables.get(self.selected_table_idx)?.rows.get(row_idx)?;
                    if let Some(ts) = row.timestamp_secs {
                        doc.nearest_track_idx_by_timestamp(ts)
                    } else if let (Some(lat), Some(lon)) = (row.lat_deg, row.lon_deg) {
                        doc.nearest_track_idx_by_geo(lat, lon)
                    } else {
                        None
                    }
                }
            });
            if let Some(t_idx) = target_track {
                self.selected_track_idx = Some(t_idx);
            }
        }

        if let Some((fmt, range)) = pending_export {
            self.export_activity_dialog(fmt, range);
        }

        if export_csv {
            self.export_current_table_csv();
        }
    }
}

fn render_summary_pills(ui: &mut egui::Ui, doc: &ActivityDocument) {
    let s = &doc.summary;
    if let Some(ref sport) = s.sport {
        pill(ui, "Deporte", sport, Color32::from_rgb(51, 65, 85));
    }
    if let Some(dur) = s.duration_secs {
        pill(ui, "Duración", &format_duration(dur), Color32::from_rgb(51, 65, 85));
    }
    if let Some(dist) = s.total_distance_m {
        pill(ui, "Dist", &format_distance(dist), Color32::from_rgb(51, 65, 85));
    }
    if let Some(gain) = s.elevation_gain_m {
        pill(ui, "Desnivel", &format!("+{:.0} m", gain), Color32::from_rgb(51, 65, 85));
    }
    if let Some(hr) = s.avg_hr {
        pill(ui, "FC med", &format!("{:.0} bpm", hr), Color32::from_rgb(127, 29, 29));
    }
    if let Some(pwr) = s.avg_power {
        pill(ui, "Pot med", &format!("{:.0} W", pwr), Color32::from_rgb(120, 53, 15));
    }
    if s.extension_fields_count > 0 {
        pill(
            ui,
            "Ext",
            &s.extension_fields_count.to_string(),
            Color32::from_rgb(88, 28, 135),
        );
    }
}

fn pill(ui: &mut egui::Ui, label: &str, value: &str, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("{}: {}", label, value))
                    .small()
                    .color(Color32::WHITE),
            );
        });
}

fn render_extensions_sidebar(ui: &mut egui::Ui, doc: &ActivityDocument) {
    if doc.developer_fields.is_empty() {
        ui.weak("No se detectaron campos de extensión / Developer Fields en este archivo.");
        return;
    }

    egui::ScrollArea::vertical().show(ui, |ui| {
        for df in &doc.developer_fields {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&df.name)
                            .strong()
                            .color(Color32::from_rgb(192, 132, 252)),
                    );
                    if !df.units.is_empty() {
                        ui.label(RichText::new(format!("[{}]", df.units)).small().weak());
                    }
                });
                ui.label(RichText::new(&df.source_label).small().weak());
                let mut details = format!("Muestras: {}", df.sample_count);
                if let Some(num) = df.field_def_num {
                    details.push_str(&format!(" · Field #{}", num));
                }
                if let Some(ref msg) = df.native_mesg_num {
                    details.push_str(&format!(" · Msg: {}", msg));
                }
                ui.label(RichText::new(details).small().monospace());
            });
            ui.add_space(4.0);
        }
    });
}

fn render_point_inspector(
    ui: &mut egui::Ui,
    doc: &ActivityDocument,
    selected_track_idx: Option<usize>,
) {
    let Some(t_idx) = selected_track_idx else {
        ui.weak("Seleccioná un punto en el mapa, timeline o tabla para inspeccionar todos sus campos.");
        return;
    };
    let Some(pt) = doc.track.get(t_idx) else {
        return;
    };
    let Some(p_idx) = doc.primary_table_idx else {
        return;
    };
    let Some(table) = doc.tables.get(p_idx) else {
        return;
    };
    let Some(row) = table.rows.get(pt.record_row_idx) else {
        return;
    };

    ui.strong(format!("Registro #{}", row.row_index));
    ui.label(
        RichText::new(format!(
            "{} · {}",
            format_duration(pt.elapsed_secs),
            format_distance(pt.distance_m)
        ))
        .small()
        .weak(),
    );
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| {
        // Extensions first so they are immediately visible!
        let has_ext = table
            .columns
            .iter()
            .enumerate()
            .any(|(i, c)| c.is_extension && row.values.get(i).is_some_and(|v| !v.is_empty()));

        if has_ext {
            ui.label(
                RichText::new("Extensiones / Developer Fields")
                    .strong()
                    .color(Color32::from_rgb(192, 132, 252)),
            );
            egui::Grid::new("inspector_ext_grid")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    for (i, col) in table.columns.iter().enumerate() {
                        if !col.is_extension {
                            continue;
                        }
                        if let Some(val) = row.values.get(i) {
                            if !val.is_empty() {
                                ui.label(
                                    RichText::new(&col.name)
                                        .small()
                                        .color(Color32::from_rgb(216, 180, 254)),
                                );
                                let v_str = if col.units.is_empty() {
                                    val.display_string()
                                } else {
                                    format!("{} {}", val.display_string(), col.units)
                                };
                                ui.label(RichText::new(v_str).small().monospace());
                                ui.end_row();
                            }
                        }
                    }
                });
            ui.add_space(8.0);
        }

        ui.label(RichText::new("Campos estándar").strong());
        egui::Grid::new("inspector_std_grid")
            .num_columns(2)
            .striped(true)
            .show(ui, |ui| {
                for (i, col) in table.columns.iter().enumerate() {
                    if col.is_extension {
                        continue;
                    }
                    if let Some(val) = row.values.get(i) {
                        if !val.is_empty() {
                            ui.label(RichText::new(&col.name).small().weak());
                            let v_str = if col.units.is_empty() {
                                val.display_string()
                            } else {
                                format!("{} {}", val.display_string(), col.units)
                            };
                            ui.label(RichText::new(v_str).small().monospace());
                            ui.end_row();
                        }
                    }
                }
            });
    });
}
