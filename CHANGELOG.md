# Changelog

All notable changes to **AshFade** (formerly **Kakusu**) are documented in this file.

## [0.7.0] — Unreleased

### Renamed from Kakusu to AshFade

- Renamed the project, workspace crates (`ashfade-core`, `ashfade-ocr`, `ashfade-cli`, `ashfade-app`), binaries (`ashfade`, `ashfade-app`), macOS bundle (`AshFade.app`, bundle ID `dev.ashfade.app`, `AshFade.icns`), Linux desktop entry (`ashfade.desktop`), pre-commit hook (`ashfade-check`), configuration paths (`~/.config/ashfade/config.toml`, `%APPDATA%\ashfade\config.toml`, `.ashfade.toml`), installer environment variables (`ASHFADE_VERSION`, `ASHFADE_INSTALL_DIR`), and release artifacts (`ashfade-*`, `AshFade-*.dmg`, `AshFade-*.exe`).
- Hardened macOS Apple Vision bounded offline `ocrs` recovery for dropped middle rows in credential lists.
- Bumped workspace version from `0.6.0` to `0.7.0`.
