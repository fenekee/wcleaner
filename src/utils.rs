use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use rayon::prelude::*;
use walkdir::WalkDir;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Default, Debug, Clone, Copy)]
pub struct CleanStats {
    pub bytes_freed: u64,
    pub files_deleted: u64,
    pub errors: u64,
}

impl CleanStats {
    pub fn add(&mut self, other: CleanStats) {
        self.bytes_freed += other.bytes_freed;
        self.files_deleted += other.files_deleted;
        self.errors += other.errors;
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            size,
            &mut size,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

pub fn dir_size(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    WalkDir::new(path)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

pub fn clean_dir_contents(path: &Path, dry_run: bool) -> CleanStats {
    if !path.exists() || !path.is_dir() {
        return CleanStats::default();
    }
    let entries: Vec<_> = match fs::read_dir(path) {
        Ok(rd) => rd.filter_map(|e| e.ok()).map(|e| e.path()).collect(),
        Err(_) => return CleanStats { errors: 1, ..Default::default() },
    };
    entries
        .into_par_iter()
        .map(|entry| remove_path(&entry, dry_run))
        .reduce(CleanStats::default, |mut a, b| {
            a.add(b);
            a
        })
}

pub fn remove_path(path: &Path, dry_run: bool) -> CleanStats {
    let mut stats = CleanStats::default();
    if !path.exists() {
        return stats;
    }
    if path.is_file() || path.is_symlink() {
        let len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if dry_run {
            stats.bytes_freed += len;
            stats.files_deleted += 1;
        } else if fs::remove_file(path).is_ok() {
            stats.bytes_freed += len;
            stats.files_deleted += 1;
        } else {
            stats.errors += 1;
        }
        return stats;
    }
    if path.is_dir() {
        let size = dir_size(path);
        let file_count = WalkDir::new(path)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .count() as u64;
        if dry_run {
            stats.bytes_freed += size;
            stats.files_deleted += file_count;
            return stats;
        }
        if fs::remove_dir_all(path).is_ok() {
            stats.bytes_freed += size;
            stats.files_deleted += file_count;
        } else {
            let sub = clean_dir_contents(path, false);
            stats.add(sub);
            let _ = fs::remove_dir(path);
        }
    }
    stats
}

pub fn run_powershell(script: &str) -> Result<String, String> {
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("PowerShell: {}", e))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

pub fn run_cmd_hidden(exe: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("{}: {}", exe, e))?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn kill_process(name: &str) {
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", name])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

/// Returns the size of a file (not dir) at the given path, or 0 if not found.
pub fn file_size(path: &Path) -> u64 {
    if path.is_file() {
        fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    } else {
        0
    }
}

/// Deletes files matching a pattern (glob-like by extension or prefix) inside a directory.
pub fn clean_files_by_ext(dir: &Path, extensions: &[&str], dry_run: bool) -> CleanStats {
    let mut stats = CleanStats::default();
    if !dir.exists() {
        return stats;
    }
    for entry in WalkDir::new(dir).into_iter().filter_map(|e| e.ok()) {
        if entry.file_type().is_file() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if extensions.iter().any(|ext| name.ends_with(ext)) {
                stats.add(remove_path(&entry.into_path(), dry_run));
            }
        }
    }
    stats
}

/// Deletes files matching prefixes in a single directory (no recursion).
pub fn clean_matching_files(dir: &Path, prefixes: &[&str], dry_run: bool) -> CleanStats {
    let mut stats = CleanStats::default();
    if !dir.exists() {
        return stats;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.filter_map(|e| e.ok()) {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if prefixes.iter().any(|p| name.starts_with(p)) {
                stats.add(remove_path(&entry.path(), dry_run));
            }
        }
    }
    stats
}
