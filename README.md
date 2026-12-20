<div align="center">

<img src="assets/icon.png" width="84" height="84" alt="Kakusu" />

# Kakusu

**100% offline screenshot secret redactor — auto-detects keys, tokens, PII, and QR codes, destroys their pixels irreversibly, and copies the clean PNG back to your clipboard.**

[![CI](https://github.com/7Eshaan/Kakusu/actions/workflows/ci.yml/badge.svg)](https://github.com/7Eshaan/Kakusu/actions/workflows/ci.yml)
[![Release](https://github.com/7Eshaan/Kakusu/actions/workflows/release.yml/badge.svg)](https://github.com/7Eshaan/Kakusu/releases)
[![License](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-3b82f6.svg)](#license)
[![Offline](https://img.shields.io/badge/network%20crates-0%20(CI%20enforced)-10b981.svg)](#privacy-model-verify-its-offline)
[![Size](https://img.shields.io/badge/models%20embedded-18%20MB%20CLI%20%7C%2024%20MB%20App-0ea5e9.svg)](#benchmarks)

<br />

<kbd>⌘V</kbd> Paste or <kbd>⌘⇧6</kbd> Capture &nbsp;→&nbsp; **Auto-detect locally (~125 ms)** &nbsp;→&nbsp; <kbd>1</kbd>–<kbd>4</kbd> Style / <kbd>B</kbd> Split &nbsp;→&nbsp; <kbd>⏎</kbd> Copy clean PNG

<br />

<img src="assets/demo/demo.gif" alt="Kakusu scanning a leaked .env terminal offline, switching between Blur, Pixelate, Solid, and Label styles, dragging the Before/After split slider, and copying the clean PNG" width="100%" />

</div>

---

## Real-World Examples

Every output below was produced directly by the offline `kakusu` v0.3.0 binary (using clearly fake test credentials).

### 1. Terminal & `.env` Secrets (Values Hidden, Keys & `127.0.0.1` Preserved)
<img src="assets/demo/hero_before_after.png" alt="Terminal .env before and after irreversible Blur redaction in 128 ms" width="100%" />

### 2. Browser URL Query Secrets & DevTools Headers (`?api_key=`, Bearer JWT, `X-API-Key`)
<img src="assets/demo/showcase_devtools.png" alt="Browser URL bar and DevTools headers redacted offline in 126 ms" width="100%" />

### 3. 2FA Setup QR Codes + Backup Keys (Both Pixels & Text Destroyed — Label Style)
<img src="assets/demo/showcase_qr.png" alt="2FA TOTP QR code and setup key redacted with vector Label chips in 120 ms" width="100%" />

---

## Why Kakusu?

- **Provably offline**: Zero network crates in `Cargo.lock` (enforced by [`deny.toml`](deny.toml) in CI), pure-Rust [`ocrs`](https://github.com/robertknight/ocrs) + `rten` neural OCR models embedded inside the binary (SHA-256 pinned, zero runtime downloads), plus native on-device **Apple Vision** (Apple Neural Engine) on macOS — zero telemetry, zero temp files.
- **Provably irreversible**: Plain blur and fine pixelation can be inverted by deconvolution / Depix-style attacks. Kakusu **destroys** the original pixels by synthesizing replacements strictly from surrounding outside border pixels before applying visual styling, then outputs a freshly encoded metadata-free PNG.
- **Native desktop app** built with Rust and [GPUI 0.3](https://gpui.rs). Both offline models ship with the app and CLI. See [benchmarks](#benchmarks) for detection times and memory use.
- **Built for real developer workflows**: Keyboard-first (`Cmd/Ctrl+V` → `Enter` / `Shift+Enter` Copy & Hide), **Auto-Watch** tray mode (*"Screenshot like normal. Kakusu already cleaned it."*), multi-monitor crosshair capture (`⌘⇧6` / `Ctrl+Shift+6`), draggable Before/After split slider (`B`), Quiet-at-Rest Hover-Spotlight overlays (`H` to toggle), 1-click **Try sample**, and **`kakusu check`** to lint repo screenshots in CI / pre-commit.

---

## Install

### Quick install (macOS, Linux, Windows — SHA-256 verified)

**macOS (Apple Silicon & Intel) and Linux (x86_64):**

```sh
curl -fsSL https://raw.githubusercontent.com/7Eshaan/Kakusu/main/install.sh | sh
```

- On macOS, installs the `kakusu` CLI to `~/.local/bin` and **`Kakusu.app`** (with custom icon) into `/Applications/Kakusu.app`.
- On Linux, installs `kakusu` and `kakusu-app` to `~/.local/bin` plus a desktop launcher entry.
- Verifies every archive against `SHA256SUMS.txt` from [GitHub Releases](https://github.com/7Eshaan/Kakusu/releases). Set `KAKUSU_VERSION=v0.3.0` to pin a specific tag.

**Windows (PowerShell, x86_64):**

```powershell
irm https://raw.githubusercontent.com/7Eshaan/Kakusu/main/install.ps1 | iex
```

### Direct downloads (`.dmg`, `.exe`, and archives)

Download pre-built desktop apps and CLI archives (with OCR models embedded) directly from [GitHub Releases](https://github.com/7Eshaan/Kakusu/releases) and verify against `SHA256SUMS.txt`:

- **macOS**: `Kakusu-<version>-aarch64-apple-darwin.dmg` (Apple Silicon) or `x86_64-apple-darwin.dmg` (Intel) — open and drag `Kakusu.app` to `Applications`
- **Windows**: `Kakusu-<version>-x86_64-pc-windows-msvc.exe` (standalone desktop app) or `.zip` (desktop app + `kakusu.exe` CLI)
- **Linux**: `kakusu-<version>-x86_64-unknown-linux-gnu.tar.gz` (`kakusu` + `kakusu-app`)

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
| `Enter` / `Shift+Enter` | Irreversibly redact & copy clean, metadata-free PNG to clipboard (`Shift+Enter` copies & hides Kakusu immediately) |
| `1` / `2` / `3` / `4` | Switch redaction style (`Blur` / `Pixelate` / `Solid` / `Label`) |
| `Space` | Toggle Before (original) / After (redacted) |
| `B` | Toggle Split. Click to glide, drag to compare, or flick to either edge. |
| `←` / `→` in Split | Move the divider by 10 percentage points. Copy and Save always use the redacted image. |
| `H` | Show / hide detection overlay outlines for a pure clean preview |
| `Click box` | Toggle a detection, hover for the reason, or right-click a text finding for exception options |
| `J` / `K` | Zoom to the next / previous finding, starting with lower confidence findings on `J` |
| `X` | Skip or hide the selected finding. In a PNG recheck, add a box or restore a skipped region. |
| `A` | Hide all exact OCR matches for the selected text in one undo step |
| `V` | Check the rendered PNG locally |
| `Drag on image` | Draw a manual box. Drag the box to move it or a corner to resize it. Right-click to delete. |
| `⌘Z` / `⌘⇧Z` | Undo / Redo (`Ctrl+Z` / `Ctrl+Shift+Z` on Windows/Linux) |
| `⌘S` / `Ctrl+S` | Save clean metadata-free PNG to disk |
| `⌘O` / `Ctrl+O` | Open image file |
| `⌘⇧6` / `Ctrl+Shift+6` | Multi-monitor interactive crosshair region-selection capture (`Enter` for full screen, `Esc` to cancel) |
| `⌘+` / `⌘-` / `⌘0` | Zoom in / out / fit (`Cmd/Ctrl + Scroll` to zoom, scroll or middle-drag to pan) |
| `⌘,` / `Ctrl+,` | Open in-app Settings drawer (Auto-Copy, QR and barcode toggles, Regional PII packs, padding, Allowlist) |
| `Esc` | Close Settings, cancel a drag, or finish review and fit the image. Outside review, clear the image, then press again to hide the window. |
| `⌘Q` / `Ctrl+Q` | Quit Kakusu |

**Guided review** works in Original and Redacted. Press `J` to start. Use `Space` to compare the selected region before deciding whether to hide it. **Hide all matches** is available when a finding maps to one recognized value. It searches the current OCR text for that exact sequence, including inside longer strings. Different casing or OCR mistakes can leave copies unmatched. Your edits stay with this image through rescans. If Kakusu can’t confidently match a skipped finding after new OCR, it hides that finding again.

**Check PNG** scans the rendered export in memory with your current settings. Use `J` and `K` to inspect possible PNG matches and any skipped source regions that still need review. Press `X` to hide a region, then `V` to check again. This optional check never copies or saves the image. OCR can miss the same text twice, so inspect the full preview before sharing.

**Auto-Watch** is opt-in from the header or tray. When a new clipboard image contains findings, Kakusu tries to replace it with a redacted image. The jade checkmark signals a completed copy. **Auto-Copy on paste** applies only to pasted images. Both recheck the clipboard and active settings before writing. Another app can still change the clipboard between the final check and the write.

**If scanning fails**, Copy, Copy & Hide and Save stay blocked. Retry the scan or check the entire image, draw any missing boxes and confirm manual review. Editing the reviewed redactions requires another confirmation. A failed scan never triggers automatic copying.

**Right-click a text finding** to choose **Skip once** for this image. For a single recognized value, **Always allow** saves that value in plain text in your local `config.toml` and leaves it visible in future scans. You can remove saved exceptions in Settings.

### Live Shield for macOS (source builds)

Use Kakusu to prepare a window for your recorder, stream or screen-watching agent. **Share only the window named Kakusu — Protected Preview.** A viewer with independent screen access can still see your desktop. Kakusu captures no audio and saves no video.

1. Open **Live Shield** in the desktop header or tray. Allow Screen Recording in System Settings if prompted. Use a Metal-capable Mac with ScreenCaptureKit (macOS 12.3 or newer).
2. Select a display directly, then choose an app or **All allowed apps**. Review **Blocklist**. Kakusu and Notification Center are excluded. Defaults also exclude several password managers, messaging apps and OBS. Check each app and helper you use. Exclusion can reveal windows behind it.
3. Choose **Start Shield** or press `⌘⇧7`. Changing the display, application or blocklist keeps shared output black. Use **Check locally** if stopped, inspect the controls monitor, then choose **Share source**.
4. Drag on the controls monitor to pin a region. Pins drawn in **Main display** mode apply globally. Pins on a named display are additional and follow its display ID. **Remove last** removes a pin in the current scope. Pins use relative positions on the 16∶9 output. Recheck them after moving windows or adjusting displays.
5. In OBS, use macOS window capture and choose **Kakusu — Protected Preview**. Keep it visible and test blackout in your viewer before going live. Avoid sharing the entire app, controls or display. Check what the viewer shows if the window closes.
6. Press `⌘⇧8` for emergency blackout. Use **Resume Shield** in controls to release the latch. `⌘⇧9` shows the preview. Stop leaves a black window available for the viewer. **Close preview** removes it.

**Strict mode** holds the last protected image during analysis and publishes the exact frame scanned. It skips intermediate frames under load. Output rate and latency depend on OCR and scene complexity. A failed analysis produces black output. Previously detected areas can stay covered after movement. OCR can still miss secrets, especially small text. Use exclusions and pins for sensitive material. The upper right stays covered for notifications.

**Auto-start** optionally watches an app launch, including when already running at Kakusu startup. It cannot detect recording activity. New applications require a fresh session. Editing pins preserves the capture scope. Changing the OCR engine, regional rules, barcode scanning or effective Shield padding (minimum 8 px) stops the preview until you restart Shield. **Desktop boxes** are optional local hints that can lag or be absent from another app's capture.

### Agent Shield for macOS (source builds)

A computer-use client can request a protected PNG using the saved Live Shield policy. Set up the source and permissions first. Read stdout as binary.

```sh
kakusu capture --shield --stdout
```

For repeated requests and screen coordinates use `kakusu capture --shield --stdio`. See the [integration guide and Python examples](docs/agent-shield.md). The CLI runs independently of the desktop preview. Stop it separately. Agents with independent screen capture, accessibility, file or clipboard access can bypass this protection.

### CLI (`kakusu`)

```sh
# Redact a screenshot (default style: Blur, default preset: Balanced)
kakusu in.png -o out.png

# Opt into 1D barcode masking independently of QR detection
kakusu in.png -o out.png --barcodes
kakusu check --barcodes docs/

# Use native macOS Apple Vision (Neural Engine) from the CLI
kakusu in.png -o out.png --engine vision

# Redact straight from clipboard back to clipboard (great for Raycast / shortcuts / aliases)
kakusu --clipboard
kakusu --clipboard --style label

# Batch-redact an entire directory of screenshots recursively
kakusu docs/ -o docs-clean/ --style blur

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

Or add to `.pre-commit-config.yaml` (backed by [`.pre-commit-hooks.yaml`](.pre-commit-hooks.yaml)):

```yaml
repos:
  - repo: https://github.com/7Eshaan/Kakusu
    rev: v0.3.0
    hooks:
      - id: kakusu-check
```

### Custom Rules & Per-Project Profiles (`.kakusu.toml`)

Drop a `.kakusu.toml` in your repo root (auto-loaded by `kakusu` and `kakusu check`), or edit `~/.config/kakusu/config.toml` for the desktop app:

```toml
preset = "balanced"
style = "blur"
detect_barcodes = false  # Set to true to scan for 1D barcodes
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

The CLI and desktop app share detection and localization code. Use the same OCR engine and settings to compare results. File redaction and check default to `ocrs`. Agent Shield uses the desktop engine preference. The CLI rejects invalid custom patterns or missing capture groups with exit code 2. The screenshot editor skips the broken rule and runs the remaining detectors. Live and Agent Shield stop if a rule fails validation.

On macOS, **Auto** gives Apple Vision 800 ms to become ready and recognize an image. If Vision takes longer or fails, Kakusu scans with offline `ocrs`. Choose **Apple Vision** in Settings or `--engine vision` in the CLI to require Vision. That mode reports a scan failure after a five-second wait. The limits cover waiting for Vision. Image preparation, fallback OCR and detection take additional time.

| Category | Examples | Presets |
|---|---|---|
| **Known-format API keys & tokens** | AWS (`AKIA`/`ASIA`/`ABIA`/`ACCA`), GitHub (`ghp_`/`gho_`/`ghs_`/`github_pat_`), GitLab (`glpat-`), Slack (`xox[baprs]-` & webhooks), Stripe (`sk_live_`/`rk_live_`/`sk_test_`/`whsec_`), OpenAI (`sk-`/`sk-proj-`), Anthropic (`sk-ant-`), xAI (`xai-`), Groq (`gsk_`), Resend (`re_`), Supabase (`sbp_`/`sb_secret_`), Linear (`lin_api_`), PyPI (`pypi-`), DigitalOcean (`do[por]_v1_`), Google (`AIza`/`GOCSPX-`/`ya29.`), Hugging Face (`hf_`), npm (`npm_`), SendGrid (`SG.`), Twilio (`SK`), Discord bot & webhook tokens, Azure `AccountKey`, JWTs (`eyJ…`), PEM private key blocks, Authorization and Proxy-Authorization (Bearer, Basic, Token, ApiKey), and `X-API-Key` headers (value only) | `Minimal`, `Balanced`, `Paranoid` |
| **Context rules (value only)** | `.env`, shell `export`, YAML, JSON keys containing `SECRET`, `TOKEN`, `PASSWORD`, `KEY`, `CREDENTIAL`, `PRIVATE`, `AUTH`, `DATABASE_URL` (keeps key visible, hides value); `scheme://user:pass@host` connection strings; URL query secrets (`?api_key=`, `&token=`, `&X-Amz-Signature=`); CLI secret flags (`--token`, `--password`, `curl -u user:pass`) | `Balanced`, `Paranoid` |
| **Session and recovery credentials** | Session values in Cookie and Set-Cookie headers, backup and recovery codes under a matching heading | `Balanced`, `Paranoid` |
| **PII & Host Identity** | Emails, phone numbers, IPv4/IPv6, MAC addresses, **Luhn-validated** credit cards, **mod-97** IBANs, `/Users/<name>`, `/home/<name>`, `C:\Users\<name>` (username only), terminal `user@hostname` prompts, and **consistent username/hostname propagation** across the entire screenshot | `Balanced`, `Paranoid` |
| **QR Codes** | Standard dark-on-light and inverted dark-mode QR codes (2FA TOTP `otpauth://`, Wi-Fi credentials, payment URIs, embedded auth links) — decoded payloads are never logged or exposed | All |
| **1D barcodes (opt-in)** | High-contrast horizontal or vertical barcode patterns, including inverted colors. No payload decoding. | All |
| **Regional packs (opt-in)** | **India** (Aadhaar with **Verhoeff** checksum, PAN, `+91`), **US** (SSA-validated SSN), **EU** (VAT IDs + IBANs) | `Balanced`, `Paranoid` |
| **Entropy fallback** | High-entropy unknown tokens (Shannon entropy + length + mixed charset heuristics) | `Paranoid` |
| **Allowlist (never redacted)** | `127.0.0.1`, `0.0.0.0`, `::1`, `localhost`, `example.com/org/net` + custom user tokens/domains | All |

Kakusu checks for wrapped credentials, including known token prefixes split across lines. Both OCR engines adjust very low contrast before recognition. Embedded OCR can retry uncertain words using a small enlarged crop.

Enable **Detect 1D barcodes** in Settings or pass `--barcodes`. This optional pattern detector can miss skewed, noisy or cropped codes and can flag striped graphics. Check printed digits separately and draw a manual box if needed.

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
5. **Local processing and clean exports.** Kakusu keeps screenshots in memory unless you save an image. Preferences and permanent exceptions are stored locally. OCR debug logs omit recognized words. Exported PNGs contain only the header, image data and end marker.

---

## How Irreversibility Works

Traditional screenshot blur and pixelation apply a filter directly over the original text pixels, leaving enough spatial signal for deconvolution and [Depix](https://github.com/spipm/Depix)-style dictionary attacks to recover secrets.

Kakusu **never samples interior secret pixels** when rendering a redacted region:

1. Sample the outside border of each box, skipping pixels inside **every enabled box**, including manual and QR regions. Use a neutral color if no safe pixels are available.
2. Synthesize a replacement from the safe colors and pixel coordinates.
3. Apply cosmetic frosted blur, coarse mosaic cells, adaptive solid bar, or color-coded category label chips on top.
4. Encode a fresh metadata-free PNG.

[Property tests](crates/kakusu-core/src/redact.rs) change the pixels inside adjacent, overlapping and nested boxes and check that the output stays identical across all four styles. They also verify that pixels outside those boxes stay unchanged. **Review the preview before sharing.** A missed or disabled finding can still be visible.

---

## Benchmarks

Measured honestly on Apple Silicon (`aarch64-apple-darwin`, Rust `1.100.1`, `--release` with `lto = "fat"`, `codegen-units = 1`, `strip = true`, `panic = "abort"`):

### Detection coverage

The [pixel coverage suite](crates/kakusu-ocr/tests/coverage.rs) checks 18 synthetic screenshots, including wrapped credentials, session cookies, recovery codes, punctuation, faint text, a 1D barcode and JPEG compression. A region passes only if enabled boxes cover every labeled pixel. Both engines also left all 31 marked safe areas visible.

| OCR engine | Fully covered regions | Unmatched boxes per image | Warm p50 | Warm p95 |
|---|---:|---:|---:|---:|
| Pure Rust `ocrs` | 54/54 | 0 | 124.1 ms | 462.3 ms |
| Apple Vision | 54/54 | 0 | 40.2 ms | 87.0 ms |

One release run per engine used Balanced with 4 px padding. Times include OCR, detection, localization, QR and optional barcode scanning after a blank warm-up. With 18 samples, p95 is the slowest image. First use can be much slower. An unmatched box misses every labeled region. A box can cover extra text and still match, so review the preview before sharing.

In a separate 4K test with a terminal on a flat background, both engines covered all five sensitive regions and kept the database host visible. When `ocrs` confuses a credential separator with a zero, Kakusu can retry the ambiguous text in a small crop. If the evidence is inconclusive, the full sensitive assignment value stays masked.

### Historical micro-benchmarks (`cargo xtask bench` / `criterion 0.8.2`)

| Operation | Median Time |
|---|---:|
| Layered detection (`Balanced`, 10-line `.env` + 34 known formats + PII + 3 regional packs) | **13.5 µs** |
| Layered detection (`Paranoid`, incl. Shannon entropy fallback) | **14.5 µs** |
| Irreversible `Blur` rounded glass pills + 2-pass blur (1080p, 5 boxes) | **1.44 ms** |
| Irreversible `Pixelate` (1080p, 5 boxes) | **110 µs** |
| Irreversible `Solid` rounded pill bars (1080p, 5 boxes) | **270 µs** |
| Irreversible `Label` rounded chips + AA vector typography (1080p, 5 boxes) | **370 µs** |
| Clean metadata-free PNG encode (1080p) | **845 µs** |

### Historical end-to-end results and footprint

| Metric | Measured | Budget |
|---|---:|---:|
| Embedded OCR engine warm-up (background thread) | **10 ms** | < 150 ms |
| Warm Apple Vision OCR + detect + redact (`980×440` terminal, macOS ANE) | **~125 ms** | < 500 ms |
| Cold-start `ocrs` CLI OCR + detect + locate (`900×340` dark terminal) | **192 ms** | < 500 ms |
| Release binary — `kakusu` CLI (both ONNX models embedded) | **18 MB** | < 30 MB |
| Release binary — `kakusu-app` GPUI desktop app (models embedded) | **24 MB** | < 30 MB |
| Open network sockets (`lsof`) | **0** | **0** |

**Memory on macOS.** In a release build instrumented for a 4K editing test, resident memory after closing the preview fell from 396 MiB to 174 MiB. It stayed near 174 MiB after the embedded models unloaded. These are measurements from one Apple Silicon Mac using `ocrs`.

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
│  ├─ kakusu-live/      # ScreenCaptureKit, strict OCR, Metal output and protected agent observations
│  ├─ kakusu-cli/       # `kakusu` binary (redact, --json, stdin/stdout pipes, `kakusu check`, .kakusu.toml)
│  └─ kakusu-app/       # GPUI 0.3 desktop app (paste, split slider, manual drag, undo/redo, tray, hotkey, capture)
├─ xtask/               # fetch-models (curl + sha2 verify, 0 net crates), verify-models, bench, bundle-macos
├─ install.sh           # One-line macOS/Linux installer with SHA-256 verification
├─ install.ps1          # One-line Windows PowerShell installer with SHA-256 verification
├─ assets/demo/         # Synthetic before/after demo screenshots (clearly fake secrets only)
├─ docs/launch.md       # X / Show HN / r/rust launch kit
└─ deny.toml            # Offline & license enforcement
```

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
