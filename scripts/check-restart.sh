#!/usr/bin/env bash
set -euo pipefail
launcher="$(realpath "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/old/usr/bin"
cp "$launcher" "$work/old/AppRun"
chmod +x "$work/old/AppRun"
cat > "$work/old/usr/bin/codespace" <<'SH'
#!/bin/sh
[ "$CODESPACE_RESTART_SUPPORTED" = 1 ] || exit 2
exit 75
SH
cat > "$work/CodeSpace.AppImage" <<'SH'
#!/bin/sh
[ -z "${APPDIR+x}" ] && [ -z "${APPIMAGE+x}" ] && [ -z "${CODESPACE_RESTART_SUPPORTED+x}" ] || exit 2
[ "$PATH" = "$TEST_ORIGINAL_PATH" ] || exit 3
[ "$LD_LIBRARY_PATH" = "$TEST_ORIGINAL_LD" ] || exit 4
printf 'New AppImage launched\n'
SH
chmod +x "$work/old/usr/bin/codespace" "$work/CodeSpace.AppImage"
TEST_ORIGINAL_PATH="$PATH" TEST_ORIGINAL_LD="/test/original" LD_LIBRARY_PATH="/test/original" APPDIR="$work/old" APPIMAGE="$work/CodeSpace.AppImage" "$work/old/AppRun" | grep -Fx 'New AppImage launched'
