# WCleaner

Nettoyeur Windows rapide et moderne écrit en Rust (`eframe` / `egui`).

## Fonctionnalités
- **Nettoyage Windows (40+ cibles)** : Corbeille, `%TEMP%`, `Windows\Temp`, Prefetch, Event Logs, CBS/DISM/Panther logs, WER & CrashDumps, Memory Dumps, Windows Update, Delivery Optimization, `Windows.old`, `DISM /StartComponentCleanup`, miniatures Explorer, Shaders GPU (DirectX / NVIDIA / AMD), caches navigateurs (Chrome, Edge, Firefox, Brave, Opera), caches apps (Teams, Discord, Spotify, VS Code, SquirrelTemp), caches Dev (npm, pip, NuGet, Cargo, Gradle, Maven), et options avancées (`hiberfil.sys`, Pagefile).
- **AppData sécurisé & Audit** : Nettoyage des sous-dossiers régénérables uniquement + audit récursif des dossiers orphelins avec sélection manuelle.
- **Registre & Restes d'apps** : Détection des entrées `Uninstall` cassées, programmes au démarrage morts (`Run`), clés `HKCU/HKLM\Software` orphelines et dossiers `ProgramData` inutilisés.
- **Debloat & Suppression forcée** : Suppression forcée de Microsoft Edge (avec option WebView2), OneDrive, Debloat Preset et gestionnaire des paquets Appx/Store.

## Compilation
```powershell
cargo build --release
```
L'exécutable est généré dans `target/release/wcleaner.exe`.
