<div align="center">

# 隠す Kakusu

**100% offline desktop & CLI tool that automatically finds and irreversibly redacts secrets in screenshots — and puts the clean image back on your clipboard.**

[![CI](https://github.com/7Eshaan/Kakusu/actions/workflows/ci.yml/badge.svg)](https://github.com/7Eshaan/Kakusu/actions/workflows/ci.yml)
[![Release](https://github.com/7Eshaan/Kakusu/actions/workflows/release.yml/badge.svg)](https://github.com/7Eshaan/Kakusu/releases)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Offline: 0 network crates](https://img.shields.io/badge/network%20code-0%20crates%20(enforced%20in%20CI)-10b981.svg)](#privacy-model-verify-its-offline)
[![Binary size](https://img.shields.io/badge/binary%20(models%20embedded)-18%20MB%20CLI%20%7C%2023%20MB%20app-0ea5e9.svg)](#benchmarks)

</div>

```text
Take screenshot  →  Cmd/Ctrl+V into Kakusu  →  secrets auto-detected  →  Enter  →  clean PNG on clipboard  →  paste into X / Discord / Slack
```

<p align="center">
  <img src="assets/demo/hero_before_after.png" alt="Kakusu before and after redacting a leaked .env terminal screenshot offline" width="100%" />
</p>

<details>
<summary><strong>See Label redaction style (for tutorials, docs, and blog posts)</strong></summary>
<p align="center">
  <img src="assets/demo/after_label.png" alt="Kakusu Label style replacing secrets with color-coded API KEY, SECRET, EMAIL, and IP chips" width="760" />
</p>
</details>

---

## Why Kakusu?

- **Provably offline**: Zero network crates in `Cargo.lock` (enforced by [`deny.toml`](deny.toml) in CI), pure-Rust [`ocrs`](https://github.com/robertknight/ocrs) + `rten` neural OCR models embedded inside the binary (SHA-256 pinned, zero runtime downloads), zero telemetry, zero temp files.
- **Provably irreversible**: Plain blur and fine pixelation can be inverted by deconvolution / Depix-style attacks. Kakusu **destroys** the original pixels by synthesizing replacements strictly from surrounding outside border pixels before applying visual styling, then outputs a freshly encoded metadata-free PNG.
- **Instant & native**: Built in Rust 2024 with Zed's standalone GPU-accelerated [`gpui` 0.3](https://gpui.rs). Embeds both OCR models in a **23 MB** desktop app (**18 MB** CLI), warms OCR in **~10 ms**, and scans terminal screenshots in **~190 ms**.
- **Built for real developer workflows**: Keyboard-first (`Cmd/Ctrl+V` → `Enter`), **Auto-Watch** tray mode (*"Screenshot like normal. Kakusu already cleaned it."*), draggable Before/After split slider (`B`), global screen capture (`⌘⇧6` / `Ctrl+Shift+6`), and **`kakusu check`** to lint repo screenshots in CI / pre-commit.

---

## Install

### Quick install (macOS, Linux, Windows — SHA-256 verified)

**macOS (Apple Silicon & Intel) and Linux (x86_64):**

```sh
curl -fsSL https://raw.githubusercontent.com/7Eshaan/Kakusu/main/install.sh | sh
```

- On macOS, installs the `kakusu` CLI to `~/.local/bin` and **`Kakusu.app`** (with custom icon) into `/Applications/Kakusu.app`.
- On Linux, installs `kakusu` and `kakusu-app` to `~/.local/bin` plus a desktop launcher entry.
- Verifies every archive against `SHA256SUMS.txt` from [GitHub Releases](https://github.com/7Eshaan/Kakusu/releases). Set `KAKUSU_VERSION=v0.2.0` to pin a specific tag.

**Windows (PowerShell, x86_64):**

```powershell
irm https://raw.githubusercontent.com/7Eshaan/Kakusu/main/install.ps1 | iex
```

### Try it in your browser (zero install, 100% client-side WASM)

Kakusu's pure-Rust core (`kakusu-core` + `ocrs`/`rten` + `rqrr`) compiles directly to WebAssembly and runs inside a local Web Worker with zero uploads:

- **Live demo (GitHub Pages)**: [7eshaan.github.io/Kakusu](https://7eshaan.github.io/Kakusu/) (enabled via [`.github/workflows/pages.yml`](.github/workflows/pages.yml))
- **Run locally**:
  ```sh
  rustup target add wasm32-unknown-unknown
  cargo install wasm-bindgen-cli --version 0.2.130 --locked
  cargo xtask build-web
  python3 -m http.server -d web 8080
  ```

### Pre-built binaries (manual download)

Download the latest release archive (`kakusu` + `kakusu-app` + macOS `Kakusu.app`, models embedded) directly from [GitHub Releases](https://github.com/7Eshaan/Kakusu/releases) and verify against `SHA256SUMS.txt`.

### Build from source (Rust 1.100.1+)

```sh
git clone https://github.com/7Eshaan/Kakusu.git
cd Kakusu

# Download SHA-256 pinned OCR models once (verified offline at compile time)
cargo xtask fetch-models

# Run the GPUI desktop app (or build a native macOS Kakusu.app bundle)
cargo run --release -p kakusu-app
cargo xtask bundle-macos --release && open target/Kakusu.app

# Or install the CLI binary
cargo install --path crates/kakusu-cli --locked
```

> **macOS note:** `kakusu-app` enables `runtime-shaders` by default so you can build with just Xcode Command Line Tools (no full Xcode.app required). If you have full Xcode installed and want precompiled Metal shaders, pass `--no-default-features`.

---

## Usage

### Desktop App (`kakusu-app`)

```sh
kakusu-app                  # Launch empty drop target
kakusu-app --paste          # Immediately paste & scan clipboard on launch
kakusu-app screenshot.png   # Open and scan a file directly
```

| Shortcut | Action |
|---|---|
| `⌘V` / `Ctrl+V` | Paste screenshot from clipboard (or drag & drop PNG/JPEG/WebP anywhere) |
| `Enter` | Irreversibly redact & copy clean, metadata-free PNG back to clipboard |
| `Space` | Toggle Before (original) / After (redacted) |
| `B` | Toggle draggable Before / After split-screen slider |
| `Click box` | Toggle an individual detection on/off (hover to inspect *why* it was flagged) |
| `Drag on image` | Add a manual redaction region (`Right-click` to delete) |
| `⌘Z` / `⌘⇧Z` | Undo / Redo (`Ctrl+Z` / `Ctrl+Shift+Z` on Windows/Linux) |
| `⌘S` / `Ctrl+S` | Save clean metadata-free PNG to disk |
| `⌘O` / `Ctrl+O` | Open image file |
| `⌘⇧6` / `Ctrl+Shift+6` | Global hotkey screen capture → scan |
| `Esc` | Clear screenshot from memory (press again to hide window to menu bar / Dock; `⌘Q` / `Ctrl+Q` quits) |

**Auto-Watch mode (opt-in):** Click **`Auto-Watch: Off`** in the header (or the system tray menu). Whenever you take a screenshot to your clipboard, Kakusu automatically scans it in the background, replaces the clipboard with the clean redacted PNG if secrets are found, and flashes an emerald **✓** badge in the system tray.

### CLI (`kakusu`)

```sh
# Redact a screenshot (default style: Blur, default preset: Balanced)
kakusu in.png -o out.png

# Use Label chips for docs/tutorials, or Paranoid preset (includes entropy fallback)
kakusu in.png -o out.png --style label --preset paranoid --region india --region us

# Print a JSON detection report without modifying the image
kakusu --json in.png

# Unix pipe mode (stdin -> stdout clean PNG)
cat in.png | kakusu - -o - --style pixelate > out.png
```

### Lint Repo Screenshots in CI / Pre-Commit (`kakusu check`)

Prevent accidental secret leaks in `docs/`, READMEs, and PRs — exits with code **`1`** if any secret is detected:

```sh
kakusu check docs/ assets/
kakusu check --json docs/
```

### Custom Rules & Per-Project Profiles (`.kakusu.toml`)

Drop a `.kakusu.toml` in your repo root (auto-loaded by `kakusu` and `kakusu check`), or edit `~/.config/kakusu/config.toml` for the desktop app:

```toml
preset = "balanced"
style = "blur"
regions = ["india", "us", "eu"]

[allowlist]
exact = ["127.0.0.1", "0.0.0.0", "localhost"]
domains = ["example.com", "my-public-demo.dev"]

[[custom_rules]]
name = "acme_internal_token"
pattern = "ACME_TOK=([A-Z0-9]{16})"
kind = "token"
reason = "Internal Acme service token"
capture_group = 1
```

---

## What It Detects

| Category | Examples | Presets |
|---|---|---|
| **Known-format API keys & tokens** | AWS (`AKIA`/`ASIA`), GitHub (`ghp_`/`gho_`/`ghs_`/`github_pat_`), GitLab (`glpat-`), Slack (`xox[baprs]-`), Stripe (`sk_live_`/`rk_live_`), OpenAI (`sk-`/`sk-proj-`), Anthropic (`sk-ant-`), Google (`AIza`), Hugging Face (`hf_`), npm (`npm_`), SendGrid (`SG.`), Twilio (`SK`), Discord bot tokens, JWTs (`eyJ…`), PEM private key blocks (multi-line & truncated), `Authorization: Bearer` (token only) | `Minimal`, `Balanced`, `Paranoid` |
| **Context rules (value only)** | `.env`, shell `export`, YAML, JSON keys containing `SECRET`, `TOKEN`, `PASSWORD`, `KEY`, `CREDENTIAL`, `PRIVATE`, `AUTH`, `DATABASE_URL` (keeps key visible, hides value); `scheme://user:pass@host` connection strings | `Balanced`, `Paranoid` |
| **PII & Host Identity** | Emails, phone numbers, IPv4/IPv6, MAC addresses, **Luhn-validated** credit cards, **mod-97** IBANs, `/Users/<name>`, `/home/<name>`, `C:\Users\<name>` (username only), terminal `user@hostname` prompts, and **consistent username/hostname propagation** across the entire screenshot | `Balanced`, `Paranoid` |
| **QR Codes** | Standard dark-on-light and inverted dark-mode QR codes (2FA TOTP `otpauth://`, Wi-Fi credentials, payment URIs, embedded auth links) — decoded payloads are never logged or exposed | All |
| **Regional packs (opt-in)** | **India** (Aadhaar with **Verhoeff** checksum, PAN, `+91`), **US** (SSA-validated SSN), **EU** (VAT IDs + IBANs) | `Balanced`, `Paranoid` |
| **Entropy fallback** | High-entropy unknown tokens (Shannon entropy + length + mixed charset heuristics) | `Paranoid` |
| **Allowlist (never redacted)** | `127.0.0.1`, `0.0.0.0`, `::1`, `localhost`, `example.com/org/net` + custom user tokens/domains | All |

---

## Privacy Model (Verify It's Offline)

Nothing leaves your machine — ever. Don't take our word for it; verify it yourself:

1. **Supply-chain CI gate**: [`deny.toml`](deny.toml) bans `reqwest`, `hyper`, `ureq`, `curl`, `isahc`, `surf`, `rustls`, `openssl`, `native-tls`, `tungstenite`, `quinn`, `axum`, `actix-web`, etc. across the entire workspace lockfile. Run `cargo deny check`.
2. **Dependency cooldown**: [`.cargo/config.toml`](.cargo/config.toml) enables Rust 1.100's `global-min-publish-age = "7 days"` to mitigate rapid supply-chain attacks.
3. **Zero runtime downloads**: OCR models are fetched once at build time via `cargo xtask fetch-models` with pinned SHA-256 verification and compiled into the binary via `include_bytes!`.
4. **Zero network sockets at runtime**:
   ```sh
   # macOS / Linux: confirm 0 open TCP/UDP sockets while running
   lsof -nP -i -a -p "$(pgrep kakusu-app)"
   # Linux syscall audit:
   strace -e trace=network kakusu in.png -o out.png
   ```
5. **Zero disk writes & metadata-free output**: Screenshots stay in RAM (`Esc` drops GPU textures and clears buffers). Exported PNGs are freshly encoded with zero EXIF, `tEXt`, `iTXt`, or `zTXt` chunks.

---

## How Irreversibility Works

Traditional screenshot blur and pixelation apply a filter directly over the original text pixels, leaving enough spatial signal for deconvolution and [Depix](https://github.com/spipm/Depix)-style dictionary attacks to recover secrets.

Kakusu **never samples interior secret pixels** when rendering a redacted region:

1. Sample only the **outside border ring** around each detection box.
2. Synthesize the replacement strictly from bilinear border interpolation + coordinate-only texture (zero bits of original glyph information enter the buffer).
3. Apply cosmetic frosted blur, coarse mosaic cells, adaptive solid bar, or color-coded category label chips on top.
4. Encode a fresh metadata-free PNG.

This guarantee is enforced in CI by a **`proptest` property test** ([`crates/kakusu-core/src/redact.rs`](crates/kakusu-core/src/redact.rs)) that renders arbitrary pairs of distinct secret strings into the same bounding box, redacts both across all four styles (`Blur`, `Pixelate`, `Solid`, `Label`), and asserts their outputs are indistinguishable (`max_channel_diff <= 1`).

---

## Benchmarks

Measured honestly on Apple Silicon (`aarch64-apple-darwin`, Rust `1.100.1`, `--release` with `lto = "fat"`, `codegen-units = 1`, `strip = true`, `panic = "abort"`):

### Micro-benchmarks (`cargo xtask bench` / `criterion 0.8.2`)

| Operation | Median Time |
|---|---:|
| Layered detection (`Balanced`, 10-line `.env` + PII + 3 regional packs) | **10.2 µs** |
| Layered detection (`Paranoid`, incl. Shannon entropy fallback) | **11.2 µs** |
| Irreversible `Blur` synthesis + 2-pass blur (1080p, 5 boxes) | **1.24 ms** |
| Irreversible `Pixelate` (1080p, 5 boxes) | **110 µs** |
| Irreversible `Solid` bar (1080p, 5 boxes) | **97.7 µs** |
| Irreversible `Label` chips (1080p, 5 boxes) | **96.4 µs** |
| Clean metadata-free PNG encode (1080p) | **924 µs** |

### End-to-End & Footprint

| Metric | Measured | Budget |
|---|---:|---:|
| Embedded OCR engine warm-up (background thread) | **10 ms** | < 150 ms |
| Cold-start CLI OCR + detect + locate (`900×340` dark terminal) | **192 ms** | < 500 ms |
| Release binary — `kakusu` CLI (both ONNX models embedded) | **18 MB** | < 30 MB |
| Release binary — `kakusu-app` GPUI desktop app (models embedded) | **23 MB** | < 30 MB |
| Open network sockets (`lsof`) | **0** | **0** |

> **Honest note on RAM:** Release `kakusu-app` measured ~120 MB RSS on macOS with Metal shaders + both neural OCR models loaded into RAM (above the 80 MB idle tray target; unloading/lazy-loading the `rten` weights when minimized to tray is tracked on the roadmap).

---

## Architecture

```text
Kakusu/
├─ crates/
│  ├─ kakusu-core/      # #![forbid(unsafe_code)], pure logic, zero I/O, WASM-friendly
│  │   ├─ ocr.rs        #   OcrBackend trait, BBox, Word (with char_boxes), TextLine
│  │   ├─ detect/       #   known, context, pii, identity, qr, checksums, regional/{india,us,eu}, entropy, custom, allowlist
│  │   ├─ locate.rs     #   DocumentIndex: sub-word / cross-word / multi-line span -> BBox
│  │   ├─ redact.rs     #   irreversible Blur / Pixelate / Solid / Label + clean PNG + proptest
│  │   └─ pipeline.rs   #   OcrBackend -> Detectors -> Allowlist -> Locator -> Redactor
│  ├─ kakusu-ocr/       # OcrsBackend (ocrs 0.14 + rten 0.28, embedded ONNX, dark-mode inversion, recall suite)
│  ├─ kakusu-cli/       # `kakusu` binary (redact, --json, stdin/stdout pipes, `kakusu check`, .kakusu.toml)
│  ├─ kakusu-app/       # GPUI 0.3 desktop app (paste, split slider, manual drag, undo/redo, tray, hotkey, capture)
│  └─ kakusu-wasm/      # WebAssembly bindings for the 100% in-browser try-it demo (`web/`)
├─ web/                 # Zero-dependency HTML/CSS/JS + Web Worker demo (GitHub Pages)
├─ xtask/               # fetch-models (curl + sha2 verify, 0 net crates), verify-models, bench, build-web, bundle-macos
├─ install.sh           # One-line macOS/Linux installer with SHA-256 verification
├─ install.ps1          # One-line Windows PowerShell installer with SHA-256 verification
├─ assets/demo/         # Synthetic before/after demo screenshots (clearly fake secrets only)
├─ docs/launch.md       # X / Show HN / r/rust launch kit
└─ deny.toml            # Offline & license enforcement
```

---

## Roadmap

- [x] **v0.1**: Embedded pure-Rust OCR, layered detectors + regional packs, provably irreversible redaction, GPUI 0.3 desktop app (paste/drop/open/save, click-toggle, manual drag boxes, undo/redo, hover explanations, dark/light theme, TOML config), CLI + pipes
- [x] **v0.2**: `kakusu check` CI/pre-commit linter, `.kakusu.toml` custom rules, draggable Before/After split slider, 360 ms scanline sweep, opt-in Auto-Watch tray mode, global hotkey screen capture, Criterion benchmarks, 3-OS release pipeline
- [x] **v0.3 (core extras)**: WebAssembly try-it-in-browser demo (`kakusu-wasm` + `web/` + GitHub Pages CI), pure-Rust QR code detection & irreversible redaction (`rqrr`), consistent terminal username/hostname redaction across screenshots
- [ ] **Future**: Optional native OS OCR (`Apple Vision` / `Windows.Media.Ocr`) and `ort` PaddleOCR backends behind feature flags, tray-mode `rten` weight unloading (`< 80 MB` idle RSS)

---

## Contributing

```sh
cargo xtask fetch-models
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask bench
```

All test fixtures must use clearly fake, documented secrets (such as AWS's `AKIAIOSFODNN7EXAMPLE` and RFC 5737 TEST-NET IPs).

---

## License

Dual-licensed under **MIT** ([`LICENSE-MIT`](LICENSE-MIT)) or **Apache-2.0** ([`LICENSE-APACHE`](LICENSE-APACHE)), at your option.

See [`NOTICE`](NOTICE) for third-party component attributions and the `CC-BY-SA-4.0` license and SHA-256 checksums of the embedded `ocrs` pre-trained models.
