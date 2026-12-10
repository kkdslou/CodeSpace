#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
VERSION="$(sed -n 's/^version = "\([0-9][0-9.]*\)"$/\1/p' Cargo.toml | head -n 1)"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Invalid Cargo package version" >&2; exit 1; }
OUT="$ROOT/CodeSpace-$VERSION-x86_64.AppImage"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
APPDIR="$WORK/CodeSpace.AppDir"
download() {
  curl --fail --location --retry 3 --silent --show-error "$1" -o "$2"
  printf '%s  %s\n' "$3" "$2" | sha256sum -c -
}
download https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage "$WORK/linuxdeploy" 36afdc02a991409fc418c110ecc23b1d0e89b792b437551d64a165c585efb0a1
download https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage "$WORK/appimagetool" e8c1169c4af66c3184d7ee110713d4be04befe671fa358e2c1591ee840553b03
download https://github.com/openai/codex/releases/download/rust-v0.175.0/codex-package-x86_64-unknown-linux-musl.tar.gz "$WORK/codex.tar.gz" b9ee41b79c26c8317001828fc6dd4ea30b38c8b191ec53ae8d56bf3148672281
chmod +x "$WORK/linuxdeploy" "$WORK/appimagetool"
mkdir "$WORK/ld" "$WORK/ai"
(cd "$WORK/ld"; "$WORK/linuxdeploy" --appimage-extract >/dev/null)
(cd "$WORK/ai"; "$WORK/appimagetool" --appimage-extract >/dev/null)
ARCH=x86_64 "$WORK/ld/squashfs-root/AppRun" --appdir "$APPDIR" --executable "$ROOT/target/release/codespace" --desktop-file "$ROOT/assets/codespace.desktop" --icon-file "$ROOT/assets/codespace.svg"
# Keep the upstream engine's directory layout, including sandbox helpers.
ENGINE="$APPDIR/usr/lib/codespace/codex"
mkdir -p "$ENGINE" "$APPDIR/usr/share/licenses/codex" "$APPDIR/usr/share/licenses/codespace"
tar -xzf "$WORK/codex.tar.gz" -C "$ENGINE"
test -x "$ENGINE/bin/codex"
"$ENGINE/bin/codex" --version | grep -F '0.175.0'
curl -fsSL --retry 3 https://raw.githubusercontent.com/openai/codex/rust-v0.175.0/LICENSE -o "$APPDIR/usr/share/licenses/codex/LICENSE"
curl -fsSL --retry 3 https://raw.githubusercontent.com/openai/codex/rust-v0.175.0/NOTICE -o "$APPDIR/usr/share/licenses/codex/NOTICE"
cp LICENSE "$APPDIR/usr/share/licenses/codespace/LICENSE"
# Set engine path only for this process, not the user's system.
rm -f "$APPDIR/AppRun"
cp "$ROOT/scripts/AppRun" "$APPDIR/AppRun"
chmod +x "$APPDIR/AppRun"
ARCH=x86_64 "$WORK/ai/squashfs-root/AppRun" "$APPDIR" "$OUT"
chmod +x "$OUT"
# Verify the actual generated image, not just the staging directory.
mkdir "$WORK/check"
(cd "$WORK/check"; "$OUT" --appimage-extract >/dev/null)
EXTRACTED="$WORK/check/squashfs-root"
test -x "$EXTRACTED/AppRun"
test -x "$EXTRACTED/usr/bin/codespace"
"$EXTRACTED/AppRun" --version | grep -Fx "CodeSpace $VERSION"
bash "$ROOT/scripts/check-restart.sh" "$EXTRACTED/AppRun"
test -f "$EXTRACTED/codespace.desktop"
test -f "$EXTRACTED/usr/share/licenses/codex/LICENSE"
"$EXTRACTED/usr/lib/codespace/codex/bin/codex" --version | grep -F '0.175.0'
python3 "$ROOT/scripts/check-engine.py" "$EXTRACTED/usr/lib/codespace/codex/bin/codex"
sha256sum "$(basename "$OUT")" > "$(basename "$OUT").sha256"
