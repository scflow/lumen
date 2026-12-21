# Lumen Windows builds

- Use PowerShell 7 and `./deploy/build-windows.ps1` for Windows desktop builds. Use `-NoBundle` for an executable preview and `-Sign` for a signed update.
- Give each new distributed build its own version, for example `v0.3.1`, then `v0.3.2`. Keep the workspace, Tauri configuration, web package and lockfiles in sync. Keep outputs in `target/v<version>/release/`.
- For releases, use `docs/releases/v<version>.md` for both GitHub and the updater. Keep installation and upgrade instructions in the README.
