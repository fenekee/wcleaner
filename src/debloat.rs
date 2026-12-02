use std::env;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;

use crate::utils::{remove_path, run_powershell};

const CREATE_NO_WINDOW: u32 = 0x08000000;

fn kill_process(name: &str) {
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", name])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

pub fn force_remove_edge(remove_webview2: bool, tx: &Sender<String>) {
    let _ = tx.send("=== Suppression forcée de Microsoft Edge ===".to_string());
    kill_process("msedge.exe");
    kill_process("MicrosoftEdgeUpdate.exe");
    if remove_webview2 {
        kill_process("msedgewebview2.exe");
    }
    let _ = tx.send("[1/4] Processus Edge arrêtés.".to_string());

    let edge_app_dir = Path::new("C:\\Program Files (x86)\\Microsoft\\Edge\\Application");
    if edge_app_dir.exists() {
        if let Ok(entries) = fs::read_dir(edge_app_dir) {
            for entry in entries.filter_map(|e| e.ok()) {
                let setup = entry.path().join("Installer\\setup.exe");
                if setup.exists() {
                    let _ = tx.send(format!("[2/4] Exécution de {}...", setup.display()));
                    let res = Command::new(&setup)
                        .args([
                            "--uninstall",
                            "--system-level",
                            "--verbose-logging",
                            "--force-uninstall",
                        ])
                        .creation_flags(CREATE_NO_WINDOW)
                        .status();
                    match res {
                        Ok(s) => {
                            let _ = tx.send(format!("  setup.exe terminé (code {:?})", s.code()));
                        }
                        Err(e) => {
                            let _ = tx.send(format!("  [!] Erreur setup.exe : {}", e));
                        }
                    }
                }
            }
        }
    } else {
        let _ = tx.send("[2/4] Dossier Edge Application introuvable (déjà supprimé ?).".to_string());
    }

    let _ = tx.send("[3/4] Suppression des paquets Appx MicrosoftEdge...".to_string());
    let _ = run_powershell(
        "Get-AppxPackage -AllUsers *MicrosoftEdge* | Remove-AppxPackage -AllUsers -ErrorAction SilentlyContinue",
    );
    let _ = run_powershell(
        "Get-AppxProvisionedPackage -Online | Where-Object {$_.DisplayName -like '*MicrosoftEdge*'} | Remove-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue",
    );

    let _ = tx.send("[4/4] Nettoyage des dossiers et raccourcis résiduels...".to_string());
    let local_appdata = env::var("LOCALAPPDATA").unwrap_or_default();
    let userprofile = env::var("USERPROFILE").unwrap_or_default();
    let leftovers = [
        PathBuf::from("C:\\Program Files (x86)\\Microsoft\\Edge"),
        PathBuf::from("C:\\Program Files (x86)\\Microsoft\\EdgeUpdate"),
        PathBuf::from("C:\\Program Files (x86)\\Microsoft\\EdgeCore"),
        PathBuf::from(&local_appdata).join("Microsoft\\Edge"),
        PathBuf::from(&userprofile).join("Desktop\\Microsoft Edge.lnk"),
        PathBuf::from("C:\\Users\\Public\\Desktop\\Microsoft Edge.lnk"),
    ];
    for p in &leftovers {
        if p.exists() {
            let s = remove_path(p, false);
            if s.files_deleted > 0 {
                let _ = tx.send(format!("  Nettoyé : {}", p.display()));
            }
        }
    }
    let _ = tx.send("[OK] Suppression forcée de Microsoft Edge terminée !".to_string());
}

pub fn force_remove_onedrive(tx: &Sender<String>) {
    let _ = tx.send("=== Suppression forcée de OneDrive ===".to_string());
    kill_process("OneDrive.exe");

    for setup in [
        Path::new("C:\\Windows\\System32\\OneDriveSetup.exe"),
        Path::new("C:\\Windows\\SysWOW64\\OneDriveSetup.exe"),
    ] {
        if setup.exists() {
            let _ = tx.send(format!("Exécution de {} /uninstall...", setup.display()));
            let _ = Command::new(setup)
                .arg("/uninstall")
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
    }

    let local_appdata = env::var("LOCALAPPDATA").unwrap_or_default();
    let userprofile = env::var("USERPROFILE").unwrap_or_default();
    for p in [
        PathBuf::from(&local_appdata).join("Microsoft\\OneDrive"),
        PathBuf::from(&userprofile).join("OneDrive"),
    ] {
        if p.exists() {
            remove_path(&p, false);
        }
    }
    let _ = tx.send("[OK] OneDrive supprimé !".to_string());
}

#[derive(Clone)]
pub struct AppxItem {
    pub name: String,
    pub full_name: String,
}

pub fn list_appx_items() -> Result<Vec<AppxItem>, String> {
    let script = "Get-AppxPackage -AllUsers | Sort-Object Name | ForEach-Object { \"$($_.Name)|$($_.PackageFullName)\" }";
    let out = run_powershell(script)?;
    let mut items = Vec::new();
    for line in out.lines() {
        if let Some((name, full)) = line.split_once('|') {
            let n = name.trim();
            let f = full.trim();
            if !n.is_empty() && !f.is_empty() {
                items.push(AppxItem {
                    name: n.to_string(),
                    full_name: f.to_string(),
                });
            }
        }
    }
    Ok(items)
}

pub fn remove_appx_package(item: &AppxItem, tx: &Sender<String>) {
    let _ = tx.send(format!("Suppression forcée de {}...", item.name));
    let safe_full = item.full_name.replace('\'', "");
    let safe_name = item.name.replace('\'', "");
    let script = format!(
        "Remove-AppxPackage -Package '{}' -AllUsers -ErrorAction SilentlyContinue; \
         Get-AppxProvisionedPackage -Online | Where-Object {{ $_.DisplayName -eq '{}' }} | Remove-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue",
        safe_full, safe_name
    );
    match run_powershell(&script) {
        Ok(_) => {
            let _ = tx.send(format!("[OK] {} supprimé.", item.name));
        }
        Err(e) => {
            let _ = tx.send(format!("[!] Erreur pour {} : {}", item.name, e));
        }
    }
}

pub fn debloat_preset(tx: &Sender<String>) {
    const BLOAT: &[&str] = &[
        "Microsoft.549981C3F5F10",
        "Microsoft.BingNews",
        "Microsoft.BingWeather",
        "Microsoft.GetHelp",
        "Microsoft.Getstarted",
        "Microsoft.MicrosoftSolitaireCollection",
        "Microsoft.MixedReality.Portal",
        "Microsoft.People",
        "Microsoft.SkypeApp",
        "Microsoft.Todos",
        "Microsoft.WindowsFeedbackHub",
        "Microsoft.WindowsMaps",
        "Microsoft.YourPhone",
        "Microsoft.ZuneMusic",
        "Microsoft.ZuneVideo",
        "Clipchamp.Clipchamp",
    ];

    let _ = tx.send("=== Debloat Windows (Preset) ===".to_string());
    for pkg in BLOAT {
        let script = format!(
            "Get-AppxPackage -AllUsers '*{}*' | Remove-AppxPackage -AllUsers -ErrorAction SilentlyContinue; \
             Get-AppxProvisionedPackage -Online | Where-Object {{ $_.DisplayName -like '*{}*' }} | Remove-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue",
            pkg, pkg
        );
        let _ = run_powershell(&script);
        let _ = tx.send(format!("[OK] Traité : {}", pkg));
    }
    let _ = tx.send("=== Debloat preset terminé ! ===".to_string());
}
