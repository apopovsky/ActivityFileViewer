use eframe::egui::{self, Color32, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};

use crate::model::{DataRow, DataTable};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnFilter {
    All,
    StandardOnly,
    ExtensionsOnly,
}

impl ColumnFilter {
    pub fn label(self) -> &'static str {
        match self {
            ColumnFilter::All => "Todos",
            ColumnFilter::StandardOnly => "Normales",
            ColumnFilter::ExtensionsOnly => "Extensiones",
        }
    }
}

pub struct TableAction {
    pub clicked_row_idx: Option<usize>,
    pub export_csv_requested: bool,
}

pub struct TableViewState {
    pub column_filter: ColumnFilter,
    pub column_search: String,
    pub row_search: String,
    pub filter_to_section: bool,
    pub scroll_to_row: Option<usize>,
    pub selected_row_idx: Option<usize>,
}

impl Default for TableViewState {
    fn default() -> Self {
        Self {
            column_filter: ColumnFilter::All,
            column_search: String::new(),
            row_search: String::new(),
            filter_to_section: false,
            scroll_to_row: None,
            selected_row_idx: None,
        }
    }
}

impl TableViewState {
    pub fn jump_to_row(&mut self, row_idx: usize) {
        self.selected_row_idx = Some(row_idx);
        self.scroll_to_row = Some(row_idx);
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        table: &DataTable,
        section_row_range: Option<(usize, usize)>,
    ) -> TableAction {
        let mut action = TableAction {
            clicked_row_idx: None,
            export_csv_requested: false,
        };

        let ext_count = table.extension_column_count();

        // Filter bar
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Tabla: {}", table.name));
            ui.label(
                RichText::new(format!(
                    "({} filas · {} cols · {} ext)",
                    table.rows.len(),
                    table.columns.len(),
                    ext_count
                ))
                .small()
                .weak(),
            );

            ui.separator();

            for f in [
                ColumnFilter::All,
                ColumnFilter::StandardOnly,
                ColumnFilter::ExtensionsOnly,
            ] {
                let mut label = f.label().to_string();
                if f == ColumnFilter::ExtensionsOnly && ext_count > 0 {
                    label = format!("Extensiones ({})", ext_count);
                }
                ui.selectable_value(&mut self.column_filter, f, label);
            }

            ui.separator();
            ui.label("Col:");
            ui.add(
                egui::TextEdit::singleline(&mut self.column_search)
                    .hint_text("filtrar columnas...")
                    .desired_width(120.0),
            );

            ui.label("Buscar:");
            ui.add(
                egui::TextEdit::singleline(&mut self.row_search)
                    .hint_text("buscar valor...")
                    .desired_width(130.0),
            );

            if !self.column_search.is_empty() || !self.row_search.is_empty() {
                if ui.small_button("✕").on_hover_text("Limpiar filtros").clicked() {
                    self.column_search.clear();
                    self.row_search.clear();
                }
            }

            if section_row_range.is_some() {
                ui.separator();
                ui.checkbox(&mut self.filter_to_section, "Solo sección")
                    .on_hover_text("Mostrar únicamente las filas dentro de la sección seleccionada en el gráfico");
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Exportar CSV")
                    .on_hover_text("Guardar esta tabla como archivo CSV")
                    .clicked()
                {
                    action.export_csv_requested = true;
                }
                if let Some(sel) = self.selected_row_idx {
                    if ui
                        .small_button("Ir a selección")
                        .on_hover_text("Desplazar la tabla al registro seleccionado")
                        .clicked()
                    {
                        self.scroll_to_row = Some(sel);
                    }
                }
            });
        });

        ui.add_space(4.0);

        // Resolve visible column indices
        let col_query = self.column_search.trim().to_ascii_lowercase();
        let visible_cols: Vec<usize> = table
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| match self.column_filter {
                ColumnFilter::All => true,
                ColumnFilter::StandardOnly => !c.is_extension,
                ColumnFilter::ExtensionsOnly => c.is_extension,
            })
            .filter(|(_, c)| {
                col_query.is_empty()
                    || c.name.to_ascii_lowercase().contains(&col_query)
                    || c.units.to_ascii_lowercase().contains(&col_query)
            })
            .map(|(i, _)| i)
            .collect();

        if visible_cols.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.weak("Ninguna columna coincide con el filtro actual.");
            });
            return action;
        }

        // Resolve visible row indices (O(1) pass when no row_search and no section filter)
        let row_query = self.row_search.trim().to_ascii_lowercase();
        let active_section = if self.filter_to_section {
            section_row_range
        } else {
            None
        };
        let filtered_rows: Option<Vec<usize>> = if row_query.is_empty() && active_section.is_none() {
            None
        } else {
            Some(
                table
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| match active_section {
                        Some((lo, hi)) => *i >= lo && *i <= hi,
                        None => true,
                    })
                    .filter(|(_, r)| row_query.is_empty() || row_matches_query(r, &visible_cols, &row_query))
                    .map(|(i, _)| i)
                    .collect(),
            )
        };

        let total_visible_rows = filtered_rows
            .as_ref()
            .map(|v| v.len())
            .unwrap_or(table.rows.len());

        // Map scroll_to_row (original index) into visible row index
        let scroll_target_visible = self.scroll_to_row.take().and_then(|orig_idx| {
            if let Some(ref frows) = filtered_rows {
                frows.iter().position(|&r| r == orig_idx)
            } else if orig_idx < table.rows.len() {
                Some(orig_idx)
            } else {
                None
            }
        });

        let available_height = ui.available_height().max(120.0);

        egui::ScrollArea::horizontal()
            .id_salt(format!("hscroll_{}", table.name))
            .show(ui, |ui| {
                let mut builder = TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .min_scrolled_height(0.0)
                    .max_scroll_height(available_height)
                    .sense(Sense::click())
                    .column(Column::initial(54.0).at_least(40.0)); // Row #

                for &col_idx in &visible_cols {
                    let col = &table.columns[col_idx];
                    let init_w = match col.name.as_str() {
                        "timestamp" | "time" | "start_time" => 150.0,
                        "position_lat" | "position_long" | "lat" | "lon" => 105.0,
                        _ => (col.header_label().len() as f32 * 8.0 + 28.0).clamp(85.0, 210.0),
                    };
                    builder = builder.column(Column::initial(init_w).at_least(60.0));
                }

                if let Some(vis_row) = scroll_target_visible {
                    builder = builder.scroll_to_row(vis_row, Some(egui::Align::Center));
                }

                builder
                    .header(26.0, |mut header| {
                        header.col(|ui| {
                            ui.strong("#");
                        });
                        for &col_idx in &visible_cols {
                            let col = &table.columns[col_idx];
                            header.col(|ui| {
                                if col.is_extension {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("EXT")
                                                .small()
                                                .strong()
                                                .color(Color32::WHITE)
                                                .background_color(Color32::from_rgb(126, 34, 206)),
                                        );
                                        ui.label(
                                            RichText::new(col.header_label())
                                                .strong()
                                                .color(Color32::from_rgb(192, 132, 252)),
                                        );
                                    });
                                } else {
                                    ui.strong(col.header_label());
                                }
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(22.0, total_visible_rows, |mut row_ui| {
                            let vis_idx = row_ui.index();
                            let orig_idx = filtered_rows
                                .as_ref()
                                .map(|v| v[vis_idx])
                                .unwrap_or(vis_idx);
                            let data_row = &table.rows[orig_idx];

                            let is_selected = self.selected_row_idx == Some(orig_idx);
                            row_ui.set_selected(is_selected);

                            row_ui.col(|ui| {
                                ui.label(
                                    RichText::new(data_row.row_index.to_string())
                                        .monospace()
                                        .weak(),
                                );
                            });

                            for &col_idx in &visible_cols {
                                let is_ext = table.columns[col_idx].is_extension;
                                row_ui.col(|ui| {
                                    if let Some(val) = data_row.values.get(col_idx) {
                                        if !val.is_empty() {
                                            let txt = val.display_string();
                                            let rich = if is_ext {
                                                RichText::new(txt)
                                                    .monospace()
                                                    .color(Color32::from_rgb(216, 180, 254))
                                            } else {
                                                RichText::new(txt).monospace()
                                            };
                                            ui.label(rich);
                                        }
                                    }
                                });
                            }

                            if row_ui.response().clicked() {
                                self.selected_row_idx = Some(orig_idx);
                                action.clicked_row_idx = Some(orig_idx);
                            }
                        });
                    });
            });

        action
    }
}

fn row_matches_query(row: &DataRow, visible_cols: &[usize], query: &str) -> bool {
    if row.row_index.to_string().contains(query) {
        return true;
    }
    for &col_idx in visible_cols {
        if let Some(val) = row.values.get(col_idx) {
            if !val.is_empty() && val.display_string().to_ascii_lowercase().contains(query) {
                return true;
            }
        }
    }
    false
}
