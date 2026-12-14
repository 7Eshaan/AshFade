# Kakusu (隠す) Launch Kit

Use this outline when publishing v0.1 / v0.2 to X, Hacker News, and r/rust.

---

## 1. X / Twitter Thread

### Tweet 1 (Hook + Hero Image)
**Attach:** `assets/demo/hero_before_after.png` (or a 10-second screen recording of `Cmd+V → boxes appear → B split slider → Enter → paste into Discord`)

> I got tired of accidentally leaking `.env` keys and IPs in screenshots — and even more tired of uploading screenshots to web blur tools.
>
> So I built **Kakusu (隠す)**: a 100% offline desktop app in Rust + GPUI that auto-detects secrets in screenshots, irreversibly destroys the pixels, and puts the clean PNG back on your clipboard.
>
> `Cmd+V → Enter → Paste.` ~250 ms. Zero network calls.
>
> Repo: https://github.com/7Eshaan/Kakusu

### Tweet 2 (Why plain blur isn't safe — the Depix angle)
> Plain Gaussian blur and small-cell pixelation can often be reversed (Depix / deconvolution attacks).
>
> Kakusu never blurs the secret pixels directly. It synthesizes the replacement box strictly from the **outside border ring** (0 interior pixels sampled), applies frosted blur/pixelation on top purely for aesthetics, and strips all PNG metadata.
>
> Verified with a `proptest` property test proving two arbitrary secrets rendered into the same box produce indistinguishable outputs (`max_channel_diff <= 1`).

### Tweet 3 (Provable offline privacy)
> "Offline" shouldn't be a marketing claim — it should be a CI check:
>
> - `cargo-deny` bans `reqwest`, `hyper`, `ureq`, `curl`, `rustls`, `openssl`, etc. from `Cargo.lock`
> - Pure-Rust `ocrs` + `rten` neural OCR models are embedded at build time (SHA-256 pinned, zero runtime downloads)
> - Rust 1.100 `min-publish-age` 7-day dependency cooldown enabled
> - Verified with `lsof`: 0 open network sockets

### Tweet 4 (Bonus viral features + CTA)
> Also ships with:
> - **Try it in your browser (zero install, 100% WASM)**: https://7eshaan.github.io/Kakusu/ (disconnect Wi-Fi after models load — 0 uploads!)
> - **Auto-Watch mode**: screenshot like normal, Kakusu cleans your clipboard automatically and flashes ✓ in the tray
> - **QR code detection**: catches 2FA TOTP & Wi-Fi QR codes and destroys them irreversibly
> - **Before/After split slider** (`B`) + **Label chips** (`API KEY`, `SECRET`, `EMAIL`, `IP / NET`, `QR CODE`)
> - **`kakusu check docs/`**: lint your repo's screenshots in CI / pre-commit and fail non-zero if any secret leaked
>
> MIT / Apache-2.0. Built on Rust 2024 + Zed's new standalone GPUI 0.3.
> https://github.com/7Eshaan/Kakusu

---

## 2. Show HN

**Title options:**
- `Show HN: Kakusu – Offline Rust + GPUI desktop app that irreversibly redacts secrets in screenshots`
- `Show HN: Kakusu (隠す) – Auto-redact API keys & PII from screenshots offline, in 250ms`

**Top comment (author intro):**
> Hi HN! I built Kakusu (隠す, "to hide") because sharing terminal or dashboard screenshots in Slack/Discord/GitHub issues is still way too risky — and uploading sensitive screenshots to cloud redaction tools defeats the point.
>
> **Core loop:** `Cmd/Ctrl+V` → pure-Rust local OCR (`ocrs` + `rten`, models embedded in the binary) + layered detectors (AWS/GitHub/Stripe/OpenAI/Anthropic/JWT/PEM, `.env`/YAML/JSON value-only context rules, Luhn cards, mod-97 IBANs, Verhoeff Aadhaar, Paranoid entropy fallback) → `Enter` → irreversibly redacted, metadata-stripped PNG back on your clipboard.
>
> **Two engineering details I'm proud of:**
> 1. **Irreversibility against Depix/deconvolution:** Instead of blurring original glyph pixels, Kakusu synthesizes the box purely from surrounding outside border pixels and applies blur/mosaic/label chips purely for aesthetics. A `proptest` suite renders pairs of distinct secrets into the same box and asserts the outputs are indistinguishable across all four styles.
> 2. **Offline by construction:** `deny.toml` bans all HTTP/TLS/WebSocket crates in CI, models are fetched at build time with pinned SHA-256 digests and embedded via `include_bytes!`, and Cargo's Rust 1.100 `min-publish-age` cooldown is enabled.
>
> There's also a CLI (`kakusu in.png -o out.png`, stdin/stdout pipes, and `kakusu check docs/` to fail CI if any committed screenshot contains a secret).
>
> Happy to answer questions about GPUI 0.3, `ocrs` recall tricks on dark monospace terminals (luminance inversion + connector-aware word rejoining), or the redaction math!

---

## 3. r/rust

**Title:**
> Kakusu (隠す): A 100% offline screenshot secret redactor built with Rust 2024, standalone GPUI 0.3, and pure-Rust ocrs/rten

**Body highlights:**
- Clean 6-crate workspace (`kakusu-core` with `#![forbid(unsafe_code)]`, `kakusu-ocr`, `kakusu-cli`, `kakusu-app`, `kakusu-wasm`, `xtask`) — exact same pure-Rust engine compiles to native GPUI, CLI, and `wasm32-unknown-unknown`!
- Real lessons from adopting standalone `gpui 0.3.0` + `gpui_platform` (BGRA `RenderImage`, `runtime_shaders` for Xcode-less macOS dev builds, `arboard` fallback for Linux image clipboard writes & macOS dual-type pasteboards, pure-Rust `ksni` tray icon on Linux)
- Real lessons from `ocrs 0.14` + `rten 0.28` on dark monospace terminal screenshots (dark-mode inversion, adaptive upscaling, connector-aware word rejoining, exact per-character bounding boxes)
- Criterion benchmarks + `proptest` irreversibility proof + `cargo-deny` zero-network-crates CI gate
