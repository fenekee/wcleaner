use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, SystemTime};

use rayon::prelude::*;
use walkdir::WalkDir;
use winreg::enums::*;
use winreg::RegKey;

use crate::utils::{clean_dir_contents, format_bytes, CleanStats};

const PROTECTED_FOLDERS: &[&str] = &[
    "microsoft",
    "windows",
    "packages",
    "programs",
    "temp",
    "connecteddevicesplatform",
    "d3dscache",
    "elevateddiagnostics",
    "history",
    "publishers",
    "squirreltemp",
    "virtualstore",
    "assembly",
    "speech",
    "fontconfig",
    "google",
    "mozilla",
    "brave",
    "nvidia",
    "amd",
    "intel",
    "jetbrains",
    "code",
    "vscode",
    "discord",
    "steam",
    "valve",
    "epic",
    "python",
    "node",
    "npm",
    "cargo",
    "rustup",
    "antigravity",
    "gemini",
    "ssh",
    "gnupg",
];

const SAFE_CACHE_SUBDIRS: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "ShaderCache",
    "CrashReports",
    "Crashpad",
    "blob_storage",
    "logs",
    "Logs",
    "SquirrelTemp",
];

fn get_installed_app_tokens() -> HashSet<String> {
    let mut names = HashSet::new();
    let roots = [
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_CURRENT_USER, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
    ];

    let mut add_tokens = |text: &str| {
        for word in text.split(|c: char| !c.is_alphanumeric()) {
            let clean = word.to_lowercase();
            if clean.len() >= 3 {
                names.insert(clean);
            }
        }
    };

    for (hkey, subkey) in roots {
        if let Ok(key) = RegKey::predef(hkey).open_subkey(subkey) {
            for item_name in key.enum_keys().filter_map(|k| k.ok()) {
                if let Ok(sub) = key.open_subkey(&item_name) {
                    if let Ok(display_name) = sub.get_value::<String, _>("DisplayName") {
                        add_tokens(&display_name);
                    }
                    if let Ok(publisher) = sub.get_value::<String, _>("Publisher") {
                        add_tokens(&publisher);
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
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.filter_map(|e| e.ok()) {
                add_tokens(&entry.file_name().to_string_lossy());
            }
        }
    }

    names
}

fn dir_size_and_latest_mtime(path: &Path) -> (u64, Option<SystemTime>) {
    let mut total_size = 0u64;
    let mut latest: Option<SystemTime> = fs::metadata(path).ok().and_then(|m| m.modified().ok());

    for entry in WalkDir::new(path).into_iter().filter_map(|e| e.ok()) {
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                total_size += meta.len();
            }
            if let Ok(mtime) = meta.modified() {
                latest = Some(match latest {
                    Some(prev) if prev > mtime => prev,
                    _ => mtime,
                });
            }
        }
    }
    (total_size, latest)
}

fn clean_safe_appdata_caches(roots: &[&Path], dry_run: bool) -> CleanStats {
    let mut targets = Vec::new();
    for root in roots {
        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(root)
            .min_depth(2)
            .max_depth(4)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if entry.file_type().is_dir() {
                let name = entry.file_name().to_string_lossy();
                if SAFE_CACHE_SUBDIRS.iter().any(|c| name.eq_ignore_ascii_case(c)) {
                    targets.push(entry.into_path());
                }
            }
        }
    }

    targets
        .into_par_iter()
        .map(|p| clean_dir_contents(&p, dry_run))
        .reduce(CleanStats::default, |mut a, b| {
            a.add(b);
            a
        })
}

#[derive(Clone)]
pub struct StaleEntry {
    pub path: PathBuf,
    pub scope: &'static str,
    pub size: u64,
    pub days_old: u64,
    pub selected: bool,
}

pub fn clean_appdata_safe(dry_run: bool, tx: &Sender<String>) -> CleanStats {
    let userprofile = env::var("USERPROFILE").unwrap_or_default();
    let local =
        PathBuf::from(env::var("LOCALAPPDATA").unwrap_or_else(|_| format!("{}\\AppData\\Local", userprofile)));
    let roaming =
        PathBuf::from(env::var("APPDATA").unwrap_or_else(|_| format!("{}\\AppData\\Roaming", userprofile)));

    let known_junk = [
        local.join("Temp"),
        local.join("SquirrelTemp"),
        local.join("ElevatedDiagnostics"),
        local.join("Microsoft\\Windows\\INetCache"),
        local.join("Microsoft\\Windows\\WebCache"),
        local.join("Microsoft\\Terminal Server Client\\Cache"),
    ];

    let mut stats = CleanStats::default();
    for p in &known_junk {
        if p.exists() {
            stats.add(clean_dir_contents(p, dry_run));
        }
    }
    stats.add(clean_safe_appdata_caches(&[&local, &roaming], dry_run));

    let tag = if dry_run { "[SIMULATION]" } else { "[OK]" };
    let _ = tx.send(format!(
        "{} Caches & logs internes AppData nettoyés — {} ({} fichiers)",
        tag,
        format_bytes(stats.bytes_freed),
        stats.files_deleted
    ));
    stats
}

pub fn scan_appdata_orphans(days: u64, min_mb: u64) -> Vec<StaleEntry> {
    let userprofile = env::var("USERPROFILE").unwrap_or_default();
    let local =
        PathBuf::from(env::var("LOCALAPPDATA").unwrap_or_else(|_| format!("{}\\AppData\\Local", userprofile)));
    let roaming =
        PathBuf::from(env::var("APPDATA").unwrap_or_else(|_| format!("{}\\AppData\\Roaming", userprofile)));
    let locallow = PathBuf::from(&userprofile).join("AppData\\LocalLow");

    let installed = get_installed_app_tokens();
    let now = SystemTime::now();
    let cutoff = Duration::from_secs(days * 86_400);
    let min_bytes = min_mb * 1024 * 1024;

    let mut candidate_dirs: Vec<(PathBuf, &'static str)> = Vec::new();
    for (root, scope) in [
        (&local, "Local"),
        (&locallow, "LocalLow"),
        (&roaming, "Roaming - CONFIG/SAVES"),
    ] {
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.filter_map(|e| e.ok()) {
                let path = entry.path();
                if path.is_dir() {
                    candidate_dirs.push((path, scope));
                }
            }
        }
    }

    let mut stale: Vec<StaleEntry> = candidate_dirs
        .into_par_iter()
        .filter_map(|(path, scope)| {
            let name = path.file_name()?.to_string_lossy().to_lowercase();
            if PROTECTED_FOLDERS.iter().any(|w| name == *w || name.starts_with("microsoft")) {
                return None;
            }
            if installed
                .iter()
                .any(|app| name.contains(app.as_str()) || app.contains(name.as_str()))
            {
                return None;
            }
            let (size, latest) = dir_size_and_latest_mtime(&path);
            if size < min_bytes {
                return None;
            }
            let age = now.duration_since(latest?).ok()?;
            if age < cutoff {
                return None;
            }
            Some(StaleEntry {
                path,
                scope,
                size,
                days_old: age.as_secs() / 86_400,
                selected: false,
            })
        })
        .collect();

    stale.sort_by(|a, b| b.size.cmp(&a.size));
    stale
}
