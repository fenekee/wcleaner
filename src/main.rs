#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appdata;
mod cleaner;
mod debloat;
mod registry_audit;
mod utils;

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use eframe::egui;
use eframe::egui::{Color32, FontId, Margin, Rounding, Stroke, Vec2};

use crate::appdata::StaleEntry;
use crate::cleaner::CleanTask;
use crate::debloat::AppxItem;
use crate::registry_audit::OrphanItem;
use crate::utils::{format_bytes, is_elevated, remove_path, CleanStats};

// ── Color Palette ──
const BG_DARKEST: Color32 = Color32::from_rgb(13, 13, 15);
const BG_DARK: Color32 = Color32::from_rgb(20, 20, 24);
const BG_SURFACE: Color32 = Color32::from_rgb(28, 28, 34);
const BG_CARD: Color32 = Color32::from_rgb(34, 34, 42);
const BG_HOVER: Color32 = Color32::from_rgb(44, 44, 55);
const BG_ACTIVE: Color32 = Color32::from_rgb(55, 55, 68);
const BORDER: Color32 = Color32::from_rgb(50, 50, 62);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(230, 230, 240);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(140, 140, 165);
const TEXT_MUTED: Color32 = Color32::from_rgb(90, 90, 110);
const ACCENT: Color32 = Color32::from_rgb(99, 102, 241);       // Indigo
const ACCENT_HOVER: Color32 = Color32::from_rgb(129, 140, 248);
const SUCCESS: Color32 = Color32::from_rgb(52, 211, 153);       // Emerald
const WARNING: Color32 = Color32::from_rgb(251, 191, 36);       // Amber
const DANGER: Color32 = Color32::from_rgb(248, 113, 113);       // Red
const INFO: Color32 = Color32::from_rgb(96, 165, 250);          // Blue

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.window_fill = BG_DARK;
    visuals.panel_fill = BG_DARK;
    visuals.faint_bg_color = BG_SURFACE;
    visuals.extreme_bg_color = BG_DARKEST;
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_HOVER);
    visuals.hyperlink_color = ACCENT_HOVER;

    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_SECONDARY);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(0.5_f32, BORDER);
    visuals.widgets.noninteractive.rounding = Rounding::same(8.0);

    visuals.widgets.inactive.bg_fill = BG_CARD;
    visuals.widgets.inactive.weak_bg_fill = BG_CARD;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_stroke = Stroke::new(0.5_f32, BORDER);
    visuals.widgets.inactive.rounding = Rounding::same(8.0);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_HOVER;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.hovered.rounding = Rounding::same(8.0);

    visuals.widgets.active.bg_fill = BG_ACTIVE;
    visuals.widgets.active.weak_bg_fill = BG_ACTIVE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_HOVER);
    visuals.widgets.active.rounding = Rounding::same(8.0);

    visuals.widgets.open.bg_fill = BG_ACTIVE;
    visuals.widgets.open.weak_bg_fill = BG_ACTIVE;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.open.rounding = Rounding::same(8.0);

    visuals.window_rounding = Rounding::same(10.0);
    visuals.menu_rounding = Rounding::same(8.0);
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.window_shadow = egui::epaint::Shadow::NONE;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(14.0, 7.0);
    style.spacing.window_margin = Margin::same(16.0);
    ctx.set_style(style);
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Clean,
    AppData,
    Orphans,
    Debloat,
}

impl Tab {
    fn label(&self) -> &'static str {
        match self {
            Tab::Clean => "🧹  Nettoyage",
            Tab::AppData => "📂  AppData",
            Tab::Orphans => "🔍  Registre & Restes",
            Tab::Debloat => "🗑  Debloat & Apps",
        }
    }
}

enum BgResult {
    Done,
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

    // Logs
    logs: Vec<(String, Color32)>,
    log_rx: Receiver<String>,
    log_tx: Sender<String>,
    res_rx: Receiver<BgResult>,
    res_tx: Sender<BgResult>,
    last_total: CleanStats,
    last_duration: f64,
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
            appdata_days: 90,
            appdata_min_mb: 5,
            orphans: Vec::new(),
            sys_orphans: Vec::new(),
            remove_webview2: false,
            confirm_edge: false,
            confirm_onedrive: false,
            appx_filter: String::new(),
            appx_list: Vec::new(),
            logs: vec![("Prêt. Aucun fichier de téléchargement ne sera touché.".into(), TEXT_SECONDARY)],
            log_rx,
            log_tx,
            res_rx,
            res_tx,
            last_total: CleanStats::default(),
            last_duration: 0.0,
        }
    }

    fn poll(&mut self) {
        while let Ok(msg) = self.log_rx.try_recv() {
            let color = if msg.starts_with("  ✓") || msg.starts_with("[OK]") {
                SUCCESS
            } else if msg.starts_with("  ⚠") || msg.starts_with("[!]") {
                WARNING
            } else if msg.starts_with("===") {
                ACCENT_HOVER
            } else {
                TEXT_SECONDARY
            };
            self.logs.push((msg, color));
        }
        while let Ok(res) = self.res_rx.try_recv() {
            self.busy = false;
            match res {
                BgResult::Done => {}
                BgResult::OrphansScanned(list) => {
                    self.logs.push((format!("🔍 {} dossiers potentiellement orphelins.", list.len()), INFO));
                    self.orphans = list;
                }
                BgResult::SystemOrphansScanned(list) => {
                    self.logs.push((format!("🔍 {} éléments orphelins détectés (registre + dossiers).", list.len()), INFO));
                    self.sys_orphans = list;
                }
                BgResult::AppxListed(Ok(list)) => {
                    self.logs.push((format!("📦 {} paquets Appx trouvés.", list.len()), INFO));
                    self.appx_list = list;
                }
                BgResult::AppxListed(Err(e)) => {
                    self.logs.push((format!("⚠ Erreur Appx : {}", e), DANGER));
                }
            }
        }
    }

    fn start_clean(&mut self) {
        self.busy = true;
        self.logs.clear();
        self.last_total = CleanStats::default();
        let enabled: Vec<String> = self.tasks.iter()
            .filter(|t| t.enabled)
            .map(|t| t.id.to_string())
            .collect();
        let dry = self.dry_run;
        let ltx = self.log_tx.clone();
        let rtx = self.res_tx.clone();
        thread::spawn(move || {
            let start = Instant::now();
            let mut total = CleanStats::default();
            for task_id in &enabled {
                let _ = ltx.send(format!("→ {}", task_id));
                let s = cleaner::run_task(task_id, dry, &ltx);
                if s.bytes_freed > 0 || s.files_deleted > 0 {
                    let _ = ltx.send(format!("  ✓ {} — {} ({} fichiers)", task_id, format_bytes(s.bytes_freed), s.files_deleted));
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
            let _ = rtx.send(BgResult::Done);
        });
    }
}

impl eframe::App for WCleanerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        if self.busy {
            ctx.request_repaint();
        }

        // ── Top bar ──
        egui::TopBottomPanel::top("top_bar")
            .frame(egui::Frame::default().fill(BG_DARKEST).inner_margin(Margin::symmetric(16.0, 10.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("WCleaner")
                        .font(FontId::proportional(22.0))
                        .color(TEXT_PRIMARY)
                        .strong());
                    ui.label(egui::RichText::new("v1.0")
                        .font(FontId::proportional(12.0))
                        .color(TEXT_MUTED));
                    ui.add_space(16.0);

                    if self.elevated {
                        ui.label(egui::RichText::new("● Administrateur")
                            .font(FontId::proportional(12.0))
                            .color(SUCCESS));
                    } else {
                        ui.label(egui::RichText::new("● Mode standard")
                            .font(FontId::proportional(12.0))
                            .color(WARNING));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.busy {
                            ui.spinner();
                            ui.label(egui::RichText::new("En cours...")
                                .font(FontId::proportional(12.0))
                                .color(ACCENT_HOVER));
                        }
                    });
                });
            });

        // ── Tab bar ──
        egui::TopBottomPanel::top("tab_bar")
            .frame(egui::Frame::default().fill(BG_DARKEST)
                .inner_margin(Margin::symmetric(16.0, 0.0))
                .stroke(Stroke::new(1.0, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for tab in [Tab::Clean, Tab::AppData, Tab::Orphans, Tab::Debloat] {
                        let selected = self.tab == tab;
                        let text = egui::RichText::new(tab.label())
                            .font(FontId::proportional(13.0))
                            .color(if selected { ACCENT_HOVER } else { TEXT_SECONDARY });
                        let btn = egui::Button::new(text)
                            .fill(if selected { BG_SURFACE } else { Color32::TRANSPARENT })
                            .stroke(if selected { Stroke::new(1.0, ACCENT) } else { Stroke::NONE })
                            .rounding(Rounding { nw: 8.0, ne: 8.0, sw: 0.0, se: 0.0 });
                        if ui.add(btn).clicked() {
                            self.tab = tab;
                        }
                    }
                });
            });

        // ── Log panel ──
        egui::TopBottomPanel::bottom("log_panel")
            .resizable(true)
            .default_height(170.0)
            .frame(egui::Frame::default().fill(BG_DARKEST).inner_margin(Margin::same(12.0)).stroke(Stroke::new(1.0, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Journal").font(FontId::proportional(13.0)).color(TEXT_SECONDARY).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(
                            egui::RichText::new("Effacer").font(FontId::proportional(11.0)).color(TEXT_MUTED)
                        ).fill(Color32::TRANSPARENT).stroke(Stroke::new(0.5_f32, BORDER))).clicked() {
                            self.logs.clear();
                        }
                    });
                });
                ui.add_space(4.0);
                egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                    for (line, color) in &self.logs {
                        ui.label(egui::RichText::new(line).font(FontId::monospace(11.5)).color(*color));
                    }
                });
            });

        // ── Central ──
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(BG_DARK).inner_margin(Margin::same(16.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    match self.tab {
                        Tab::Clean => self.ui_clean(ui),
                        Tab::AppData => self.ui_appdata(ui),
                        Tab::Orphans => self.ui_orphans(ui),
                        Tab::Debloat => self.ui_debloat(ui),
                    }
                });
            });
    }
}

// ── Helper: styled card frame ──
fn card_frame() -> egui::Frame {
    egui::Frame::default()
        .fill(BG_SURFACE)
        .rounding(Rounding::same(10.0))
        .stroke(Stroke::new(0.5_f32, BORDER))
        .inner_margin(Margin::same(14.0))
        .outer_margin(Margin::symmetric(0.0, 4.0))
}

fn accent_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(text).font(FontId::proportional(14.0)).color(Color32::WHITE).strong()
    )
        .fill(ACCENT)
        .rounding(Rounding::same(8.0))
}

fn danger_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(text).font(FontId::proportional(13.0)).color(Color32::WHITE).strong()
    )
        .fill(DANGER)
        .rounding(Rounding::same(8.0))
}

impl WCleanerApp {
    fn ui_clean(&mut self, ui: &mut egui::Ui) {
        // Group tasks by category
        let categories: Vec<String> = {
            let mut cats = Vec::new();
            for t in &self.tasks {
                if !cats.contains(&t.category.to_string()) {
                    cats.push(t.category.to_string());
                }
            }
            cats
        };

        // Top action bar
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.dry_run,
                    egui::RichText::new("Mode Simulation (Dry-Run)").color(WARNING));
                ui.add_space(16.0);
                if ui.add_enabled(!self.busy, accent_button("  ⚡ Nettoyer maintenant  ")).clicked() {
                    self.start_clean();
                }
                ui.add_space(12.0);
                if ui.add(egui::Button::new(
                    egui::RichText::new("Tout cocher").font(FontId::proportional(12.0)).color(TEXT_SECONDARY)
                ).fill(Color32::TRANSPARENT).stroke(Stroke::new(0.5_f32, BORDER))).clicked() {
                    for t in &mut self.tasks { t.enabled = true; }
                }
                if ui.add(egui::Button::new(
                    egui::RichText::new("Tout décocher").font(FontId::proportional(12.0)).color(TEXT_SECONDARY)
                ).fill(Color32::TRANSPARENT).stroke(Stroke::new(0.5_f32, BORDER))).clicked() {
                    for t in &mut self.tasks { t.enabled = false; }
                }
            });
        });

        ui.add_space(4.0);

        // Render categories in a 2-column layout
        let half = (categories.len() + 1) / 2;
        ui.columns(2, |cols| {
            for (col_idx, col) in cols.iter_mut().enumerate() {
                let start = col_idx * half;
                let end = (start + half).min(categories.len());
                for cat_name in &categories[start..end] {
                    card_frame().show(col, |ui| {
                        let cat_color = match cat_name.as_str() {
                            "Avancé ⚠️" => DANGER,
                            "Développeur" => INFO,
                            _ => ACCENT_HOVER,
                        };
                        ui.label(egui::RichText::new(cat_name.as_str())
                            .font(FontId::proportional(13.0))
                            .color(cat_color)
                            .strong());
                        ui.add_space(2.0);
                        for task in self.tasks.iter_mut().filter(|t| t.category == cat_name.as_str()) {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut task.enabled, "");
                                ui.vertical(|ui| {
                                    let label_color = if task.admin_only && !is_elevated() {
                                        TEXT_MUTED
                                    } else {
                                        TEXT_PRIMARY
                                    };
                                    ui.label(egui::RichText::new(task.label).color(label_color));
                                    ui.label(egui::RichText::new(task.desc)
                                        .font(FontId::proportional(11.0))
                                        .color(TEXT_MUTED));
                                });
                            });
                        }
                    });
                }
            }
        });
    }

    fn ui_appdata(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.label(egui::RichText::new("🔒 Nettoyage sûr — Caches & logs internes").color(SUCCESS).strong());
            ui.add_space(2.0);
            ui.label(egui::RichText::new(
                "Supprime uniquement les sous-dossiers régénérables (Cache, Code Cache, GPUCache, ShaderCache, Crashpad, logs, INetCache...). Vos configurations, sauvegardes et profils ne sont jamais touchés."
            ).color(TEXT_SECONDARY).font(FontId::proportional(12.0)));
            ui.add_space(6.0);
            if ui.add_enabled(!self.busy, accent_button("Nettoyer les caches AppData")).clicked() {
                self.busy = true;
                let dry = self.dry_run;
                let ltx = self.log_tx.clone();
                let rtx = self.res_tx.clone();
                thread::spawn(move || {
                    appdata::clean_appdata_safe(dry, &ltx);
                    let _ = rtx.send(BgResult::Done);
                });
            }
        });

        ui.add_space(8.0);

        card_frame().show(ui, |ui| {
            ui.label(egui::RichText::new("🔍 Audit des dossiers orphelins AppData").color(INFO).strong());
            ui.add_space(2.0);
            ui.label(egui::RichText::new(
                "Vérifie la vraie date du dernier fichier modifié récursivement, croise avec le Registre & Program Files. Vous choisissez manuellement quoi supprimer."
            ).color(TEXT_SECONDARY).font(FontId::proportional(12.0)));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Inactif depuis").color(TEXT_SECONDARY));
                ui.add(egui::DragValue::new(&mut self.appdata_days).range(7..=730).suffix(" j"));
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Taille min").color(TEXT_SECONDARY));
                ui.add(egui::DragValue::new(&mut self.appdata_min_mb).range(1..=1000).suffix(" MB"));
                ui.add_space(8.0);
                if ui.add_enabled(!self.busy, accent_button("Scanner")).clicked() {
                    self.busy = true;
                    let days = self.appdata_days;
                    let min_mb = self.appdata_min_mb;
                    let ltx = self.log_tx.clone();
                    let rtx = self.res_tx.clone();
                    let _ = ltx.send(format!("🔍 Scan AppData (> {} j, > {} MB)...", days, min_mb));
                    thread::spawn(move || {
                        let list = appdata::scan_appdata_orphans(days, min_mb);
                        let _ = rtx.send(BgResult::OrphansScanned(list));
                    });
                }
            });

            if !self.orphans.is_empty() {
                ui.add_space(8.0);
                ui.separator();

                let selected_bytes: u64 = self.orphans.iter().filter(|o| o.selected).map(|o| o.size).sum();

                for item in &mut self.orphans {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut item.selected, "");
                        let scope_color = if item.scope.starts_with("Roaming") { DANGER } else { TEXT_MUTED };
                        ui.label(egui::RichText::new(format!("[{}]", item.scope))
                            .font(FontId::proportional(11.0))
                            .color(scope_color));
                        ui.label(egui::RichText::new(format!(
                            "{} — {} ({} j)",
                            item.path.display(), format_bytes(item.size), item.days_old
                        )).font(FontId::proportional(12.0)).color(TEXT_PRIMARY));
                    });
                }

                ui.add_space(6.0);
                if ui.add_enabled(!self.busy && selected_bytes > 0, danger_button(
                    &format!("Supprimer la sélection ({})", format_bytes(selected_bytes))
                )).clicked() {
                    let to_delete: Vec<_> = self.orphans.iter().filter(|o| o.selected).cloned().collect();
                    self.orphans.retain(|o| !o.selected);
                    self.busy = true;
                    let ltx = self.log_tx.clone();
                    let rtx = self.res_tx.clone();
                    thread::spawn(move || {
                        let mut total = CleanStats::default();
                        for item in to_delete {
                            let s = remove_path(&item.path, false);
                            let _ = ltx.send(format!("  ✓ Supprimé {} ({})", item.path.display(), format_bytes(s.bytes_freed)));
                            total.add(s);
                        }
                        let _ = ltx.send(format!("=== Orphelins AppData : {} libérés ===", format_bytes(total.bytes_freed)));
                        let _ = rtx.send(BgResult::Done);
                    });
                }
            }
        });
    }

    fn ui_orphans(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.label(egui::RichText::new("🔍 Restes d'applications supprimées").color(INFO).strong());
            ui.add_space(2.0);
            ui.label(egui::RichText::new(
                "Détecte : entrées Uninstall cassées, programmes au démarrage dont l'exe n'existe plus, clés Registre HKCU/HKLM\\Software orphelines, dossiers ProgramData inutilisés."
            ).color(TEXT_SECONDARY).font(FontId::proportional(12.0)));
            ui.add_space(6.0);
            if ui.add_enabled(!self.busy, accent_button("Scanner le Registre & ProgramData")).clicked() {
                self.busy = true;
                let ltx = self.log_tx.clone();
                let rtx = self.res_tx.clone();
                let _ = ltx.send("🔍 Scan Registre & ProgramData en cours...".into());
                thread::spawn(move || {
                    let list = registry_audit::scan_system_orphans();
                    let _ = rtx.send(BgResult::SystemOrphansScanned(list));
                });
            }
        });

        if !self.sys_orphans.is_empty() {
            ui.add_space(8.0);
            card_frame().show(ui, |ui| {
                let selected_count = self.sys_orphans.iter().filter(|o| o.selected).count();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("{} éléments détectés", self.sys_orphans.len()))
                        .color(TEXT_PRIMARY).strong());
                    if ui.add(egui::Button::new(
                        egui::RichText::new("Tout cocher").font(FontId::proportional(11.0)).color(TEXT_MUTED)
                    ).fill(Color32::TRANSPARENT)).clicked() {
                        for o in &mut self.sys_orphans { o.selected = true; }
                    }
                    if ui.add(egui::Button::new(
                        egui::RichText::new("Tout décocher").font(FontId::proportional(11.0)).color(TEXT_MUTED)
                    ).fill(Color32::TRANSPARENT)).clicked() {
                        for o in &mut self.sys_orphans { o.selected = false; }
                    }
                });
                ui.add_space(4.0);

                for item in &mut self.sys_orphans {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut item.selected, "");
                        let kind_color = match item.kind {
                            registry_audit::OrphanKind::BrokenUninstall => DANGER,
                            registry_audit::OrphanKind::BrokenStartup => WARNING,
                            registry_audit::OrphanKind::OrphanRegKey => INFO,
                            registry_audit::OrphanKind::OrphanProgramData => TEXT_SECONDARY,
                        };
                        ui.label(egui::RichText::new(format!("[{}]", item.kind.label()))
                            .font(FontId::proportional(11.0)).color(kind_color));
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(&item.location)
                                .font(FontId::monospace(11.0)).color(TEXT_PRIMARY));
                            ui.label(egui::RichText::new(&item.reason)
                                .font(FontId::proportional(11.0)).color(TEXT_MUTED));
                        });
                    });
                }

                ui.add_space(6.0);
                if ui.add_enabled(!self.busy && selected_count > 0, danger_button(
                    &format!("Supprimer la sélection ({} éléments)", selected_count)
                )).clicked() {
                    let to_del: Vec<_> = self.sys_orphans.iter().filter(|o| o.selected).cloned().collect();
                    self.sys_orphans.retain(|o| !o.selected);
                    self.busy = true;
                    let ltx = self.log_tx.clone();
                    let rtx = self.res_tx.clone();
                    thread::spawn(move || {
                        for item in &to_del {
                            registry_audit::delete_orphan_item(item, &ltx);
                        }
                        let _ = ltx.send("=== Nettoyage des orphelins système terminé ===".into());
                        let _ = rtx.send(BgResult::Done);
                    });
                }
            });
        }
    }

    fn ui_debloat(&mut self, ui: &mut egui::Ui) {
        ui.columns(2, |cols| {
            // Edge
            card_frame().show(&mut cols[0], |ui| {
                ui.label(egui::RichText::new("Microsoft Edge").color(INFO).strong());
                ui.add_space(2.0);
                ui.label(egui::RichText::new(
                    "Tue les processus, lance setup.exe --force-uninstall, supprime les Appx et nettoie dossiers/raccourcis."
                ).color(TEXT_SECONDARY).font(FontId::proportional(11.0)));
                ui.add_space(4.0);
                ui.checkbox(&mut self.remove_webview2,
                    egui::RichText::new("Supprimer aussi WebView2 (déconseillé)").color(TEXT_SECONDARY));

                if !self.confirm_edge {
                    if ui.add_enabled(!self.busy, danger_button("Forcer la suppression d'Edge")).clicked() {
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
                            thread::spawn(move || {
                                debloat::force_remove_edge(wv2, &ltx);
                                let _ = rtx.send(BgResult::Done);
                            });
                        }
                        if ui.button("Annuler").clicked() {
                            self.confirm_edge = false;
                        }
                    });
                }
            });

            // OneDrive & Debloat
            card_frame().show(&mut cols[1], |ui| {
                ui.label(egui::RichText::new("OneDrive & Bloatware").color(INFO).strong());
                ui.add_space(4.0);

                if !self.confirm_onedrive {
                    if ui.add_enabled(!self.busy, danger_button("Forcer la suppression de OneDrive")).clicked() {
                        self.confirm_onedrive = true;
                    }
                } else {
                    ui.horizontal(|ui| {
                        if ui.add(danger_button("⚠ CONFIRMER")).clicked() {
                            self.confirm_onedrive = false;
                            self.busy = true;
                            let ltx = self.log_tx.clone();
                            let rtx = self.res_tx.clone();
                            thread::spawn(move || {
                                debloat::force_remove_onedrive(&ltx);
                                let _ = rtx.send(BgResult::Done);
                            });
                        }
                        if ui.button("Annuler").clicked() {
                            self.confirm_onedrive = false;
                        }
                    });
                }

                ui.add_space(6.0);
                if ui.add_enabled(!self.busy, accent_button("Debloat Preset")).clicked() {
                    self.busy = true;
                    let ltx = self.log_tx.clone();
                    let rtx = self.res_tx.clone();
                    thread::spawn(move || {
                        debloat::debloat_preset(&ltx);
                        let _ = rtx.send(BgResult::Done);
                    });
                }
                ui.label(egui::RichText::new("Cortana, Bing, GetHelp, Solitaire, YourPhone, ZuneMusic...")
                    .font(FontId::proportional(10.0)).color(TEXT_MUTED));
            });
        });

        ui.add_space(8.0);

        card_frame().show(ui, |ui| {
            ui.label(egui::RichText::new("📦 Paquets Appx / Microsoft Store installés").color(INFO).strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Filtre :").color(TEXT_SECONDARY));
                ui.add(egui::TextEdit::singleline(&mut self.appx_filter).desired_width(200.0));
                if ui.add_enabled(!self.busy, accent_button("Lister")).clicked() {
                    self.busy = true;
                    let rtx = self.res_tx.clone();
                    thread::spawn(move || {
                        let res = debloat::list_appx_items();
                        let _ = rtx.send(BgResult::AppxListed(res));
                    });
                }
            });

            let filter_lower = self.appx_filter.to_lowercase();
            let mut to_remove: Option<AppxItem> = None;
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for item in &self.appx_list {
                    if !filter_lower.is_empty() && !item.name.to_lowercase().contains(&filter_lower) {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!self.busy, egui::Button::new(
                            egui::RichText::new("✕").color(DANGER)
                        ).fill(Color32::TRANSPARENT)).clicked() {
                            to_remove = Some(item.clone());
                        }
                        ui.label(egui::RichText::new(&item.name).font(FontId::proportional(12.0)).color(TEXT_PRIMARY));
                    });
                }
            });

            if let Some(pkg) = to_remove {
                self.appx_list.retain(|x| x.full_name != pkg.full_name);
                self.busy = true;
                let ltx = self.log_tx.clone();
                let rtx = self.res_tx.clone();
                thread::spawn(move || {
                    debloat::remove_appx_package(&pkg, &ltx);
                    let _ = rtx.send(BgResult::Done);
                });
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 680.0])
            .with_min_inner_size([800.0, 500.0])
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
