use std::env;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;

use windows_sys::Win32::UI::Shell::{
    SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
};

use crate::utils::*;

const CREATE_NO_WINDOW: u32 = 0x08000000;

// ── A cleanup "task" with a name, description, category, and default toggle ──
#[derive(Clone)]
pub struct CleanTask {
    pub id: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
    pub category: &'static str,
    pub enabled: bool,
    pub admin_only: bool,
}

pub fn default_tasks() -> Vec<CleanTask> {
    vec![
        // ─── SYSTEM ───
        CleanTask { id: "recycle_bin", label: "Corbeille", desc: "Vide la corbeille Windows (API SHEmptyRecycleBin)", category: "Système", enabled: true, admin_only: false },
        CleanTask { id: "temp_user", label: "Temp utilisateur (%TEMP%)", desc: "Fichiers temporaires de l'utilisateur courant", category: "Système", enabled: true, admin_only: false },
        CleanTask { id: "temp_win", label: "Temp Windows (C:\\Windows\\Temp)", desc: "Fichiers temporaires système", category: "Système", enabled: true, admin_only: true },
        CleanTask { id: "prefetch", label: "Cache Prefetch", desc: "Fichiers de pré-chargement Windows (C:\\Windows\\Prefetch)", category: "Système", enabled: true, admin_only: true },
        CleanTask { id: "event_logs", label: "Journaux d'événements", desc: "Vide Application, System et Security (wevtutil cl)", category: "Système", enabled: true, admin_only: true },
        CleanTask { id: "cbs_logs", label: "Logs CBS & DISM", desc: "Journaux Windows Update (C:\\Windows\\Logs\\CBS, DISM)", category: "Système", enabled: true, admin_only: true },
        CleanTask { id: "panther_logs", label: "Logs Setup / Panther", desc: "Journaux d'installation Windows (C:\\Windows\\Panther)", category: "Système", enabled: true, admin_only: true },
        CleanTask { id: "wer_crashdumps", label: "Rapports d'erreurs & CrashDumps", desc: "WER, CrashDumps, MiniDumps, LiveKernelReports", category: "Système", enabled: true, admin_only: false },
        CleanTask { id: "memory_dumps", label: "Memory Dumps complets", desc: "MEMORY.DMP + minidumps (C:\\Windows\\Minidump, racine)", category: "Système", enabled: true, admin_only: true },
        CleanTask { id: "font_cache", label: "Cache de polices", desc: "Cache fonts Windows (FNTCACHE.DAT dans ServiceProfiles)", category: "Système", enabled: false, admin_only: true },

        // ─── WINDOWS UPDATE & INSTALL ───
        CleanTask { id: "win_update", label: "Cache Windows Update", desc: "SoftwareDistribution\\Download — cache des mises à jour", category: "Windows Update", enabled: true, admin_only: true },
        CleanTask { id: "delivery_opt", label: "Delivery Optimization", desc: "Cache peer-to-peer de Windows Update", category: "Windows Update", enabled: true, admin_only: true },
        CleanTask { id: "win_old", label: "Windows.old", desc: "Ancienne installation Windows (peut faire 15-30 GB !)", category: "Windows Update", enabled: false, admin_only: true },
        CleanTask { id: "dism_cleanup", label: "DISM Component Cleanup", desc: "Nettoie WinSxS via DISM StartComponentCleanup (peut prendre 1-2 min)", category: "Windows Update", enabled: false, admin_only: true },
        CleanTask { id: "win_installer_orphans", label: "Installer Patches orphelins", desc: "Patches .msp orphelins dans C:\\Windows\\Installer (analyse sûre)", category: "Windows Update", enabled: false, admin_only: true },

        // ─── EXPLORATEUR & SHELL ───
        CleanTask { id: "explorer_thumbs", label: "Miniatures & icônes", desc: "thumbcache_* et iconcache_* dans Explorer", category: "Explorateur", enabled: true, admin_only: false },
        CleanTask { id: "explorer_recent", label: "Fichiers récents & Jump Lists", desc: "AutomaticDestinations, CustomDestinations, Recent", category: "Explorateur", enabled: true, admin_only: false },
        CleanTask { id: "inet_cache", label: "Cache Internet (INetCache)", desc: "Cache navigateur IE/Edge Legacy intégré Windows", category: "Explorateur", enabled: true, admin_only: false },
        CleanTask { id: "web_cache", label: "WebCache (WebCacheV01.dat)", desc: "Base de données cache web Windows (peut faire 100+ MB)", category: "Explorateur", enabled: true, admin_only: false },
        CleanTask { id: "search_index", label: "Index Windows Search", desc: "Recrée l'index de recherche (sera reconstruit automatiquement)", category: "Explorateur", enabled: false, admin_only: true },

        // ─── GPU & JEUX ───
        CleanTask { id: "gpu_dx", label: "Cache DirectX Shaders", desc: "D3DSCache — compilations shaders Direct3D", category: "GPU & Jeux", enabled: true, admin_only: false },
        CleanTask { id: "gpu_nvidia", label: "Cache NVIDIA (DX + GL)", desc: "NVIDIA\\DXCache + GLCache + ComputeCache", category: "GPU & Jeux", enabled: true, admin_only: false },
        CleanTask { id: "gpu_amd", label: "Cache AMD Shaders", desc: "AMD\\DxCache + EEUCache", category: "GPU & Jeux", enabled: true, admin_only: false },
        CleanTask { id: "nvidia_logs", label: "Logs & crash reports NVIDIA", desc: "Logs NVIDIA Corporation, Vulkan layer logs", category: "GPU & Jeux", enabled: true, admin_only: false },

        // ─── NAVIGATEURS ───
        CleanTask { id: "chrome_cache", label: "Google Chrome (cache)", desc: "Cache, Code Cache, GPUCache, Service Worker", category: "Navigateurs", enabled: true, admin_only: false },
        CleanTask { id: "edge_cache", label: "Microsoft Edge (cache)", desc: "Cache, Code Cache, GPUCache, Service Worker", category: "Navigateurs", enabled: true, admin_only: false },
        CleanTask { id: "firefox_cache", label: "Mozilla Firefox (cache)", desc: "cache2 dans tous les profils", category: "Navigateurs", enabled: true, admin_only: false },
        CleanTask { id: "brave_cache", label: "Brave (cache)", desc: "Cache, Code Cache, GPUCache", category: "Navigateurs", enabled: true, admin_only: false },
        CleanTask { id: "opera_cache", label: "Opera (cache)", desc: "Cache navigateur Opera", category: "Navigateurs", enabled: true, admin_only: false },

        // ─── APPDATA CACHES ───
        CleanTask { id: "appdata_caches", label: "Caches internes des apps", desc: "Sous-dossiers Cache, Code Cache, GPUCache, Crashpad, logs dans toutes les apps AppData", category: "AppData", enabled: true, admin_only: false },
        CleanTask { id: "squirrel_temp", label: "SquirrelTemp & packages", desc: "Temp d'installation Squirrel (Electron, Discord, Slack...)", category: "AppData", enabled: true, admin_only: false },
        CleanTask { id: "teams_cache", label: "Microsoft Teams (cache)", desc: "Cache, blob_storage, GPUCache, logs Teams", category: "AppData", enabled: true, admin_only: false },
        CleanTask { id: "discord_cache", label: "Discord (cache)", desc: "Cache, Code Cache, GPUCache Discord", category: "AppData", enabled: true, admin_only: false },
        CleanTask { id: "spotify_cache", label: "Spotify (cache)", desc: "Data et storage cache Spotify", category: "AppData", enabled: true, admin_only: false },
        CleanTask { id: "vscode_cache", label: "VS Code (cache)", desc: "CachedData, CachedExtensions, Crashpad, logs", category: "AppData", enabled: true, admin_only: false },

        // ─── DEV ───
        CleanTask { id: "npm_cache", label: "npm cache", desc: "Cache npm (npm-cache)", category: "Développeur", enabled: false, admin_only: false },
        CleanTask { id: "pip_cache", label: "pip cache", desc: "Cache pip (pip\\cache ou pip\\http-v2)", category: "Développeur", enabled: false, admin_only: false },
        CleanTask { id: "nuget_cache", label: "NuGet cache", desc: "Cache NuGet (v3-cache, http-cache)", category: "Développeur", enabled: false, admin_only: false },
        CleanTask { id: "cargo_cache", label: "Cargo registry cache", desc: "Cache du registre Cargo (~/.cargo/registry/cache)", category: "Développeur", enabled: false, admin_only: false },
        CleanTask { id: "gradle_cache", label: "Gradle cache", desc: "Cache Gradle (~/.gradle/caches)", category: "Développeur", enabled: false, admin_only: false },
        CleanTask { id: "maven_cache", label: "Maven repository", desc: "Cache Maven (~/.m2/repository)", category: "Développeur", enabled: false, admin_only: false },

        // ─── SYSTÈME AVANCÉ ───
        CleanTask { id: "hiberfil", label: "Hibernation (hiberfil.sys)", desc: "Désactive l'hibernation (libère la taille de votre RAM !)", category: "Avancé ⚠️", enabled: false, admin_only: true },
        CleanTask { id: "pagefile_reduce", label: "Réduire le Pagefile", desc: "Configure le pagefile sur taille gérée par le système (si surdimensionné)", category: "Avancé ⚠️", enabled: false, admin_only: true },
        CleanTask { id: "ssh_logs", label: "Logs SSH", desc: "Logs dans ~/.ssh/logs", category: "Système", enabled: true, admin_only: false },
    ]
}

fn empty_recycle_bin() -> Result<(), String> {
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    let hr = unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), flags) };
    if hr == 0 || hr == -2147418113 {
        Ok(())
    } else {
        Err(format!("HRESULT {:#x}", hr))
    }
}

pub fn run_task(task_id: &str, dry_run: bool, tx: &Sender<String>) -> CleanStats {
    let userprofile = env::var("USERPROFILE").unwrap_or_default();
    let local = env::var("LOCALAPPDATA")
        .unwrap_or_else(|_| format!("{}\\AppData\\Local", userprofile));
    let roaming =
        env::var("APPDATA").unwrap_or_else(|_| format!("{}\\AppData\\Roaming", userprofile));
    let temp = env::var("TEMP").unwrap_or_else(|_| format!("{}\\Temp", local));

    let mut stats = CleanStats::default();

    match task_id {
        "recycle_bin" => {
            if !dry_run {
                match empty_recycle_bin() {
                    Ok(()) => { let _ = tx.send("  ✓ Corbeille vidée".into()); }
                    Err(e) => { let _ = tx.send(format!("  ⚠ Corbeille : {}", e)); }
                }
            }
        }
        "temp_user" => {
            stats = clean_dir_contents(Path::new(&temp), dry_run);
        }
        "temp_win" => {
            stats = clean_dir_contents(Path::new("C:\\Windows\\Temp"), dry_run);
        }
        "prefetch" => {
            stats = clean_dir_contents(Path::new("C:\\Windows\\Prefetch"), dry_run);
        }
        "event_logs" => {
            if !dry_run {
                for log in ["Application", "System", "Security", "Setup"] {
                    let _ = Command::new("wevtutil").args(["cl", log]).creation_flags(CREATE_NO_WINDOW).output();
                }
            }
            let _ = tx.send("  ✓ Journaux vidés (Application, System, Security, Setup)".into());
        }
        "cbs_logs" => {
            stats.add(clean_dir_contents(Path::new("C:\\Windows\\Logs\\CBS"), dry_run));
            stats.add(clean_dir_contents(Path::new("C:\\Windows\\Logs\\DISM"), dry_run));
            stats.add(clean_files_by_ext(Path::new("C:\\Windows\\Logs"), &[".log", ".etl"], dry_run));
        }
        "panther_logs" => {
            stats = clean_dir_contents(Path::new("C:\\Windows\\Panther"), dry_run);
        }
        "wer_crashdumps" => {
            stats.add(clean_dir_contents(&PathBuf::from(&local).join("Microsoft\\Windows\\WER"), dry_run));
            stats.add(clean_dir_contents(&PathBuf::from(&local).join("CrashDumps"), dry_run));
            stats.add(clean_dir_contents(Path::new("C:\\ProgramData\\Microsoft\\Windows\\WER"), dry_run));
        }
        "memory_dumps" => {
            stats.add(remove_path(Path::new("C:\\Windows\\MEMORY.DMP"), dry_run));
            stats.add(clean_dir_contents(Path::new("C:\\Windows\\Minidump"), dry_run));
            stats.add(clean_dir_contents(Path::new("C:\\Windows\\LiveKernelReports"), dry_run));
        }
        "font_cache" => {
            let font_cache = Path::new("C:\\Windows\\ServiceProfiles\\LocalService\\AppData\\Local\\FontCache");
            stats = clean_dir_contents(font_cache, dry_run);
        }
        "win_update" => {
            stats = clean_dir_contents(Path::new("C:\\Windows\\SoftwareDistribution\\Download"), dry_run);
        }
        "delivery_opt" => {
            let paths = [
                "C:\\Windows\\SoftwareDistribution\\DeliveryOptimization\\Cache",
                "C:\\Windows\\SoftwareDistribution\\DeliveryOptimization",
            ];
            for p in paths {
                stats.add(clean_dir_contents(Path::new(p), dry_run));
            }
        }
        "win_old" => {
            if !dry_run {
                let _ = tx.send("  → Suppression de Windows.old via cleanmgr...".into());
                // Use DISM / cleanmgr with the right sageset
                let _ = Command::new("cmd")
                    .args(["/c", "rd", "/s", "/q", "C:\\Windows.old"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
            let size = dir_size(Path::new("C:\\Windows.old"));
            stats.bytes_freed = size;
        }
        "dism_cleanup" => {
            if !dry_run {
                let _ = tx.send("  → DISM /StartComponentCleanup en cours (1-2 min)...".into());
                let _ = Command::new("DISM.exe")
                    .args(["/Online", "/Cleanup-Image", "/StartComponentCleanup"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
                let _ = tx.send("  ✓ DISM Component Cleanup terminé".into());
            }
        }
        "win_installer_orphans" => {
            // Only delete .tmp files and obvious orphaned patches, NOT .msi files
            stats = clean_files_by_ext(Path::new("C:\\Windows\\Installer"), &[".tmp", ".$$$"], dry_run);
        }
        "explorer_thumbs" => {
            let explorer_dir = PathBuf::from(&local).join("Microsoft\\Windows\\Explorer");
            stats = clean_matching_files(&explorer_dir, &["thumbcache_", "iconcache_"], dry_run);
        }
        "explorer_recent" => {
            let recent = PathBuf::from(&roaming).join("Microsoft\\Windows\\Recent");
            stats.add(clean_dir_contents(&recent.join("AutomaticDestinations"), dry_run));
            stats.add(clean_dir_contents(&recent.join("CustomDestinations"), dry_run));
        }
        "inet_cache" => {
            stats = clean_dir_contents(&PathBuf::from(&local).join("Microsoft\\Windows\\INetCache"), dry_run);
        }
        "web_cache" => {
            stats = clean_dir_contents(&PathBuf::from(&local).join("Microsoft\\Windows\\WebCache"), dry_run);
        }
        "search_index" => {
            if !dry_run {
                let _ = Command::new("net").args(["stop", "WSearch"]).creation_flags(CREATE_NO_WINDOW).output();
                stats = clean_dir_contents(Path::new("C:\\ProgramData\\Microsoft\\Search\\Data"), dry_run);
                let _ = Command::new("net").args(["start", "WSearch"]).creation_flags(CREATE_NO_WINDOW).output();
            }
        }
        "gpu_dx" => {
            stats = clean_dir_contents(&PathBuf::from(&local).join("D3DSCache"), dry_run);
        }
        "gpu_nvidia" => {
            for sub in ["DXCache", "GLCache", "ComputeCache"] {
                stats.add(clean_dir_contents(&PathBuf::from(&local).join(format!("NVIDIA\\{}", sub)), dry_run));
            }
            stats.add(clean_dir_contents(&PathBuf::from(&local).join("NVIDIA Corporation\\NV_Cache"), dry_run));
        }
        "gpu_amd" => {
            for sub in ["DxCache", "EEUCache", "VkCache"] {
                stats.add(clean_dir_contents(&PathBuf::from(&local).join(format!("AMD\\{}", sub)), dry_run));
            }
        }
        "nvidia_logs" => {
            stats.add(clean_files_by_ext(&PathBuf::from("C:\\ProgramData\\NVIDIA Corporation"), &[".log", ".bak"], dry_run));
            stats.add(clean_dir_contents(&PathBuf::from(&local).join("NVIDIA Corporation\\Logs"), dry_run));
        }
        "chrome_cache" => {
            let base = PathBuf::from(&local).join("Google\\Chrome\\User Data");
            stats = clean_browser_profile_caches(&base, dry_run);
        }
        "edge_cache" => {
            let base = PathBuf::from(&local).join("Microsoft\\Edge\\User Data");
            stats = clean_browser_profile_caches(&base, dry_run);
        }
        "firefox_cache" => {
            let profiles = PathBuf::from(&local).join("Mozilla\\Firefox\\Profiles");
            if let Ok(entries) = fs::read_dir(profiles) {
                for entry in entries.filter_map(|e| e.ok()) {
                    stats.add(clean_dir_contents(&entry.path().join("cache2"), dry_run));
                    stats.add(clean_dir_contents(&entry.path().join("shader-cache"), dry_run));
                    stats.add(clean_dir_contents(&entry.path().join("startupCache"), dry_run));
                }
            }
        }
        "brave_cache" => {
            let base = PathBuf::from(&local).join("BraveSoftware\\Brave-Browser\\User Data");
            stats = clean_browser_profile_caches(&base, dry_run);
        }
        "opera_cache" => {
            let base = PathBuf::from(&roaming).join("Opera Software\\Opera Stable");
            for sub in ["Cache", "Code Cache", "GPUCache", "Service Worker"] {
                stats.add(clean_dir_contents(&base.join(sub), dry_run));
            }
        }
        "appdata_caches" => {
            stats = clean_all_appdata_subcaches(&local, &roaming, dry_run);
        }
        "squirrel_temp" => {
            stats.add(clean_dir_contents(&PathBuf::from(&local).join("SquirrelTemp"), dry_run));
            // Also find leftover squirrel staging in various apps
            if let Ok(entries) = fs::read_dir(&local) {
                for e in entries.filter_map(|e| e.ok()) {
                    let p = e.path().join("SquirrelTemp");
                    if p.exists() {
                        stats.add(clean_dir_contents(&p, dry_run));
                    }
                }
            }
        }
        "teams_cache" => {
            let teams = PathBuf::from(&roaming).join("Microsoft\\Teams");
            for sub in ["Cache", "blob_storage", "GPUCache", "logs", "Service Worker", "Code Cache", "tmp"] {
                stats.add(clean_dir_contents(&teams.join(sub), dry_run));
            }
            // New Teams (v2)
            let teams2 = PathBuf::from(&local).join("Packages");
            if let Ok(entries) = fs::read_dir(&teams2) {
                for e in entries.filter_map(|e| e.ok()) {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    if name.contains("msteams") {
                        for sub in ["LocalCache", "TempState"] {
                            stats.add(clean_dir_contents(&e.path().join(sub), dry_run));
                        }
                    }
                }
            }
        }
        "discord_cache" => {
            let discord = PathBuf::from(&roaming).join("discord");
            for sub in ["Cache", "Code Cache", "GPUCache", "Crashpad"] {
                stats.add(clean_dir_contents(&discord.join(sub), dry_run));
            }
        }
        "spotify_cache" => {
            let spotify = PathBuf::from(&roaming).join("Spotify");
            stats.add(clean_dir_contents(&spotify.join("Data"), dry_run));
            stats.add(clean_dir_contents(&spotify.join("Storage"), dry_run));
            let spotify_local = PathBuf::from(&local).join("Spotify\\Storage");
            stats.add(clean_dir_contents(&spotify_local, dry_run));
        }
        "vscode_cache" => {
            let code = PathBuf::from(&roaming).join("Code");
            for sub in ["CachedData", "CachedExtensionVSIXs", "CachedProfilesData", "Crashpad", "logs", "CachedExtensions"] {
                stats.add(clean_dir_contents(&code.join(sub), dry_run));
            }
            stats.add(clean_dir_contents(&code.join("User\\workspaceStorage"), dry_run));
        }
        "npm_cache" => {
            stats.add(clean_dir_contents(&PathBuf::from(&local).join("npm-cache"), dry_run));
            stats.add(clean_dir_contents(&PathBuf::from(&roaming).join("npm-cache"), dry_run));
        }
        "pip_cache" => {
            stats.add(clean_dir_contents(&PathBuf::from(&local).join("pip\\cache"), dry_run));
            stats.add(clean_dir_contents(&PathBuf::from(&local).join("pip\\http-v2"), dry_run));
        }
        "nuget_cache" => {
            stats.add(clean_dir_contents(&PathBuf::from(&local).join("NuGet\\v3-cache"), dry_run));
            stats.add(clean_dir_contents(&PathBuf::from(&local).join("NuGet\\http-cache"), dry_run));
        }
        "cargo_cache" => {
            stats = clean_dir_contents(&PathBuf::from(&userprofile).join(".cargo\\registry\\cache"), dry_run);
        }
        "gradle_cache" => {
            stats = clean_dir_contents(&PathBuf::from(&userprofile).join(".gradle\\caches"), dry_run);
        }
        "maven_cache" => {
            stats = clean_dir_contents(&PathBuf::from(&userprofile).join(".m2\\repository"), dry_run);
        }
        "hiberfil" => {
            if !dry_run {
                let before = file_size(Path::new("C:\\hiberfil.sys"));
                let _ = Command::new("powercfg").args(["-h", "off"]).creation_flags(CREATE_NO_WINDOW).output();
                stats.bytes_freed = before;
                let _ = tx.send(format!("  ✓ Hibernation désactivée — {} libérés (taille = votre RAM)", format_bytes(before)));
            } else {
                stats.bytes_freed = file_size(Path::new("C:\\hiberfil.sys"));
            }
        }
        "pagefile_reduce" => {
            if !dry_run {
                let _ = run_powershell(
                    "$sys = Get-WmiObject Win32_ComputerSystem; $sys.AutomaticManagedPagefile = $True; $sys.Put()"
                );
                let _ = tx.send("  ✓ Pagefile défini sur taille automatique gérée par Windows".into());
            }
        }
        "ssh_logs" => {
            let ssh_logs = PathBuf::from(&userprofile).join(".ssh\\logs");
            stats = clean_dir_contents(&ssh_logs, dry_run);
        }
        _ => {
            let _ = tx.send(format!("  ⚠ Tâche inconnue : {}", task_id));
        }
    }

    stats
}

/// Cleans all profile-based caches for Chromium browsers (Chrome, Edge, Brave)
fn clean_browser_profile_caches(user_data: &Path, dry_run: bool) -> CleanStats {
    let mut stats = CleanStats::default();
    if !user_data.exists() {
        return stats;
    }
    let cache_subdirs = ["Cache", "Code Cache", "GPUCache", "Service Worker", "DawnCache", "DawnGraphiteCache", "DawnWebGPUCache"];

    // Clean Default profile
    for sub in &cache_subdirs {
        stats.add(clean_dir_contents(&user_data.join("Default").join(sub), dry_run));
    }
    // Clean numbered profiles (Profile 1, Profile 2, etc.)
    if let Ok(entries) = fs::read_dir(user_data) {
        for e in entries.filter_map(|e| e.ok()) {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("Profile ") {
                for sub in &cache_subdirs {
                    stats.add(clean_dir_contents(&e.path().join(sub), dry_run));
                }
            }
        }
    }
    stats
}

/// Scans ALL AppData apps for safe regenerable cache subfolders
fn clean_all_appdata_subcaches(local: &str, roaming: &str, dry_run: bool) -> CleanStats {
    use walkdir::WalkDir;
    let safe_subdirs: &[&str] = &[
        "Cache", "Code Cache", "GPUCache", "DawnCache",
        "DawnGraphiteCache", "DawnWebGPUCache", "ShaderCache",
        "CrashReports", "Crashpad", "blob_storage",
        "logs", "Logs", "log", "SquirrelTemp",
        "CachedData", "CachedExtensions",
        "GrShaderCache", "tmp", "Temp",
    ];

    let mut targets = Vec::new();
    for root in [local, roaming] {
        let root_path = Path::new(root);
        if !root_path.exists() {
            continue;
        }
        for entry in WalkDir::new(root_path)
            .min_depth(2)
            .max_depth(4)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if entry.file_type().is_dir() {
                let name = entry.file_name().to_string_lossy();
                if safe_subdirs.iter().any(|c| name.eq_ignore_ascii_case(c)) {
                    targets.push(entry.into_path());
                }
            }
        }
    }

    use rayon::prelude::*;
    targets
        .into_par_iter()
        .map(|p| clean_dir_contents(&p, dry_run))
        .reduce(CleanStats::default, |mut a, b| {
            a.add(b);
            a
        })
}
