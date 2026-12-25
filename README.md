<div align="center">

<img src="assets/icon.png" width="84" height="84" alt="AshFade" />

# AshFade

*Formerly **Kakusu** — see [CHANGELOG.md](CHANGELOG.md) for v0.7.0 migration notes.*

**100% offline screenshot secret redactor — auto-detects keys, tokens, PII, and QR codes, destroys their pixels irreversibly, and copies the clean PNG back to your clipboard.**

[![CI](https://github.com/7Eshaan/AshFade/actions/workflows/ci.yml/badge.svg)](https://github.com/7Eshaan/AshFade/actions/workflows/ci.yml)
[![Release](https://github.com/7Eshaan/AshFade/actions/workflows/release.yml/badge.svg)](https://github.com/7Eshaan/AshFade/releases)
[![License](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-3b82f6.svg)](#license)
[![Offline](https://img.shields.io/badge/network%20crates-0%20(CI%20enforced)-10b981.svg)](#privacy-model-verify-its-offline)
[![Size](https://img.shields.io/badge/models%20embedded-18.3%20MiB%20CLI%20%7C%2024.4%20MiB%20App-0ea5e9.svg)](#benchmarks)

<br />

<kbd>⌘V</kbd> Paste or <kbd>⌘⇧6</kbd> Capture &nbsp;→&nbsp; **Detect locally** &nbsp;→&nbsp; <kbd>1</kbd>–<kbd>4</kbd> Style / <kbd>B</kbd> Split &nbsp;→&nbsp; <kbd>⏎</kbd> Copy clean PNG

<br />

<img src="assets/demo/demo.gif" alt="AshFade scanning a leaked .env terminal offline, switching between Blur, Pixelate, Solid, and Label styles, dragging the Before/After split slider, and copying the clean PNG" width="100%" />

</div>

---

## What’s new in v0.8.1

- **Signed 1-click updates enabled out of the box.** Ships the embedded Ed25519 verifying public key and publishes cryptographically signed `SHA256SUMS.txt.sig` manifests from release CI so verified in-app and `ashfade update` installs work automatically.

## What’s new in v0.8.0

- **Ember Orange brand identity & true-black dark mode.** Pure `#000000` dark surfaces with crisp achromatic grays, open theme-aware **Veiled Prism** header logo (matching updated tray, Dock, and `.icns` icons), Ember Orange primary CTAs (`Paste screenshot`, `Copy clean image`, `Retry scan`), and an Ember-accented curved Before/After split divider.
- **Bespoke redaction style switcher.** Custom vector icons for **Blur**, **Pixelate**, **Solid**, and **Label** inside a variable-width spring-animated segmented pill with `1`–`4` keybind badges.
- **Manual Ed25519-signed updater.** On-demand **Check for updates** in Settings (`AshFade → Check for Updates…`) and `ashfade update [--check|--json]` in the CLI, using hardened HTTPS-only OS `curl` + pure-Rust Ed25519 (`ed25519-compact`) & SHA-256 verification and atomic OS swaps—preserving **0 networking crates** in `Cargo.lock` and **0 background network activity**.

## What’s new in v0.7.0

- **Renamed from Kakusu to AshFade.** CLI is now `ashfade` (`ashfade check`), desktop app is `ashfade-app` / `AshFade.app` (`dev.ashfade.app`), configuration lives at `~/.config/ashfade/config.toml` / `.ashfade.toml`, and installer environment variables are `ASHFADE_VERSION` / `ASHFADE_INSTALL_DIR`.

## What’s new in v0.6.0

- **Redesigned desktop UI with embedded Geist typography.** Bundles official **Geist** and **Geist Mono** fonts statically (100% offline, zero downloads) paired with a monochrome obsidian/paper shell and sharp Geist semantic accents across detection categories, switches, and settings.
- **New Veiled Prism logo.** Original letter-free icon across the app header, animated Retina menu bar (scanning laser sweep + completion checkmark), macOS Dock, and `.icns` bundle.
- **Curved spring Before/After split slider.** Velocity-driven quadratic Bézier divider (`B`) with grab-point offset, parting chevrons, intro hint sweep, and keyboard precision (`←`/`→` or `↑`/`↓` by 1%, `⇧` + Arrow / `PgUp`/`PgDn` by 10%, `Home`/`End`).
- **Streamlined workspace craft.** Calm optical darkroom stage behind loaded screenshots (with ruler hairlines and corner crop marks), Geist architectural grid on launch, typographic `-TYPE` category filters, and a compact monochrome `Copy clean image` button that morphs into a vector-drawn `✓ Copied` capsule.

---

## Real-World Examples

Every output below was produced directly by the offline `ashfade` binary (using clearly fake test credentials).

### 1. Terminal & `.env` Secrets (Values Hidden, Keys & `127.0.0.1` Preserved)
<img src="assets/demo/hero_before_after.png" alt="Terminal .env before and after irreversible Blur redaction in 128 ms" width="100%" />

### 2. Browser URL Query Secrets & DevTools Headers (`?api_key=`, Bearer JWT, `X-API-Key`)
<img src="assets/demo/showcase_devtools.png" alt="Browser URL bar and DevTools headers redacted offline in 126 ms" width="100%" />

### 3. 2FA Setup QR Codes + Backup Keys (Both Pixels & Text Destroyed — Label Style)
<img src="assets/demo/showcase_qr.png" alt="2FA TOTP QR code and setup key redacted with vector Label chips in 120 ms" width="100%" />

---

## Why AshFade?

- **Provably offline**: Zero network crates in `Cargo.lock` (enforced by [`deny.toml`](deny.toml) in CI), pure-Rust [`ocrs`](https://github.com/robertknight/ocrs) + `rten` neural OCR models embedded inside the binary (SHA-256 pinned, zero runtime downloads), plus native on-device **Apple Vision** (Apple Neural Engine) on macOS — zero telemetry, zero temp files.
- **Provably irreversible**: Plain blur and fine pixelation can be inverted by deconvolution / Depix-style attacks. AshFade **destroys** the original pixels by synthesizing replacements strictly from surrounding outside border pixels before applying visual styling, then outputs a freshly encoded metadata-free PNG.
- **Native desktop app** built with Rust and [GPUI 0.3](https://gpui.rs). Both offline models ship with the app and CLI. See [benchmarks](#benchmarks) for detection times and binary sizes.
- **Built for real developer workflows**: Keyboard-first (`Cmd/Ctrl+V` → `Enter` / `Shift+Enter` Copy & Hide), **Auto-Watch** tray mode (*"Screenshot like normal. AshFade already cleaned it."*), multi-monitor crosshair capture (`⌘⇧6` / `Ctrl+Shift+6`), draggable Before/After split slider (`B`), Quiet-at-Rest Hover-Spotlight overlays (`H` to toggle), 1-click **Try sample**, and **`ashfade check`** to lint repo screenshots in CI / pre-commit.

---

## Install

### Quick install (macOS, Linux, Windows — SHA-256 verified)

**macOS (Apple Silicon & Intel) and Linux (x86_64):**

```sh
curl -fsSL https://raw.githubusercontent.com/7Eshaan/AshFade/main/install.sh | sh
```

- On macOS, installs the `ashfade` CLI to `~/.local/bin` and **`AshFade.app`** (with custom icon) into `/Applications/AshFade.app`.
- On Linux, installs `ashfade` and `ashfade-app` to `~/.local/bin` plus a desktop launcher entry.
- Verifies every archive against `SHA256SUMS.txt` from [GitHub Releases](https://github.com/7Eshaan/AshFade/releases). Set `ASHFADE_VERSION=v0.8.1` to pin a specific tag.

**Windows (PowerShell, x86_64):**

```powershell
irm https://raw.githubusercontent.com/7Eshaan/AshFade/main/install.ps1 | iex
```

### Direct downloads (`.dmg`, `.exe`, and archives)

Download pre-built desktop apps and CLI archives (with OCR models embedded) directly from [GitHub Releases](https://github.com/7Eshaan/AshFade/releases) and verify against `SHA256SUMS.txt`:

- **macOS**: `AshFade-<version>-aarch64-apple-darwin.dmg` (Apple Silicon) or `x86_64-apple-darwin.dmg` (Intel) — open and drag `AshFade.app` to `Applications`
- **Windows**: `AshFade-<version>-x86_64-pc-windows-msvc.exe` (standalone desktop app) or `.zip` (desktop app + `ashfade.exe` CLI)
- **Linux**: `ashfade-<version>-x86_64-unknown-linux-gnu.tar.gz` (`ashfade` + `ashfade-app`)

### Build from source (Rust 1.100.1+)

```sh
git clone https://github.com/7Eshaan/AshFade.git
cd AshFade

# Download the pinned OCR models once and verify their SHA-256 checksums
cargo xtask fetch-models

# Run the GPUI desktop app (or build a native macOS AshFade.app bundle)
cargo run --release -p ashfade-app
cargo xtask bundle-macos --release && open target/AshFade.app

# Or install the CLI binary
cargo install --path crates/ashfade-cli --locked
```

> **macOS note:** `ashfade-app` enables `runtime-shaders` by default so you can build with just Xcode Command Line Tools (no full Xcode.app required). If you have full Xcode installed and want precompiled Metal shaders, pass `--no-default-features`.

---

## Usage

### Desktop App (`ashfade-app`)

```sh
ashfade-app                  # Launch empty drop target
ashfade-app --paste          # Immediately paste & scan clipboard on launch
ashfade-app screenshot.png   # Open and scan a file directly
```

| Shortcut | Action |
|---|---|
| `⌘V` / `Ctrl+V` | Paste screenshot from clipboard (or drag & drop PNG/JPEG/WebP anywhere) |
| `Enter` / `Shift+Enter` | Irreversibly redact & copy clean, metadata-free PNG to clipboard (`Shift+Enter` copies & hides AshFade immediately) |
| `1` / `2` / `3` / `4` | Switch redaction style (`Blur` / `Pixelate` / `Solid` / `Label`) |
| `Space` | Toggle Before (original) / After (redacted) |
| `B` | Toggle Split. Click to glide or drag the spring-curved divider to compare Before and After. |
| `←` / `→` / `↑` / `↓` in Split | Move the divider by 1% (`⇧` + Arrow or `PgUp`/`PgDn` by 10%, `Home`/`End` to 0%/100%). Copy and Save always use the redacted image. |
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
| `⌘,` / `Ctrl+,` | Open in-app Settings drawer (Auto-Copy, QR toggle, OCR engine, Regional PII packs, padding, Allowlist) |
| `Esc` | Close Settings, cancel a drag, or finish review and fit the image. Outside review, clear the image, then press again to hide the window. |
| `⌘Q` / `Ctrl+Q` | Quit AshFade |

**Guided review** works in Original and Redacted and stays hidden until invoked. Press `J` to start. Use `Space` to compare the selected region before deciding whether to hide it. **Hide all matches** is available when a finding maps to one recognized value. It searches the current OCR text for that exact sequence, including inside longer strings. Different casing or OCR mistakes can leave copies unmatched. Your edits stay with this image through rescans. If AshFade can’t confidently match a skipped finding after new OCR, it hides that finding again.

**Check PNG** (`V`) scans the rendered export in memory with your current settings. Use `J` and `K` to inspect possible matches and skipped regions. Press `X` to hide a region. After you resolve the last item, AshFade prompts you to press `V` to check again. This optional check never copies or saves the image. OCR can miss the same text twice, so inspect the full preview before sharing.

**Auto-Watch** is opt-in from the header or tray. It ignores the clipboard contents present when you enable it. When a new clipboard image contains findings, AshFade tries to replace it with a redacted image. The green checkmark signals a completed copy.

**Auto-Copy on paste** applies only to pasted images. Both automatic modes recheck the clipboard and active settings before writing. Another app can still change the clipboard between the final check and the write. If you edit the image while a copy is being prepared, press `Enter` again to copy the latest version.

**If scanning fails**, Copy, Copy & Hide and Save stay blocked. Retry the scan or check the entire image, draw any missing boxes and confirm manual review. Editing the reviewed redactions requires another confirmation. A failed scan never triggers automatic copying.

**Right-click a text finding** to choose **Skip once** for this image. For a single recognized value, **Always allow** saves that value in plain text in your local `config.toml` and leaves it visible in future scans. You can remove saved exceptions in Settings.

### CLI (`ashfade`)

```sh
# Redact a screenshot (default style: Blur, default preset: Balanced)
ashfade in.png -o out.png

# Use native macOS Apple Vision (Neural Engine) from the CLI
ashfade in.png -o out.png --engine vision

# Redact straight from clipboard back to clipboard (great for Raycast / shortcuts / aliases)
ashfade --clipboard
ashfade --clipboard --style label

# Batch-redact an entire directory of screenshots recursively
ashfade docs/ -o docs-clean/ --style blur

# Use Label chips for docs/tutorials, or Paranoid preset (includes entropy fallback)
ashfade in.png -o out.png --style label --preset paranoid --region india --region us

# Print a JSON detection report without modifying the image
ashfade --json in.png

# Unix pipe mode (stdin -> stdout clean PNG)
cat in.png | ashfade - -o - --style pixelate > out.png
```

Use a separate batch output directory. AshFade skips an existing output folder nested inside the input and rejects conflicting output paths before writing.

### Lint Repo Screenshots in CI / Pre-Commit (`ashfade check`)

Prevent accidental secret leaks in `docs/`, READMEs, and PRs — exits with code **`1`** if any secret is detected:

```sh
ashfade check docs/ assets/
ashfade check --json docs/
```

Or add to `.pre-commit-config.yaml` (backed by [`.pre-commit-hooks.yaml`](.pre-commit-hooks.yaml)):

```yaml
repos:
  - repo: https://github.com/7Eshaan/AshFade
    rev: v0.8.1
    hooks:
      - id: ashfade-check
```

### Custom Rules & Per-Project Profiles (`.ashfade.toml`)

The CLI loads `.ashfade.toml` from the directory where you run `ashfade` or `ashfade check`. The desktop app uses `~/.config/ashfade/config.toml` on macOS and Linux and `%APPDATA%\ashfade\config.toml` on Windows.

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

The CLI and desktop app share detection and localization code. Use the same OCR engine and settings to compare results. File redaction and `ashfade check` default to `ocrs` for cross-OS determinism. The CLI rejects invalid custom patterns or missing capture groups with exit code `2`. The desktop app skips the broken rule and runs the remaining detectors.

On macOS, **Auto** gives Apple Vision up to 2 seconds to recognize an image and automatically falls back to offline `ocrs` if Vision is slow or unavailable. Choosing **Apple Vision** in Settings or `--engine vision` in the CLI requires Vision (5-second warm budget, with a 30-second first-run budget for Apple Neural Engine compilation).

On small images (up to 512,000 pixels), a short credential can indicate that other keys were cut off. In that case AshFade cross-checks Vision’s results with one pass of the embedded OCR engine. This can add scan time. The check runs offline within the same timeout and keeps Vision’s original findings.

| Category | Examples | Presets |
|---|---|---|
| **Known-format API keys & tokens** | AWS (`AKIA`/`ASIA`/`ABIA`/`ACCA`), GitHub (`ghp_`/`gho_`/`ghs_`/`github_pat_`), GitLab (`glpat-`), Slack (`xox[baprs]-` & webhooks), Stripe (`sk_live_`/`rk_live_`/`sk_test_`/`whsec_`), OpenAI (`sk-`/`sk-proj-`), Anthropic (`sk-ant-`), xAI (`xai-`), Groq (`gsk_`), Resend (`re_`), Supabase (`sbp_`/`sb_secret_`), Linear (`lin_api_`), PyPI (`pypi-`), DigitalOcean (`do[por]_v1_`), Google (`AIza`/`GOCSPX-`/`ya29.`), Hugging Face (`hf_`), npm (`npm_`), SendGrid (`SG.`), Twilio (`SK`), Discord bot & webhook tokens, Azure `AccountKey`, JWTs (`eyJ…`), PEM private key blocks, Authorization and Proxy-Authorization (Bearer, Basic, Token, ApiKey), and `X-API-Key` headers (value only) | `Minimal`, `Balanced`, `Paranoid` |
| **Context rules (value only)** | `.env`, shell `export`, YAML, JSON keys containing `SECRET`, `TOKEN`, `PASSWORD`, `KEY`, `CREDENTIAL`, `PRIVATE`, `AUTH`, `DATABASE_URL` (keeps key visible, hides value); `scheme://user:pass@host` connection strings; URL query secrets (`?api_key=`, `&token=`, `&X-Amz-Signature=`); CLI secret flags (`--token`, `--password`, `curl -u user:pass`) | `Balanced`, `Paranoid` |
| **Session and recovery credentials** | Session values in Cookie and Set-Cookie headers, backup and recovery codes under a matching heading | `Balanced`, `Paranoid` |
| **PII & Host Identity** | Emails, phone numbers, IPv4/IPv6, MAC addresses, **Luhn-validated** credit cards, **mod-97** IBANs, `/Users/<name>`, `/home/<name>`, `C:\Users\<name>` (username only), terminal `user@hostname` prompts, and **consistent username/hostname propagation** across the entire screenshot | `Balanced`, `Paranoid` |
| **QR Codes** | Standard dark-on-light and inverted dark-mode QR codes (2FA TOTP `otpauth://`, Wi-Fi credentials, payment URIs, embedded auth links) — decoded payloads are never logged or exposed | All |
| **Regional packs (opt-in)** | **India** (Aadhaar with **Verhoeff** checksum, PAN, `+91`), **US** (SSA-validated SSN), **EU** (per-country VAT IDs) | `Balanced`, `Paranoid` |
| **Entropy fallback** | High-entropy unknown tokens (Shannon entropy + length + mixed charset heuristics) | `Paranoid` |
| **Allowlist (never redacted)** | `127.0.0.1`, `0.0.0.0`, `::1`, `localhost`, `example.com/org/net` + custom user tokens/domains (`--allow`, `--allow-domain`) | All |

AshFade checks for wrapped credentials, including known token prefixes split across lines. Both OCR engines adjust very low contrast before recognition. Embedded OCR can retry uncertain words using a small enlarged crop.

---

## Privacy Model (Verify It's Offline)

AshFade processes screenshots locally. You can inspect its dependencies and check for open network sockets while it runs.

1. **Supply-chain CI gate**: [`deny.toml`](deny.toml) bans `reqwest`, `hyper`, `ureq`, `curl`, `isahc`, `surf`, `rustls`, `openssl`, `native-tls`, `tungstenite`, `quinn`, `axum`, `actix-web`, etc. across the entire workspace lockfile. Run `cargo deny check`.
2. **Dependency cooldown**: [`.cargo/config.toml`](.cargo/config.toml) enables Rust 1.100's `global-min-publish-age = "7 days"` to mitigate rapid supply-chain attacks.
3. **Zero runtime downloads**: Before building from source, run `cargo xtask fetch-models` to download the models and verify their pinned SHA-256 checksums. The compiler embeds both models via `include_bytes!`.
4. **Zero network sockets at runtime**:
   ```sh
   # macOS / Linux: confirm 0 open TCP/UDP sockets while running
   lsof -nP -i -a -p "$(pgrep ashfade-app)"
   # Linux syscall audit:
   strace -e trace=network ashfade in.png -o out.png
   ```
5. **Local processing and clean exports.** AshFade keeps screenshots in memory unless you save an image. Preferences and permanent exceptions are stored locally. OCR debug logs omit recognized words. Exported PNGs contain only the header, image data and end marker.

---

## How Irreversibility Works

Traditional screenshot blur and pixelation apply a filter directly over the original text pixels, leaving enough spatial signal for deconvolution and [Depix](https://github.com/spipm/Depix)-style dictionary attacks to recover secrets.

AshFade **never samples interior secret pixels** when rendering a redacted region:

1. Sample the outside border of each box, skipping pixels inside **every enabled box**, including manual and QR regions. Use a neutral color if no safe pixels are available.
2. Synthesize a replacement from the safe colors and pixel coordinates.
3. Apply cosmetic frosted blur, coarse mosaic cells, adaptive solid bar, or color-coded category label chips on top.
4. Encode a fresh metadata-free PNG.

[Property tests](crates/ashfade-core/src/redact.rs) change the pixels inside adjacent, overlapping and nested boxes and check that the output stays identical across all four styles. They also verify that pixels outside those boxes stay unchanged. **Review the preview before sharing.** A missed or disabled finding can still be visible.

---

## Benchmarks

Measured on Apple Silicon (`aarch64-apple-darwin`) with Rust 1.100.1 and the release profile. Timings vary with hardware, image size and text density.

### Detection and coverage

The [pixel coverage suite](crates/ashfade-ocr/tests/coverage.rs) checks 17 synthetic screenshots. A sensitive region passes only when redaction boxes cover every labeled pixel. Both engines left all 29 marked safe areas visible.

| OCR engine | Regions covered | Unmatched boxes | Warm p50 | Warm p95 |
|---|---:|---:|---:|---:|
| Apple Vision | 53/53 | 0 | **31.5 ms** | **134.0 ms** |
| Pure Rust `ocrs` | 53/53 | 0 | **125.8 ms** | **385.5 ms** |

The table reports the median of three runs for each percentile. Timings include OCR, the short-credential cross-check when triggered, detection, localization and QR scanning with the Balanced preset and 4 px padding. Each engine processed a blank image first. With 17 screenshots, p95 is the slowest image. Cold startup can take longer, especially on the first Apple Vision run.

Both engines also covered all five sensitive regions in a separate 4K terminal image and kept the database host visible. We exported the [sample](assets/demo/before.png) with both engines in all four styles. Both engines found zero remaining matches across the eight PNGs. Always inspect the preview before sharing a real screenshot.

### Component timings

The [Criterion benchmarks](crates/ashfade-core/benches/pipeline.rs) compare the [pre-optimization build](https://github.com/7Eshaan/AshFade/commit/c02385ba30f72509d81415658b9b9b668099ae73) with the code in v0.5.1 on the same Mac. Each measurement used 30 samples. The rendering tests use five boxes on a 1080p image. The QR test searches a textured 1080p background in both polarities.

| Operation | Before | v0.5.1 | Change in time |
|---|---:|---:|---:|
| Solid | 205.55 µs | **66.17 µs** | 68% less |
| Label | 260.36 µs | **121.34 µs** | 53% less |
| Blur | 444.23 µs | **337.93 µs** | 24% less |
| Pixelate | 29.65 µs | 29.58 µs | 0.2% less |
| QR scan | 17.80 ms | **9.94 ms** | 44% less |
| Balanced detection, 10 lines | 18.72 µs | 18.49 µs | 1.2% less |
| Paranoid detection, 10 lines | 19.75 µs | 19.53 µs | 1.1% less |
| PNG encoding, flat image | 501.96 µs | 502.14 µs | <0.1% longer |
| PNG encoding, textured image | 2.08 ms | 2.12 ms | 2% longer |

Small differences can vary between runs. These measurements isolate individual operations. OCR still accounts for most of the time spent scanning a screenshot.

### Binary size and idle behavior

The v0.5.1 release CLI measured **18.3 MiB** and the desktop app **24.4 MiB** (v0.6.0 adds ~0.9 MiB of embedded Geist fonts to the app), each with both OCR models embedded. With Auto-Watch off and no screenshot loaded, the macOS app sampled at 0.0% idle CPU with no open TCP or UDP sockets.

<details>
<summary>Reproduce the benchmarks</summary>

After fetching the models, run the coverage suite and component benchmarks separately.

```sh
cargo test --locked --release -p ashfade-ocr --test coverage -- --test-threads=1 --nocapture
cargo bench --locked -p ashfade-core --bench pipeline -- --sample-size 30 --warm-up-time 0.5 --measurement-time 1.5
```

</details>

---

## Architecture

```text
AshFade/
├─ crates/
│  ├─ ashfade-core/     # #![forbid(unsafe_code)], pure logic, zero I/O
│  │   ├─ ocr.rs        #   OcrBackend trait, BBox, Word (with char_boxes), TextLine
│  │   ├─ detect/       #   known, context, session, pii, identity, qr, checksums, regional/{india,us,eu}, entropy, custom, allowlist
│  │   ├─ locate.rs     #   DocumentIndex: sub-word / cross-word / multi-line span -> BBox
│  │   ├─ redact.rs     #   irreversible Blur / Pixelate / Solid / Label + clean PNG + proptest
│  │   └─ pipeline.rs   #   OcrBackend -> Detectors -> Allowlist -> Locator -> Redactor
│  ├─ ashfade-ocr/      # OcrsBackend (ocrs 0.14 + rten 0.28, embedded ONNX) + macOS AppleVisionBackend (direct CGImage)
│  ├─ ashfade-update/   # #![forbid(unsafe_code)], manual Ed25519 + SHA-256 updater via OS curl (0 net crates, 0 background traffic)
│  ├─ ashfade-cli/      # `ashfade` binary (redact, batch, --clipboard, --json, pipes, `ashfade check`, `ashfade update`, .ashfade.toml)
│  └─ ashfade-app/      # GPUI 0.3 desktop app (Geist UI & fonts, curved split slider, manual drag, review, tray, hotkey, capture)
├─ xtask/               # fetch-models (curl + sha2 verify, 0 net crates), verify-models, bench, bundle-macos, keygen, sign-release
├─ install.sh           # One-line macOS/Linux installer with SHA-256 verification
├─ install.ps1          # One-line Windows PowerShell installer with SHA-256 verification
├─ assets/demo/         # Synthetic before/after demo screenshots (clearly fake secrets only)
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
