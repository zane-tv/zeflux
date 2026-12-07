#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
DIST_DIR="$REPO_ROOT/dist"
APP_NAME="Zeflux"
BIN_NAME="zeflux"
RAW_VERSION="${VERSION:-0.2.0}"
VERSION="${RAW_VERSION#v}"
TARGET_TRIPLE="${TARGET_TRIPLE:-}"
ARCH_LABEL="${ARCH_LABEL:-x86_64}"
DEB_ARCH="${DEB_ARCH:-amd64}"

if [[ -n "$TARGET_TRIPLE" ]]; then
  BIN_PATH="$REPO_ROOT/target/${TARGET_TRIPLE}/release/${BIN_NAME}"
else
  BIN_PATH="$REPO_ROOT/target/release/${BIN_NAME}"
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/zeflux-linux-pkg.XXXXXX")"
trap 'rm -rf "$WORK_DIR"' EXIT

cd "$REPO_ROOT"
if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  if [[ -n "$TARGET_TRIPLE" ]]; then
    echo "==> [1/4] Building Linux release binary (target $TARGET_TRIPLE)..."
    cargo build --release --locked --target "$TARGET_TRIPLE" -p zeflux-app
  else
    echo "==> [1/4] Building Linux release binary..."
    cargo build --release --locked -p zeflux-app
  fi
else
  echo "==> [1/4] Using prebuilt Linux release binary at $BIN_PATH..."
fi

if [[ ! -x "$BIN_PATH" ]]; then
  echo "ERROR: release binary not found at $BIN_PATH" >&2
  exit 1
fi

mkdir -p "$DIST_DIR"

ICON_PNG="$REPO_ROOT/assets/brand/icon-512.png"
if [[ ! -f "$ICON_PNG" ]] && command -v rsvg-convert >/dev/null 2>&1; then
  ICON_PNG="$WORK_DIR/icon-512.png"
  rsvg-convert -w 512 -h 512 "$REPO_ROOT/assets/brand/zeflux-app-icon-dark.svg" -o "$ICON_PNG"
fi

DESKTOP_FILE="$WORK_DIR/zeflux.desktop"
cat > "$DESKTOP_FILE" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=Zeflux
GenericName=YouTube & Music Studio
Comment=Cinema & sound in pure motion — a whisper-quiet YouTube & Music Studio
Exec=/usr/bin/zeflux %U
Icon=zeflux
Terminal=false
Categories=AudioVideo;Audio;Music;Video;Player;
StartupWMClass=zeflux
MimeType=audio/mpeg;audio/flac;audio/wav;audio/mp4;audio/ogg;video/mp4;video/x-matroska;
EOF

echo "==> [2/4] Packaging tarball (${APP_NAME}-${VERSION}-linux-${ARCH_LABEL}.tar.gz)..."
TAR_DIR="$WORK_DIR/${APP_NAME}-${VERSION}-linux-${ARCH_LABEL}"
mkdir -p "$TAR_DIR"
cp "$BIN_PATH" "$TAR_DIR/$BIN_NAME"
chmod 0755 "$TAR_DIR/$BIN_NAME"
cp "$DESKTOP_FILE" "$TAR_DIR/zeflux.desktop"
if [[ -f "$ICON_PNG" ]]; then
  cp "$ICON_PNG" "$TAR_DIR/icon-512.png"
fi
cp "$REPO_ROOT/LICENSE" "$TAR_DIR/LICENSE"
cp "$REPO_ROOT/README.md" "$TAR_DIR/README.md"

cat > "$TAR_DIR/install.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

mkdir -p "$PREFIX/bin" "$PREFIX/share/applications" "$PREFIX/share/icons/hicolor/512x512/apps"
install -m 0755 "$SCRIPT_DIR/zeflux" "$PREFIX/bin/zeflux"
if [[ -f "$SCRIPT_DIR/icon-512.png" ]]; then
  install -m 0644 "$SCRIPT_DIR/icon-512.png" "$PREFIX/share/icons/hicolor/512x512/apps/zeflux.png"
fi
sed "s|Exec=/usr/bin/zeflux|Exec=$PREFIX/bin/zeflux|" "$SCRIPT_DIR/zeflux.desktop" \
  > "$PREFIX/share/applications/zeflux.desktop"

echo "Installed Zeflux into $PREFIX/bin/zeflux"
echo "Make sure ffmpeg and yt-dlp are installed (e.g. sudo apt install ffmpeg yt-dlp)."
EOF
chmod 0755 "$TAR_DIR/install.sh"

TAR_PATH="$DIST_DIR/${APP_NAME}-${VERSION}-linux-${ARCH_LABEL}.tar.gz"
rm -f "$TAR_PATH"
tar -C "$WORK_DIR" -czf "$TAR_PATH" "${APP_NAME}-${VERSION}-linux-${ARCH_LABEL}"

echo "==> [3/4] Packaging Debian installer (${APP_NAME}-${VERSION}-linux-${ARCH_LABEL}.deb)..."
DEB_PATH="$DIST_DIR/${APP_NAME}-${VERSION}-linux-${ARCH_LABEL}.deb"
if command -v dpkg-deb >/dev/null 2>&1; then
  DEB_ROOT="$WORK_DIR/deb-root"
  mkdir -p \
    "$DEB_ROOT/DEBIAN" \
    "$DEB_ROOT/usr/bin" \
    "$DEB_ROOT/usr/share/applications" \
    "$DEB_ROOT/usr/share/icons/hicolor/512x512/apps" \
    "$DEB_ROOT/usr/share/doc/zeflux"

  install -m 0755 "$BIN_PATH" "$DEB_ROOT/usr/bin/zeflux"
  install -m 0644 "$DESKTOP_FILE" "$DEB_ROOT/usr/share/applications/zeflux.desktop"
  if [[ -f "$ICON_PNG" ]]; then
    install -m 0644 "$ICON_PNG" "$DEB_ROOT/usr/share/icons/hicolor/512x512/apps/zeflux.png"
  fi
  install -m 0644 "$REPO_ROOT/LICENSE" "$DEB_ROOT/usr/share/doc/zeflux/copyright"

  INSTALLED_KB="$(du -sk "$DEB_ROOT/usr" | awk '{print $1}')"
  cat > "$DEB_ROOT/DEBIAN/control" <<EOF
Package: zeflux
Version: ${VERSION}
Section: sound
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: ${INSTALLED_KB}
Recommends: ffmpeg, yt-dlp
Maintainer: Zeflux Contributors <https://github.com/zane-tv/zeflux>
Homepage: https://github.com/zane-tv/zeflux
Description: Native YouTube & Music Studio with real-time DSP and GPU shaders
 Zeflux is a fluid, whisper-quiet native desktop instrument for YouTube and
 YouTube Music with 10-band parametric EQ, real-time visualizers, synchronized
 lyrics, and offline downloads.
EOF

  rm -f "$DEB_PATH"
  dpkg-deb --build --root-owner-group "$DEB_ROOT" "$DEB_PATH" >/dev/null
else
  echo "WARN: dpkg-deb not found; skipped .deb build." >&2
fi

echo "==> [4/4] Package summary:"
ls -lh "$TAR_PATH" ${DEB_PATH:+"$DEB_PATH"} 2>/dev/null || ls -lh "$TAR_PATH"
if command -v sha256sum >/dev/null 2>&1; then
  sha256sum "$TAR_PATH" $( [[ -f "$DEB_PATH" ]] && echo "$DEB_PATH" )
elif command -v shasum >/dev/null 2>&1; then
  shasum -a 256 "$TAR_PATH" $( [[ -f "$DEB_PATH" ]] && echo "$DEB_PATH" )
fi
