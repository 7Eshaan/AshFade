#!/bin/sh
# Exercise the real installer without accessing a network or the user's home.
set -eu
sandbox="$(mktemp -d)"
trap 'rm -rf "$sandbox"' EXIT
export HOME="$sandbox/home" XDG_DATA_HOME="$sandbox/data"
export ASHFADE_VERSION=v0.0.0-test ASHFADE_INSTALL_DIR="$sandbox/test bin"
export RELEASE="$sandbox/release" PATH="$sandbox/shims:$PATH"
stage="ashfade-$ASHFADE_VERSION-x86_64-unknown-linux-gnu"
mkdir -p "$sandbox/shims" "$RELEASE/$stage"
cat > "$sandbox/shims/uname" <<'EOF'
#!/bin/sh
case "$1" in
    -s) echo Linux ;;
    -m) echo x86_64 ;;
    *) exit 1 ;;
esac
EOF
cat > "$sandbox/shims/curl" <<'EOF'
#!/bin/sh
set -eu
test "$3" = -o
cp "$RELEASE/${2##*/}" "$4"
EOF
chmod +x "$sandbox/shims/"*
echo cli > "$RELEASE/$stage/ashfade"
echo desktop > "$RELEASE/$stage/ashfade-app"
tar -C "$RELEASE" -czf "$RELEASE/$stage.tar.gz" "$stage"
(cd "$RELEASE" && shasum -a 256 "$stage.tar.gz" > SHA256SUMS.txt)
sh install.sh
test -x "$ASHFADE_INSTALL_DIR/ashfade"
test -x "$ASHFADE_INSTALL_DIR/ashfade-app"
grep -F "Exec=\"$ASHFADE_INSTALL_DIR/ashfade-app\"" "$XDG_DATA_HOME/applications/ashfade.desktop"
# A bad update must fail before touching the installed executables.
echo existing > "$ASHFADE_INSTALL_DIR/ashfade"
echo corrupt >> "$RELEASE/$stage.tar.gz"
if sh install.sh > "$sandbox/log" 2>&1; then exit 1; fi
grep -F "SHA-256 verification failed" "$sandbox/log"
grep -x existing "$ASHFADE_INSTALL_DIR/ashfade"
