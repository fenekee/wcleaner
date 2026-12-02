#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appdata;
mod cleaner;
mod debloat;
mod registry_audit;
mod ui_theme;
mod utils;

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use eframe::egui;
use eframe::egui::{Color32, FontId, Margin, Pos2, Rect, Rounding, Sense, Stroke, Vec2};

use crate::appdata::StaleEntry;
use crate::cleaner::CleanTask;
use crate::debloat::AppxItem;
use crate::registry_audit::OrphanItem;
use crate::ui_theme::*;
use crate::utils::{format_bytes, is_elevated, remove_path, CleanStats};

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Clean,
    AppData,
    Orphans,
    Debloat,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Clean, Tab::AppData, Tab::Orphans, Tab::Debloat];

    fn label(&self) -> &'static str {
        match self {
            Tab::Clean => "Nettoyage",
            Tab::AppData => "AppData",
            Tab::Orphans => "Registre & Restes",
            Tab::Debloat => "Debloat & Apps",
        }
    }

    fn index(&self) -> usize {
        match self {
            Tab::Clean => 0,
            Tab::AppData => 1,
            Tab::Orphans => 2,
            Tab::Debloat => 3,
        }
    }
}

enum BgResult {
    Done(String),
    CleanFinished(CleanStats, f64),
    OrphansScanned(Vec<StaleEntry>),
    SystemOrphansScanned(Vec<OrphanItem>),
    AppxListed(Result<Vec<AppxItem>, String>),
}

struct WCleanerApp {
    tab: Tab,
    elevated: bool,
    busy: bool,
    dry_run: bool,
    tasks: Vec<CleanTask>,
    task_search: String,
    selected_category: String,

    // AppData
    appdata_days: u64,
    appdata_min_mb: u64,
    orphans: Vec<StaleEntry>,

    // Registry/System orphans
    sys_orphans: Vec<OrphanItem>,

    // Debloat
    remove_webview2: bool,
    confirm_edge: bool,
    confirm_onedrive: bool,
    appx_filter: String,
    appx_list: Vec<AppxItem>,

    // Logs & Toast
    show_journal: bool,
    logs: Vec<(String, Color32)>,
    log_rx: Receiver<String>,
    log_tx: Sender<String>,
    res_rx: Receiver<BgResult>,
    res_tx: Sender<BgResult>,
    last_total: CleanStats,
    last_duration: f64,
    toast: Option<(String, f64)>,
}

impl WCleanerApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let (log_tx, log_rx) = mpsc::channel();
        let (res_tx, res_rx) = mpsc::channel();
        Self {
            tab: Tab::Clean,
            elevated: is_elevated(),
            busy: false,
            dry_run: false,
            tasks: cleaner::default_tasks(),
            task_search: String::new(),
            selected_category: "Toutes".to_string(),
            appdata_days: 90,
            appdata_min_mb: 5,
            orphans: Vec::new(),
            sys_orphans: Vec::new(),
            remove_webview2: false,
            confirm_edge: false,
            confirm_onedrive: false,
            appx_filter: String::new(),
            appx_list: Vec::new(),
            show_journal: true,
            logs: vec![(
                "Prêt. Aucun fichier de téléchargement ne sera touché.".into(),
                TEXT_SECONDARY,
            )],
            log_rx,
            log_tx,
            res_rx,
            res_tx,
            last_total: CleanStats::default(),
            last_duration: 0.0,
            toast: None,
        }
    }

    fn notify(&mut self, ctx: &egui::Context, msg: impl Into<String>) {
        let now = ctx.input(|i| i.time);
        self.toast = Some((msg.into(), now + 3.2));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.log_rx.try_recv() {
            let color = if msg.starts_with("  ✓") || msg.starts_with("[OK]") {
                EMERALD_400
            } else if msg.starts_with("  ⚠") || msg.starts_with("[!]") {
                AMBER_400
            } else if msg.starts_with("===") {
                INDIGO_300
            } else {
                TEXT_SECONDARY
            };
            self.logs.push((msg, color));
        }
        while let Ok(res) = self.res_rx.try_recv() {
            self.busy = false;
            match res {
                BgResult::Done(msg) => {
                    self.notify(ctx, msg);
                }
                BgResult::CleanFinished(stats, elapsed) => {
                    self.last_total = stats;
                    self.last_duration = elapsed;
                    self.notify(
                        ctx,
                        format!(
                            "Nettoyage terminé : {} libérés ({:.1}s)",
                            format_bytes(stats.bytes_freed),
                            elapsed
                        ),
                    );
                }
                BgResult::OrphansScanned(list) => {
                    let count = list.len();
                    self.logs.push((
                        format!("🔍 {} dossiers potentiellement orphelins.", count),
                        SKY_400,
                    ));
                    self.orphans = list;
                    self.notify(ctx, format!("{} dossiers orphelins trouvés", count));
                }
                BgResult::SystemOrphansScanned(list) => {
                    let count = list.len();
                    self.logs.push((
                        format!("🔍 {} éléments orphelins détectés (registre + dossiers).", count),
                        SKY_400,
                    ));
                    self.sys_orphans = list;
                    self.notify(ctx, format!("{} restes système détectés", count));
                }
                BgResult::AppxListed(Ok(list)) => {
                    let count = list.len();
                    self.logs
                        .push((format!("📦 {} paquets Appx trouvés.", count), SKY_400));
                    self.appx_list = list;
                    self.notify(ctx, format!("{} paquets Appx chargés", count));
                }
                BgResult::AppxListed(Err(e)) => {
                    self.logs.push((format!("⚠ Erreur Appx : {}", e), ROSE_400));
                    self.notify(ctx, "Erreur lors du listing Appx");
                }
            }
        }
    }

    fn start_clean(&mut self, ctx: &egui::Context) {
        let enabled: Vec<String> = self
            .tasks
            .iter()
            .filter(|t| t.enabled)
            .map(|t| t.id.to_string())
            .collect();
        if enabled.is_empty() {
            self.notify(ctx, "Aucune tâche sélectionnée");
            return;
        }
        self.busy = true;
        self.logs.clear();
        self.last_total = CleanStats::default();
        self.last_duration = 0.0;
        let dry = self.dry_run;
        let ltx = self.log_tx.clone();
        let rtx = self.res_tx.clone();
        self.notify(
            ctx,
            if dry {
                "Simulation démarrée..."
            } else {
                "Nettoyage en cours..."
            },
        );
        thread::spawn(move || {
            let start = Instant::now();
            let mut total = CleanStats::default();
            for task_id in &enabled {
                let _ = ltx.send(format!("→ {}", task_id));
                let s = cleaner::run_task(task_id, dry, &ltx);
                if s.bytes_freed > 0 || s.files_deleted > 0 {
                    let _ = ltx.send(format!(
                        "  ✓ {} — {} ({} fichiers)",
                        task_id,
                        format_bytes(s.bytes_freed),
                        s.files_deleted
                    ));
                }
                total.add(s);
            }
            let elapsed = start.elapsed().as_secs_f64();
            let _ = ltx.send(format!(
                "=== TOTAL : {} libérés ({} fichiers) en {:.1}s ===",
                format_bytes(total.bytes_freed),
                total.files_deleted,
                elapsed
            ));
            let _ = rtx.send(BgResult::CleanFinished(total, elapsed));
        });
    }
}

impl eframe::App for WCleanerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);

        let now = ctx.input(|i| i.time);
        if self.busy {
            ctx.request_repaint();
        }
        if let Some((_, expires)) = &self.toast {
            if now > *expires {
                self.toast = None;
            } else {
                ctx.request_repaint();
            }
        }

        // ── 1. Interactive BiechyFinder Dot-Grid Background ──
        paint_background_grid(ctx, self.busy, now);

        // ── 2. Sticky Glass Navbar ──
        egui::TopBottomPanel::top("navbar")
            .frame(
                egui::Frame::default()
                    .fill(BG_NAVBAR)
                    .inner_margin(Margin::symmetric(18.0, 10.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Brand badge (gradient Indigo -> Violet)
                    let (badge_rect, _) =
                        ui.allocate_exact_size(Vec2::new(36.0, 36.0), Sense::hover());
                    paint_gradient_rect(
                        ui.painter(),
                        badge_rect,
                        Rounding::same(10.0),
                        INDIGO_600,
                        VIOLET_600,
                    );
                    ui.painter().text(
                        badge_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "W",
                        FontId::proportional(17.0),
                        Color32::WHITE,
                    );
                    if self.busy {
                        let ping_pos = Pos2::new(badge_rect.right() - 2.0, badge_rect.top() + 2.0);
                        ui.painter().circle_filled(ping_pos, 4.5, SKY_400);
                    }

                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("WCleaner")
                                    .font(FontId::proportional(16.0))
                                    .color(Color32::WHITE)
                                    .strong(),
                            );
                            badge_pill(
                                ui,
                                "v1.1",
                                INDIGO_300,
                                Color32::from_rgba_unmultiplied(99, 102, 241, 28),
                                Color32::from_rgba_unmultiplied(99, 102, 241, 80),
                            );
                        });
                        ui.label(
                            egui::RichText::new("Nettoyeur Windows & Debloat")
                                .font(FontId::proportional(11.0))
                                .color(TEXT_SECONDARY),
                        );
                    });

                    ui.add_space(10.0);
                    // Vertical separator
                    let (sep_rect, _) =
                        ui.allocate_exact_size(Vec2::new(1.0, 22.0), Sense::hover());
                    ui.painter().rect_filled(sep_rect, 0.0, BORDER_SUBTLE);
                    ui.add_space(6.0);

                    // Elevation status pill
                    let (dot_col, status_txt, status_col) = if self.elevated {
                        (EMERALD_400, "Administrateur", TEXT_PRIMARY)
                    } else {
                        (AMBER_400, "Mode standard", AMBER_400)
                    };
                    egui::Frame::default()
                        .fill(Color32::from_rgba_unmultiplied(24, 24, 27, 180))
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(99.0))
                        .inner_margin(Margin::symmetric(10.0, 4.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (d_rect, _) =
                                    ui.allocate_exact_size(Vec2::new(7.0, 7.0), Sense::hover());
                                ui.painter().circle_filled(d_rect.center(), 3.5, dot_col);
                                ui.label(
                                    egui::RichText::new(status_txt)
                                        .font(FontId::proportional(11.5))
                                        .color(status_col),
                                );
                            });
                        });

                    // Center: Animated Pill-Tab Switcher
                    ui.add_space(16.0);
                    egui::Frame::default()
                        .fill(Color32::from_rgba_unmultiplied(24, 24, 27, 215))
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(11.0))
                        .inner_margin(Margin::same(4.0))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let pill_pos = ui.ctx().animate_value_with_time(
                                ui.make_persistent_id("nav_pill_idx"),
                                self.tab.index() as f32,
                                0.18,
                            );

                            let mut tab_rects: [Rect; 4] = [Rect::NOTHING; 4];
                            let mut responses = Vec::with_capacity(4);

                            for (i, tab) in Tab::ALL.iter().enumerate() {
                                let text = tab.label();
                                let font = FontId::proportional(12.0);
                                let galley = ui.painter().layout_no_wrap(
                                    text.to_string(),
                                    font.clone(),
                                    Color32::WHITE,
                                );
                                let size = Vec2::new(galley.size().x + 24.0, 28.0);
                                let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                                tab_rects[i] = rect;
                                responses.push((*tab, rect, resp, galley));
                            }

                            // Interpolate sliding gradient pill rect
                            let idx_low = (pill_pos.floor() as usize).min(3);
                            let idx_high = (pill_pos.ceil() as usize).min(3);
                            let frac = pill_pos - pill_pos.floor();
                            let r_low = tab_rects[idx_low];
                            let r_high = tab_rects[idx_high];
                            let pill_rect = Rect::from_min_max(
                                Pos2::new(
                                    egui::lerp(r_low.left()..=r_high.left(), frac),
                                    r_low.top(),
                                ),
                                Pos2::new(
                                    egui::lerp(r_low.right()..=r_high.right(), frac),
                                    r_low.bottom(),
                                ),
                            );
                            paint_gradient_rect(
                                ui.painter(),
                                pill_rect,
                                Rounding::same(8.0),
                                INDIGO_600,
                                VIOLET_600,
                            );

                            for (tab, rect, resp, galley) in responses {
                                let selected = self.tab == tab;
                                let fg = if selected {
                                    Color32::WHITE
                                } else if resp.hovered() {
                                    TEXT_PRIMARY
                                } else {
                                    TEXT_SECONDARY
                                };
                                ui.painter()
                                    .galley(rect.center() - galley.size() * 0.5, galley, fg);
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if resp.clicked() {
                                    self.tab = tab;
                                }
                            }
                        });

                    // Right: Dry-Run quick pill + Journal toggle + Busy spinner
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let journal_label = if self.show_journal {
                            "Journal ✓"
                        } else {
                            "Journal"
                        };
                        if ui.add(ghost_button(journal_label)).clicked() {
                            self.show_journal = !self.show_journal;
                        }

                        let dry_bg = if self.dry_run {
                            Color32::from_rgba_unmultiplied(251, 191, 36, 30)
                        } else {
                            Color32::from_rgba_unmultiplied(24, 24, 27, 180)
                        };
                        let dry_border = if self.dry_run {
                            Color32::from_rgba_unmultiplied(251, 191, 36, 120)
                        } else {
                            BORDER_SUBTLE
                        };
                        let dry_fg = if self.dry_run { AMBER_400 } else { TEXT_SECONDARY };
                        let dry_btn = egui::Button::new(
                            egui::RichText::new("Simulation")
                                .font(FontId::proportional(11.5))
                                .color(dry_fg),
                        )
                        .fill(dry_bg)
                        .stroke(Stroke::new(1.0_f32, dry_border))
                        .rounding(Rounding::same(8.0));
                        if ui
                            .add(dry_btn)
                            .on_hover_text("Mode Dry-Run : simule sans supprimer aucun fichier")
                            .clicked()
                        {
                            self.dry_run = !self.dry_run;
                        }

                        if self.busy {
                            ui.spinner();
                        }
                    });
                });

                // Animated scan/clean progress bar at bottom of navbar
                if self.busy {
                    ui.add_space(6.0);
                    let (bar_rect, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 3.0),
                        Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(bar_rect, Rounding::same(2.0), BG_GLASS_SOLID);
                    let phase = ((now * 0.7) % 1.0) as f32;
                    let seg_w = bar_rect.width() * 0.35;
                    let x0 = bar_rect.left() + phase * (bar_rect.width() - seg_w);
                    let seg_rect = Rect::from_min_size(Pos2::new(x0, bar_rect.top()), Vec2::new(seg_w, 3.0));
                    paint_gradient_rect(
                        ui.painter(),
                        seg_rect,
                        Rounding::same(2.0),
                        SKY_400,
                        VIOLET_500,
                    );
                }
            });

        // ── 3. Collapsible Activity Journal Drawer ──
        if self.show_journal {
            egui::TopBottomPanel::bottom("log_panel")
                .resizable(true)
                .default_height(155.0)
                .min_height(90.0)
                .frame(
                    egui::Frame::default()
                        .fill(BG_NAVBAR)
                        .inner_margin(Margin::symmetric(18.0, 10.0))
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Journal d'activité")
                                .font(FontId::proportional(12.5))
                                .color(TEXT_PRIMARY)
                                .strong(),
                        );
                        badge_pill(
                            ui,
                            &format!("{}", self.logs.len()),
                            TEXT_SECONDARY,
                            BG_GLASS_SOLID,
                            BORDER_SUBTLE,
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(ghost_button("Effacer")).clicked() {
                                self.logs.clear();
                            }
                        });
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for (line, color) in &self.logs {
                                ui.label(
                                    egui::RichText::new(line)
                                        .font(FontId::monospace(11.5))
                                        .color(*color),
                                );
                            }
                        });
                });
        }

        // ── 4. Central Content Panel ──
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(Color32::TRANSPARENT).inner_margin(Margin::same(18.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    match self.tab {
                        Tab::Clean => self.ui_clean(ctx, ui),
                        Tab::AppData => self.ui_appdata(ctx, ui),
                        Tab::Orphans => self.ui_orphans(ctx, ui),
                        Tab::Debloat => self.ui_debloat(ctx, ui),
                    }
                });
            });

        // ── 5. Floating Toast Notification (bottom-right, BiechyFinder style) ──
        if let Some((msg, _)) = &self.toast {
            let bottom_offset = if self.show_journal { -175.0 } else { -20.0 };
            egui::Area::new(egui::Id::new("toast_area"))
                .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-20.0, bottom_offset))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::default()
                        .fill(Color32::from_rgba_premultiplied(24, 24, 27, 240))
                        .stroke(Stroke::new(1.0_f32, BORDER_HOVER))
                        .rounding(Rounding::same(12.0))
                        .inner_margin(Margin::symmetric(14.0, 9.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (d_rect, _) =
                                    ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover());
                                ui.painter().circle_filled(d_rect.center(), 4.0, INDIGO_400);
                                ui.label(
                                    egui::RichText::new(msg)
                                        .font(FontId::proportional(12.0))
                                        .color(Color32::WHITE),
                                );
                            });
                        });
                });
        }
    }
}

impl WCleanerApp {
    fn ui_clean(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let categories: Vec<String> = {
            let mut cats = Vec::new();
            for t in &self.tasks {
                if !cats.contains(&t.category.to_string()) {
                    cats.push(t.category.to_string());
                }
            }
            cats
        };

        let enabled_count = self.tasks.iter().filter(|t| t.enabled).count();
        let total_count = self.tasks.len();

        // Spotlight Search + Primary Action Bar
        glass_card().show(ui, |ui| {
            ui.horizontal(|ui| {
                // Search input
                egui::Frame::default()
                    .fill(BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(9.0))
                    .inner_margin(Margin::symmetric(10.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("🔍")
                                    .font(FontId::proportional(13.0))
                                    .color(TEXT_MUTED),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut self.task_search)
                                    .hint_text("Filtrer les tâches (Chrome, Temp, NVIDIA, Cache...)")
                                    .frame(false)
                                    .desired_width(290.0),
                            );
                            if !self.task_search.is_empty()
                                && ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("✕")
                                                .font(FontId::proportional(11.0))
                                                .color(TEXT_SECONDARY),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE),
                                    )
                                    .clicked()
                            {
                                self.task_search.clear();
                            }
                        });
                    });

                ui.add_space(6.0);

                let cta_text = if self.dry_run {
                    "Simuler le nettoyage"
                } else {
                    "⚡ Nettoyer maintenant"
                };
                if gradient_button(ui, cta_text, !self.busy).clicked() {
                    self.start_clean(ctx);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(ghost_button("Aucun")).clicked() {
                        for t in &mut self.tasks {
                            t.enabled = false;
                        }
                    }
                    if ui.add(ghost_button("Tout")).clicked() {
                        for t in &mut self.tasks {
                            t.enabled = true;
                        }
                    }
                    badge_pill(
                        ui,
                        &format!("{}/{} actives", enabled_count, total_count),
                        INDIGO_300,
                        Color32::from_rgba_unmultiplied(99, 102, 241, 24),
                        Color32::from_rgba_unmultiplied(99, 102, 241, 65),
                    );
                    if self.last_total.bytes_freed > 0 {
                        badge_pill(
                            ui,
                            &format!(
                                "✓ {} ({:.1}s)",
                                format_bytes(self.last_total.bytes_freed),
                                self.last_duration
                            ),
                            EMERALD_400,
                            Color32::from_rgba_unmultiplied(52, 211, 153, 24),
                            Color32::from_rgba_unmultiplied(52, 211, 153, 65),
                        );
                    }
                });
            });
        });

        ui.add_space(4.0);

        // Category Filter Chips (SearchExplorer.svelte style)
        egui::ScrollArea::horizontal()
            .id_salt("cat_chips_scroll")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if chip_button(ui, "Toutes", self.selected_category == "Toutes").clicked() {
                        self.selected_category = "Toutes".to_string();
                    }
                    for cat in &categories {
                        if chip_button(ui, cat, self.selected_category == *cat).clicked() {
                            self.selected_category = cat.clone();
                        }
                    }
                });
            });

        ui.add_space(6.0);

        let search_lower = self.task_search.trim().to_lowercase();
        let visible_cats: Vec<String> = categories
            .into_iter()
            .filter(|cat| {
                (self.selected_category == "Toutes" || self.selected_category == *cat)
                    && self.tasks.iter().any(|t| {
                        t.category == cat.as_str()
                            && (search_lower.is_empty()
                                || t.label.to_lowercase().contains(&search_lower)
                                || t.desc.to_lowercase().contains(&search_lower))
                    })
            })
            .collect();

        if visible_cats.is_empty() {
            glass_card().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(16.0);
                    ui.label(
                        egui::RichText::new("Aucune tâche trouvée")
                            .font(FontId::proportional(14.0))
                            .color(TEXT_PRIMARY)
                            .strong(),
                    );
                    ui.label(
                        egui::RichText::new("Essayez un autre mot-clé ou réinitialisez le filtre.")
                            .font(FontId::proportional(12.0))
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(16.0);
                });
            });
            return;
        }

        let cols_count = if visible_cats.len() == 1 { 1 } else { 2 };
        let half = (visible_cats.len() + cols_count - 1) / cols_count;
        ui.columns(cols_count, |cols| {
            for (col_idx, col) in cols.iter_mut().enumerate() {
                let start = col_idx * half;
                let end = (start + half).min(visible_cats.len());
                if start >= end {
                    continue;
                }
                for cat_name in &visible_cats[start..end] {
                    glass_card().show(col, |ui| {
                        let cat_color = match cat_name.as_str() {
                            "Avancé ⚠️" => ROSE_400,
                            "Développeur" => SKY_400,
                            "GPU & Jeux" => VIOLET_500,
                            _ => INDIGO_300,
                        };
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(cat_name.as_str())
                                    .font(FontId::proportional(13.5))
                                    .color(cat_color)
                                    .strong(),
                            );
                        });
                        ui.add_space(4.0);
                        for task in self.tasks.iter_mut().filter(|t| {
                            t.category == cat_name.as_str()
                                && (search_lower.is_empty()
                                    || t.label.to_lowercase().contains(&search_lower)
                                    || t.desc.to_lowercase().contains(&search_lower))
                        }) {
                            ui.horizontal(|ui| {
                                toggle_switch(ui, &mut task.enabled);
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.horizontal(|ui| {
                                        let label_color = if task.admin_only && !self.elevated {
                                            TEXT_SECONDARY
                                        } else {
                                            TEXT_PRIMARY
                                        };
                                        ui.label(
                                            egui::RichText::new(task.label)
                                                .font(FontId::proportional(12.5))
                                                .color(label_color),
                                        );
                                        if task.admin_only {
                                            let (fg, bg, border) = if self.elevated {
                                                (
                                                    TEXT_MUTED,
                                                    Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                                                    BORDER_SUBTLE,
                                                )
                                            } else {
                                                (
                                                    AMBER_400,
                                                    Color32::from_rgba_unmultiplied(251, 191, 36, 22),
                                                    Color32::from_rgba_unmultiplied(251, 191, 36, 70),
                                                )
                                            };
                                            badge_pill(ui, "Admin", fg, bg, border);
                                        }
                                    });
                                    ui.label(
                                        egui::RichText::new(task.desc)
                                            .font(FontId::proportional(11.0))
                                            .color(TEXT_MUTED),
                                    );
                                });
                            });
                            ui.add_space(2.0);
                        }
                    });
                }
            }
        });
    }

    fn ui_appdata(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        glass_card().show(ui, |ui| {
            ui.horizontal(|ui| {
                badge_pill(
                    ui,
                    "Sûr",
                    EMERALD_400,
                    Color32::from_rgba_unmultiplied(52, 211, 153, 25),
                    Color32::from_rgba_unmultiplied(52, 211, 153, 75),
                );
                ui.label(
                    egui::RichText::new("Nettoyage sûr — Caches & logs internes")
                        .font(FontId::proportional(14.0))
                        .color(TEXT_PRIMARY)
                        .strong(),
                );
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Supprime uniquement les sous-dossiers régénérables (Cache, Code Cache, GPUCache, ShaderCache, Crashpad, logs, INetCache...). Vos configurations, sauvegardes et profils ne sont jamais touchés.",
                )
                .color(TEXT_SECONDARY)
                .font(FontId::proportional(12.0)),
            );
            ui.add_space(8.0);
            if gradient_button(ui, "Nettoyer les caches AppData", !self.busy).clicked() {
                self.busy = true;
                let dry = self.dry_run;
                let ltx = self.log_tx.clone();
                let rtx = self.res_tx.clone();
                self.notify(ctx, "Nettoyage AppData lancé...");
                thread::spawn(move || {
                    appdata::clean_appdata_safe(dry, &ltx);
                    let _ = rtx.send(BgResult::Done("Nettoyage AppData terminé".into()));
                });
            }
        });

        ui.add_space(6.0);

        glass_card().show(ui, |ui| {
            ui.horizontal(|ui| {
                badge_pill(
                    ui,
                    "Audit",
                    SKY_400,
                    Color32::from_rgba_unmultiplied(56, 189, 248, 25),
                    Color32::from_rgba_unmultiplied(56, 189, 248, 75),
                );
                ui.label(
                    egui::RichText::new("Audit des dossiers orphelins AppData")
                        .font(FontId::proportional(14.0))
                        .color(TEXT_PRIMARY)
                        .strong(),
                );
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Vérifie la vraie date du dernier fichier modifié récursivement, croise avec le Registre & Program Files. Vous choisissez manuellement quoi supprimer.",
                )
                .color(TEXT_SECONDARY)
                .font(FontId::proportional(12.0)),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Inactif depuis").color(TEXT_SECONDARY));
                ui.add(egui::DragValue::new(&mut self.appdata_days).range(7..=730).suffix(" j"));
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Taille min").color(TEXT_SECONDARY));
                ui.add(
                    egui::DragValue::new(&mut self.appdata_min_mb)
                        .range(1..=1000)
                        .suffix(" MB"),
                );
                ui.add_space(10.0);
                if gradient_button(ui, "Scanner AppData", !self.busy).clicked() {
                    self.busy = true;
                    let days = self.appdata_days;
                    let min_mb = self.appdata_min_mb;
                    let ltx = self.log_tx.clone();
                    let rtx = self.res_tx.clone();
                    let _ = ltx.send(format!("🔍 Scan AppData (> {} j, > {} MB)...", days, min_mb));
                    self.notify(ctx, "Scan AppData en cours...");
                    thread::spawn(move || {
                        let list = appdata::scan_appdata_orphans(days, min_mb);
                        let _ = rtx.send(BgResult::OrphansScanned(list));
                    });
                }
            });

            if !self.orphans.is_empty() {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                let selected_bytes: u64 =
                    self.orphans.iter().filter(|o| o.selected).map(|o| o.size).sum();

                for item in &mut self.orphans {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut item.selected, "");
                        let is_roaming = item.scope.starts_with("Roaming");
                        let (fg, bg, border) = if is_roaming {
                            (
                                ROSE_400,
                                Color32::from_rgba_unmultiplied(248, 113, 113, 25),
                                Color32::from_rgba_unmultiplied(248, 113, 113, 75),
                            )
                        } else {
                            (
                                TEXT_SECONDARY,
                                Color32::from_rgba_unmultiplied(255, 255, 255, 12),
                                BORDER_SUBTLE,
                            )
                        };
                        badge_pill(ui, &item.scope, fg, bg, border);
                        ui.label(
                            egui::RichText::new(format!(
                                "{} — {} ({} j)",
                                item.path.display(),
                                format_bytes(item.size),
                                item.days_old
                            ))
                            .font(FontId::proportional(12.0))
                            .color(TEXT_PRIMARY),
                        );
                    });
                }

                ui.add_space(8.0);
                if ui
                    .add_enabled(
                        !self.busy && selected_bytes > 0,
                        danger_button(&format!(
                            "Supprimer la sélection ({})",
                            format_bytes(selected_bytes)
                        )),
                    )
                    .clicked()
                {
                    let to_delete: Vec<_> =
                        self.orphans.iter().filter(|o| o.selected).cloned().collect();
                    self.orphans.retain(|o| !o.selected);
                    self.busy = true;
                    let ltx = self.log_tx.clone();
                    let rtx = self.res_tx.clone();
                    thread::spawn(move || {
                        let mut total = CleanStats::default();
                        for item in to_delete {
                            let s = remove_path(&item.path, false);
                            let _ = ltx.send(format!(
                                "  ✓ Supprimé {} ({})",
                                item.path.display(),
                                format_bytes(s.bytes_freed)
                            ));
                            total.add(s);
                        }
                        let freed = format_bytes(total.bytes_freed);
                        let _ = ltx.send(format!("=== Orphelins AppData : {} libérés ===", freed));
                        let _ = rtx.send(BgResult::Done(format!("{} libérés (AppData)", freed)));
                    });
                }
            }
        });
    }

    fn ui_orphans(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        glass_card().show(ui, |ui| {
            ui.horizontal(|ui| {
                badge_pill(
                    ui,
                    "Registre",
                    INDIGO_300,
                    Color32::from_rgba_unmultiplied(99, 102, 241, 25),
                    Color32::from_rgba_unmultiplied(99, 102, 241, 75),
                );
                ui.label(
                    egui::RichText::new("Restes d'applications supprimées")
                        .font(FontId::proportional(14.0))
                        .color(TEXT_PRIMARY)
                        .strong(),
                );
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Détecte : entrées Uninstall cassées, programmes au démarrage dont l'exe n'existe plus, clés Registre HKCU/HKLM\\Software orphelines, dossiers ProgramData inutilisés.",
                )
                .color(TEXT_SECONDARY)
                .font(FontId::proportional(12.0)),
            );
            ui.add_space(8.0);
            if gradient_button(ui, "Scanner le Registre & ProgramData", !self.busy).clicked() {
                self.busy = true;
                let ltx = self.log_tx.clone();
                let rtx = self.res_tx.clone();
                let _ = ltx.send("🔍 Scan Registre & ProgramData en cours...".into());
                self.notify(ctx, "Scan Registre & ProgramData...");
                thread::spawn(move || {
                    let list = registry_audit::scan_system_orphans();
                    let _ = rtx.send(BgResult::SystemOrphansScanned(list));
                });
            }
        });

        if !self.sys_orphans.is_empty() {
            ui.add_space(6.0);
            glass_card().show(ui, |ui| {
                let selected_count = self.sys_orphans.iter().filter(|o| o.selected).count();
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} éléments détectés", self.sys_orphans.len()))
                            .font(FontId::proportional(13.0))
                            .color(TEXT_PRIMARY)
                            .strong(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(ghost_button("Tout décocher")).clicked() {
                            for o in &mut self.sys_orphans {
                                o.selected = false;
                            }
                        }
                        if ui.add(ghost_button("Tout cocher")).clicked() {
                            for o in &mut self.sys_orphans {
                                o.selected = true;
                            }
                        }
                    });
                });
                ui.add_space(6.0);

                for item in &mut self.sys_orphans {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut item.selected, "");
                        let kind_color = match item.kind {
                            registry_audit::OrphanKind::BrokenUninstall => ROSE_400,
                            registry_audit::OrphanKind::BrokenStartup => AMBER_400,
                            registry_audit::OrphanKind::OrphanRegKey => SKY_400,
                            registry_audit::OrphanKind::OrphanProgramData => TEXT_SECONDARY,
                        };
                        badge_pill(
                            ui,
                            item.kind.label(),
                            kind_color,
                            Color32::from_rgba_unmultiplied(
                                kind_color.r(),
                                kind_color.g(),
                                kind_color.b(),
                                24,
                            ),
                            Color32::from_rgba_unmultiplied(
                                kind_color.r(),
                                kind_color.g(),
                                kind_color.b(),
                                70,
                            ),
                        );
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(
                                egui::RichText::new(&item.location)
                                    .font(FontId::monospace(11.0))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                egui::RichText::new(&item.reason)
                                    .font(FontId::proportional(11.0))
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
                }

                ui.add_space(8.0);
                if ui
                    .add_enabled(
                        !self.busy && selected_count > 0,
                        danger_button(&format!(
                            "Supprimer la sélection ({} éléments)",
                            selected_count
                        )),
                    )
                    .clicked()
                {
                    let to_del: Vec<_> =
                        self.sys_orphans.iter().filter(|o| o.selected).cloned().collect();
                    self.sys_orphans.retain(|o| !o.selected);
                    self.busy = true;
                    let ltx = self.log_tx.clone();
                    let rtx = self.res_tx.clone();
                    thread::spawn(move || {
                        for item in &to_del {
                            registry_audit::delete_orphan_item(item, &ltx);
                        }
                        let _ = ltx.send("=== Nettoyage des orphelins système terminé ===".into());
                        let _ = rtx.send(BgResult::Done("Orphelins système nettoyés".into()));
                    });
                }
            });
        }
    }

    fn ui_debloat(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.columns(2, |cols| {
            // Edge
            glass_card().show(&mut cols[0], |ui| {
                ui.horizontal(|ui| {
                    badge_pill(
                        ui,
                        "Edge",
                        SKY_400,
                        Color32::from_rgba_unmultiplied(56, 189, 248, 25),
                        Color32::from_rgba_unmultiplied(56, 189, 248, 75),
                    );
                    ui.label(
                        egui::RichText::new("Microsoft Edge")
                            .font(FontId::proportional(14.0))
                            .color(TEXT_PRIMARY)
                            .strong(),
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Tue les processus, lance setup.exe --force-uninstall, supprime les Appx et nettoie dossiers/raccourcis.",
                    )
                    .color(TEXT_SECONDARY)
                    .font(FontId::proportional(11.5)),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    toggle_switch(ui, &mut self.remove_webview2);
                    ui.label(
                        egui::RichText::new("Supprimer aussi WebView2 (déconseillé)")
                            .font(FontId::proportional(12.0))
                            .color(TEXT_SECONDARY),
                    );
                });
                ui.add_space(8.0);

                if !self.confirm_edge {
                    if ui
                        .add_enabled(!self.busy, danger_button("Forcer la suppression d'Edge"))
                        .clicked()
                    {
                        self.confirm_edge = true;
                    }
                } else {
                    ui.horizontal(|ui| {
                        if ui.add(danger_button("⚠ CONFIRMER")).clicked() {
                            self.confirm_edge = false;
                            self.busy = true;
                            let wv2 = self.remove_webview2;
                            let ltx = self.log_tx.clone();
                            let rtx = self.res_tx.clone();
                            self.notify(ctx, "Suppression d'Edge en cours...");
                            thread::spawn(move || {
                                debloat::force_remove_edge(wv2, &ltx);
                                let _ = rtx.send(BgResult::Done("Suppression d'Edge terminée".into()));
                            });
                        }
                        if ui.add(ghost_button("Annuler")).clicked() {
                            self.confirm_edge = false;
                        }
                    });
                }
            });

            // OneDrive & Debloat
            glass_card().show(&mut cols[1], |ui| {
                ui.horizontal(|ui| {
                    badge_pill(
                        ui,
                        "Bloatware",
                        VIOLET_500,
                        Color32::from_rgba_unmultiplied(139, 92, 246, 25),
                        Color32::from_rgba_unmultiplied(139, 92, 246, 75),
                    );
                    ui.label(
                        egui::RichText::new("OneDrive & Bloatware")
                            .font(FontId::proportional(14.0))
                            .color(TEXT_PRIMARY)
                            .strong(),
                    );
                });
                ui.add_space(6.0);

                if !self.confirm_onedrive {
                    if ui
                        .add_enabled(
                            !self.busy,
                            danger_button("Forcer la suppression de OneDrive"),
                        )
                        .clicked()
                    {
                        self.confirm_onedrive = true;
                    }
                } else {
                    ui.horizontal(|ui| {
                        if ui.add(danger_button("⚠ CONFIRMER")).clicked() {
                            self.confirm_onedrive = false;
                            self.busy = true;
                            let ltx = self.log_tx.clone();
                            let rtx = self.res_tx.clone();
                            self.notify(ctx, "Suppression de OneDrive en cours...");
                            thread::spawn(move || {
                                debloat::force_remove_onedrive(&ltx);
                                let _ = rtx
                                    .send(BgResult::Done("Suppression de OneDrive terminée".into()));
                            });
                        }
                        if ui.add(ghost_button("Annuler")).clicked() {
                            self.confirm_onedrive = false;
                        }
                    });
                }

                ui.add_space(8.0);
                if gradient_button(ui, "Debloat Preset", !self.busy).clicked() {
                    self.busy = true;
                    let ltx = self.log_tx.clone();
                    let rtx = self.res_tx.clone();
                    self.notify(ctx, "Debloat Preset lancé...");
                    thread::spawn(move || {
                        debloat::debloat_preset(&ltx);
                        let _ = rtx.send(BgResult::Done("Debloat Preset terminé".into()));
                    });
                }
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new("Cortana, Bing, GetHelp, Solitaire, YourPhone, ZuneMusic...")
                        .font(FontId::proportional(10.5))
                        .color(TEXT_MUTED),
                );
            });
        });

        ui.add_space(6.0);

        glass_card().show(ui, |ui| {
            ui.horizontal(|ui| {
                badge_pill(
                    ui,
                    "Appx",
                    INDIGO_300,
                    Color32::from_rgba_unmultiplied(99, 102, 241, 25),
                    Color32::from_rgba_unmultiplied(99, 102, 241, 75),
                );
                ui.label(
                    egui::RichText::new("Paquets Appx / Microsoft Store installés")
                        .font(FontId::proportional(14.0))
                        .color(TEXT_PRIMARY)
                        .strong(),
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                egui::Frame::default()
                    .fill(BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(Margin::symmetric(10.0, 5.0))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.appx_filter)
                                .hint_text("Filtrer un paquet Appx...")
                                .frame(false)
                                .desired_width(240.0),
                        );
                    });
                ui.add_space(6.0);
                if gradient_button(ui, "Lister les paquets", !self.busy).clicked() {
                    self.busy = true;
                    let rtx = self.res_tx.clone();
                    self.notify(ctx, "Chargement des paquets Appx...");
                    thread::spawn(move || {
                        let res = debloat::list_appx_items();
                        let _ = rtx.send(BgResult::AppxListed(res));
                    });
                }
            });

            ui.add_space(6.0);
            let filter_lower = self.appx_filter.to_lowercase();
            let mut to_remove: Option<AppxItem> = None;
            egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                for item in &self.appx_list {
                    if !filter_lower.is_empty() && !item.name.to_lowercase().contains(&filter_lower) {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !self.busy,
                                egui::Button::new(
                                    egui::RichText::new("✕")
                                        .font(FontId::proportional(12.0))
                                        .color(ROSE_400),
                                )
                                .fill(Color32::from_rgba_unmultiplied(248, 113, 113, 18))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    Color32::from_rgba_unmultiplied(248, 113, 113, 50),
                                ))
                                .rounding(Rounding::same(6.0)),
                            )
                            .clicked()
                        {
                            to_remove = Some(item.clone());
                        }
                        ui.label(
                            egui::RichText::new(&item.name)
                                .font(FontId::proportional(12.0))
                                .color(TEXT_PRIMARY),
                        );
                    });
                }
            });

            if let Some(pkg) = to_remove {
                self.appx_list.retain(|x| x.full_name != pkg.full_name);
                self.busy = true;
                let ltx = self.log_tx.clone();
                let rtx = self.res_tx.clone();
                self.notify(ctx, format!("Suppression de {}...", pkg.name));
                thread::spawn(move || {
                    debloat::remove_appx_package(&pkg, &ltx);
                    let _ = rtx.send(BgResult::Done(format!("{} supprimé", pkg.name)));
                });
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1060.0, 740.0])
            .with_min_inner_size([840.0, 560.0])
            .with_title("WCleaner"),
        ..Default::default()
    };
    eframe::run_native(
        "WCleaner",
        options,
        Box::new(|cc| {
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(WCleanerApp::new(cc)))
        }),
    )
}
