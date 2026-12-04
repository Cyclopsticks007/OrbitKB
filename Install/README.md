# Orbit KB — Platform Installers

Pick the folder matching your machine:

| Platform | Folder | How to Run |
| :--- | :--- | :--- |
| **Apple Silicon Mac** (M1 / M2 / M3 / M4) | `Install/macOS-Apple-Silicon/` | Double-click `install-orbit-kb.command` or run `sh Install/macOS-Apple-Silicon/install-orbit-kb.command` |
| **Intel Mac** (`x86_64`) | `Install/macOS-Intel/` | Double-click `install-orbit-kb.command` or run `sh Install/macOS-Intel/install-orbit-kb.command` |
| **Linux** (`x86_64` & `ARM64`) | `Install/Linux/` | Run `sh Install/Linux/install-orbit-kb.sh` |
| **Windows 10 / 11** (`x64` & `ARM64`) | `Install/Windows/` | Double-click `Install-OrbitKB.bat` or run `powershell -ExecutionPolicy Bypass -File Install\Windows\install-orbit-kb.ps1` |

### What Every Installer Does Automatically
1. Downloads the latest prebuilt binary for your OS/CPU from GitHub Releases (`Cyclopsticks007/OrbitKB`).
2. Verifies the **SHA-256 checksum** against `checksums.txt`.
3. Installs both `orbit-kb` and the short **`orbit`** command (`~/.local/bin` on macOS/Linux, `%LOCALAPPDATA%\OrbitKB\bin` on Windows) and adds it to your user `PATH`.
4. Creates a native OS launcher:
   - **macOS**: `~/Applications/Orbit KB.app` (Spotlight & Dock ready)
   - **Linux**: `~/.local/share/applications/orbit-kb.desktop`
   - **Windows**: Start Menu shortcut (`Orbit KB`)

> **Private Repo Note:** While `Cyclopsticks007/OrbitKB` is private, export `GITHUB_TOKEN=<your-token>` (or be signed in with `gh auth login`) before running the installer. Once the repository is switched to Public, zero tokens are required.
