# Changelog

All notable changes to **AshFade** (formerly **Kakusu**) are documented in this file.

## [0.8.1] — 2026-12-25

### Signed Release Verification Enabled

- Embedded the official Ed25519 release verifying public key (`crates/ashfade-update/release-public-key.hex`) and enabled automated Ed25519 signing of `SHA256SUMS.txt` (`SHA256SUMS.txt.sig`) in release CI so verified 1-click updates work out of the box in both `AshFade.app` / `ashfade-app` and `ashfade update`.

## [0.8.0] — 2026-12-25

### Ember Brand Refresh, True-Black Dark Mode & Manual Signed Updater

- **Ember Orange brand identity & open Veiled Prism logo:** Removed the boxed tile around the header mark for a clean open Veiled Prism emblem (theme-aware facet + Ember Orange louvers) across the app header, Retina system tray, macOS Dock, `.icns` bundle, and `assets/icon.png`.
- **True-black Vercel dark mode & purposeful Ember CTAs:** Switched dark mode surfaces (`bg_canvas`, `bg_chrome`, Settings drawer, and proofing stage) to pure `#000000` with achromatic grays, applied Ember Orange to primary CTAs (`Paste screenshot`, `Copy clean image`, `Retry scan`, capture `Full screen`) and the curved Before/After split divider line + handle ring.
- **Bespoke redaction style switcher:** Added custom vector icons for `Blur`, `Pixelate`, `Solid`, and `Label` inside a variable-width spring-animated segmented control with `1`–`4` keybind badges.
- **Manual Ed25519-signed updater (`ashfade-update`):** Added on-demand **Check for updates** in the Settings drawer and `AshFade → Check for Updates…` menu item, `ashfade update [--check|--json]` in the CLI, OS-specific atomic staging/swap + detached relaunch (macOS `AshFade.app`, Linux, Windows), and `cargo xtask keygen` / `sign-release` + release CI signing—while keeping **0 networking crates** in `Cargo.lock` and **0 background network sockets** at rest.

## [0.7.0] — 2026-12-24

### Renamed from Kakusu to AshFade

- Renamed the project, workspace crates (`ashfade-core`, `ashfade-ocr`, `ashfade-cli`, `ashfade-app`), binaries (`ashfade`, `ashfade-app`), macOS bundle (`AshFade.app`, bundle ID `dev.ashfade.app`, `AshFade.icns`), Linux desktop entry (`ashfade.desktop`), pre-commit hook (`ashfade-check`), configuration paths (`~/.config/ashfade/config.toml`, `%APPDATA%\ashfade\config.toml`, `.ashfade.toml`), installer environment variables (`ASHFADE_VERSION`, `ASHFADE_INSTALL_DIR`), and release artifacts (`ashfade-*`, `AshFade-*.dmg`, `AshFade-*.exe`).
- Hardened macOS Apple Vision bounded offline `ocrs` recovery for dropped middle rows in credential lists.
- Bumped workspace version from `0.6.0` to `0.7.0`.
