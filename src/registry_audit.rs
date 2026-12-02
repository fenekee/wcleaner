use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use winreg::enums::*;
use winreg::{RegKey, HKEY};

use crate::utils::{dir_size, format_bytes, remove_path};

const PROTECTED_REG_KEYS: &[&str] = &[
    "microsoft",
    "windows",
    "classes",
    "policies",
    "clients",
    "registeredapplications",
    "wow6432node",
    "odbc",
    "khronos",
    "intel",
    "amd",
    "nvidia",
    "google",
    "mozilla",
    "adobe",
    "apple",
    "valve",
    "steam",
    "discord",
    "jetbrains",
    "python",
    "rust",
    "nodejs",
    "git",
    "7-zip",
    "winrar",
    "realtek",
    "logitech",
    "corsair",
    "razer",
    "asus",
    "msi",
    "gigabyte",
    "qualcomm",
    "synaptics",
    "default",
    "appdatalow",
    "vmware",
    "oracle",
    "dotnet",
];

const PROTECTED_PROGRAMDATA: &[&str] = &[
    "microsoft",
    "windows",
    "package cache",
    "packagemanagement",
    "regid.1991-06.com.microsoft",
    "ssh",
    "usoshared",
    "usoPrivate",
    "intel",
    "amd",
    "nvidia",
    "nvidia corporation",
    "chocolatey",
    "scoop",
    "docker",
];

#[derive(Clone, PartialEq)]
pub enum OrphanKind {
    BrokenUninstall,
    BrokenStartup,
    OrphanRegKey,
    OrphanProgramData,
}

impl OrphanKind {
    pub fn label(&self) -> &'static str {
        match self {
            OrphanKind::BrokenUninstall => "Désinstalleur cassé",
            OrphanKind::BrokenStartup => "Démarrage mort",
            OrphanKind::OrphanRegKey => "Clé Registre orpheline",
            OrphanKind::OrphanProgramData => "Dossier ProgramData",
        }
    }
}

#[derive(Clone)]
pub enum DeleteAction {
    RegSubkey { root_id: u8, parent: String, subkey: String },
    RegValue { root_id: u8, parent: String, value_name: String },
    Folder(PathBuf),
}

#[derive(Clone)]
pub struct OrphanItem {
    pub kind: OrphanKind,
    pub location: String,
    pub reason: String,
    pub selected: bool,
    pub action: DeleteAction,
}

fn hkey_from_id(id: u8) -> HKEY {
    if id == 0 {
        HKEY_CURRENT_USER
    } else {
        HKEY_LOCAL_MACHINE
    }
}

fn hkey_name(id: u8) -> &'static str {
    if id == 0 { "HKCU" } else { "HKLM" }
}

/// Extracts an executable path from a command line like `"C:\Program Files\App\unins000.exe" /SILENT`.
fn extract_exe_path(cmd: &str) -> Option<PathBuf> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }
    let raw = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next()?.trim()
    } else {
        // Find .exe boundary if unquoted with spaces
        let lower = trimmed.to_lowercase();
        if let Some(idx) = lower.find(".exe") {
            &trimmed[..idx + 4]
        } else {
            trimmed.split_whitespace().next()?
        }
    };

    let lower = raw.to_lowercase();
    if lower.contains("msiexec")
        || lower.contains("rundll32")
        || lower.contains("cmd.exe")
        || lower.contains("powershell")
    {
        return None;
    }

    if raw.contains('\\') || raw.contains('/') {
        // Expand basic env vars if present
        let expanded = raw
            .replace("%ProgramFiles%", "C:\\Program Files")
            .replace("%ProgramFiles(x86)%", "C:\\Program Files (x86)")
            .replace("%SystemRoot%", "C:\\Windows")
            .replace("%LOCALAPPDATA%", &env::var("LOCALAPPDATA").unwrap_or_default())
            .replace("%APPDATA%", &env::var("APPDATA").unwrap_or_default());
        Some(PathBuf::from(expanded))
    } else {
        None
    }
}

fn collect_installed_tokens() -> HashSet<String> {
    let mut tokens = HashSet::new();
    let mut add = |s: &str| {
        for w in s.split(|c: char| !c.is_alphanumeric()) {
            let low = w.to_lowercase();
            if low.len() >= 3 {
                tokens.insert(low);
            }
        }
    };

    let uninstall_paths = [
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_CURRENT_USER, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
    ];
    for (hk, sub) in uninstall_paths {
        if let Ok(key) = RegKey::predef(hk).open_subkey(sub) {
            for k in key.enum_keys().filter_map(|x| x.ok()) {
                if let Ok(sk) = key.open_subkey(&k) {
                    if let Ok(n) = sk.get_value::<String, _>("DisplayName") {
                        add(&n);
                    }
                    if let Ok(p) = sk.get_value::<String, _>("Publisher") {
                        add(&p);
                    }
                }
            }
        }
    }

    let local = env::var("LOCALAPPDATA").unwrap_or_default();
    for dir in [
        PathBuf::from("C:\\Program Files"),
        PathBuf::from("C:\\Program Files (x86)"),
        PathBuf::from(&local).join("Programs"),
    ] {
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.filter_map(|x| x.ok()) {
                add(&e.file_name().to_string_lossy());
            }
        }
    }
    tokens
}

pub fn scan_system_orphans() -> Vec<OrphanItem> {
    let mut results = Vec::new();
    let installed = collect_installed_tokens();

    // 1. Broken Uninstall entries
    let uninstall_roots = [
        (0u8, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (1u8, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (1u8, "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
    ];
    for (root_id, sub_path) in uninstall_roots {
        if let Ok(key) = RegKey::predef(hkey_from_id(root_id)).open_subkey(sub_path) {
            for item_name in key.enum_keys().filter_map(|k| k.ok()) {
                if let Ok(sub) = key.open_subkey(&item_name) {
                    let display_name = sub.get_value::<String, _>("DisplayName").unwrap_or_default();
                    if display_name.is_empty() {
                        continue;
                    }
                    if let Ok(loc) = sub.get_value::<String, _>("InstallLocation") {
                        let loc_trim = loc.trim().trim_matches('"');
                        if !loc_trim.is_empty() && loc_trim.contains('\\') && !Path::new(loc_trim).exists() {
                            results.push(OrphanItem {
                                kind: OrphanKind::BrokenUninstall,
                                location: format!("{}\\{}\\{}", hkey_name(root_id), sub_path, item_name),
                                reason: format!("{} — dossier introuvable : {}", display_name, loc_trim),
                                selected: false,
                                action: DeleteAction::RegSubkey {
                                    root_id,
                                    parent: sub_path.to_string(),
                                    subkey: item_name,
                                },
                            });
                            continue;
                        }
                    }
                    if let Ok(uninst) = sub.get_value::<String, _>("UninstallString") {
                        if let Some(exe) = extract_exe_path(&uninst) {
                            if !exe.exists() {
                                results.push(OrphanItem {
                                    kind: OrphanKind::BrokenUninstall,
                                    location: format!("{}\\{}\\{}", hkey_name(root_id), sub_path, item_name),
                                    reason: format!("{} — désinstalleur absent : {}", display_name, exe.display()),
                                    selected: false,
                                    action: DeleteAction::RegSubkey {
                                        root_id,
                                        parent: sub_path.to_string(),
                                        subkey: item_name,
                                    },
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Broken Startup Run entries
    let run_roots = [
        (0u8, "Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
        (1u8, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run"),
    ];
    for (root_id, run_path) in run_roots {
        if let Ok(key) = RegKey::predef(hkey_from_id(root_id)).open_subkey(run_path) {
            for (val_name, val_data) in key.enum_values().filter_map(|v| v.ok()) {
                let cmd = val_data.to_string();
                if let Some(exe) = extract_exe_path(&cmd) {
                    if !exe.exists() {
                        results.push(OrphanItem {
                            kind: OrphanKind::BrokenStartup,
                            location: format!("{}\\{} -> {}", hkey_name(root_id), run_path, val_name),
                            reason: format!("Exécutable au démarrage introuvable : {}", exe.display()),
                            selected: false,
                            action: DeleteAction::RegValue {
                                root_id,
                                parent: run_path.to_string(),
                                value_name: val_name,
                            },
                        });
                    }
                }
            }
        }
    }

    // 3. Orphan Vendor keys in HKCU\Software & HKLM\SOFTWARE
    for (root_id, sw_path) in [(0u8, "Software"), (1u8, "SOFTWARE")] {
        if let Ok(key) = RegKey::predef(hkey_from_id(root_id)).open_subkey(sw_path) {
            for sub_name in key.enum_keys().filter_map(|k| k.ok()) {
                let low = sub_name.to_lowercase();
                if PROTECTED_REG_KEYS.iter().any(|p| low == *p || low.starts_with("microsoft")) {
                    continue;
                }
                if installed.iter().any(|t| low.contains(t.as_str()) || t.contains(low.as_str())) {
                    continue;
                }
                results.push(OrphanItem {
                    kind: OrphanKind::OrphanRegKey,
                    location: format!("{}\\{}\\{}", hkey_name(root_id), sw_path, sub_name),
                    reason: "Aucune application installée correspondante trouvée".to_string(),
                    selected: false,
                    action: DeleteAction::RegSubkey {
                        root_id,
                        parent: sw_path.to_string(),
                        subkey: sub_name,
                    },
                });
            }
        }
    }

    // 4. Orphan folders in C:\ProgramData
    let program_data = Path::new("C:\\ProgramData");
    if let Ok(rd) = fs::read_dir(program_data) {
        for entry in rd.filter_map(|e| e.ok()) {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if PROTECTED_PROGRAMDATA.iter().any(|p| name == *p || name.starts_with("microsoft")) {
                continue;
            }
            if installed.iter().any(|t| name.contains(t.as_str()) || t.contains(name.as_str())) {
                continue;
            }
            let size = dir_size(&path);
            if size < 1024 * 1024 {
                continue;
            }
            results.push(OrphanItem {
                kind: OrphanKind::OrphanProgramData,
                location: path.display().to_string(),
                reason: format!("Aucune app installée correspondante ({})", format_bytes(size)),
                selected: false,
                action: DeleteAction::Folder(path),
            });
        }
    }

    results
}

pub fn delete_orphan_item(item: &OrphanItem, tx: &Sender<String>) {
    match &item.action {
        DeleteAction::RegSubkey { root_id, parent, subkey } => {
            match RegKey::predef(hkey_from_id(*root_id)).open_subkey_with_flags(parent, KEY_WRITE) {
                Ok(key) => match key.delete_subkey_all(subkey) {
                    Ok(()) => {
                        let _ = tx.send(format!("[OK] Clé supprimée : {}", item.location));
                    }
                    Err(e) => {
                        let _ = tx.send(format!("[!] Erreur suppression {} : {}", item.location, e));
                    }
                },
                Err(e) => {
                    let _ = tx.send(format!("[!] Accès refusé {} (Admin requis ?) : {}", item.location, e));
                }
            }
        }
        DeleteAction::RegValue { root_id, parent, value_name } => {
            match RegKey::predef(hkey_from_id(*root_id)).open_subkey_with_flags(parent, KEY_WRITE) {
                Ok(key) => match key.delete_value(value_name) {
                    Ok(()) => {
                        let _ = tx.send(format!("[OK] Valeur supprimée : {}", item.location));
                    }
                    Err(e) => {
                        let _ = tx.send(format!("[!] Erreur suppression {} : {}", item.location, e));
                    }
                },
                Err(e) => {
                    let _ = tx.send(format!("[!] Accès refusé {} : {}", item.location, e));
                }
            }
        }
        DeleteAction::Folder(path) => {
            let s = remove_path(path, false);
            let _ = tx.send(format!(
                "[OK] Dossier supprimé : {} ({})",
                path.display(),
                format_bytes(s.bytes_freed)
            ));
        }
    }
}
