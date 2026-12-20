#!/bin/sh
# From repo root on a Mac with an unlocked display, Metal and capture permission.
set -eu
cargo test --release --frozen -p kakusu-app --no-run
cargo test --release --frozen -p kakusu-live --no-run
cargo test --release --frozen -p kakusu-cli --test cli_e2e --no-run
work=$(mktemp -d target/live-smoke.XXXXXXXX)
trap 'if [ -n "${pid:-}" ]; then kill "$pid" 2>/dev/null || true; fi; rm -rf "$work"' EXIT
app="$work/KakusuMotion.app/Contents"
mkdir -p "$app/MacOS"
cat > "$app/Info.plist" <<PLIST
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>org.kakusu.SyntheticMotion</string>
<key>CFBundleExecutable</key><string>KakusuMotion</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
clang -framework AppKit -framework QuartzCore -fobjc-arc crates/kakusu-live/tests/animate.m -o "$app/MacOS/KakusuMotion"
"$app/MacOS/KakusuMotion" &
pid=$!
sleep 1
cargo test --release --frozen -p kakusu-live live_failure -- --ignored --nocapture
cargo test --release --frozen -p kakusu-cli --test cli_e2e shield_hardware -- --ignored --nocapture
cargo test --release --frozen -p kakusu-app live_smoke -- --ignored --nocapture
