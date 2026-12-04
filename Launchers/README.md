# Orbit KB — Platform Launchers

Ready-to-use launchers for macOS, Linux, and Windows:

| Platform | File | What it does |
| :--- | :--- | :--- |
| **macOS** | `Launchers/macOS/Launch-OrbitKB.command` | Double-click to open Orbit KB in Terminal immediately |
| **macOS** | `Launchers/macOS/Create-Mac-App.command` | Builds/refreshes `~/Applications/Orbit KB.app` (Spotlight & Dock launcher) |
| **Linux** | `Launchers/Linux/launch-orbit-kb.sh` | Launches Orbit KB in your installed terminal (`ghostty`, `kitty`, `alacritty`, `wezterm`, `gnome-terminal`, `konsole`, etc.) |
| **Linux** | `Launchers/Linux/orbit-kb.desktop` | XDG desktop menu entry (copy to `~/.local/share/applications/` or run `orbit install`) |
| **Windows** | `Launchers/Windows/Launch-OrbitKB.bat` | Double-click to open Orbit KB in Windows Terminal (`wt.exe`) or Console |
| **Windows** | `Launchers/Windows/Launch-OrbitKB.ps1` | PowerShell launcher |
| **Windows** | `Launchers/Windows/Create-Windows-Shortcut.ps1` | Creates both Start Menu and Desktop shortcuts (`Orbit KB.lnk`) |

> Tip: Running `orbit install` (or any installer in `Install/`) creates your OS launcher automatically.
