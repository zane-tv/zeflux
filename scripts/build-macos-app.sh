#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:$PATH"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
DIST_DIR="$REPO_ROOT/dist"
APP_NAME="Zeflux"
BUNDLE_ID="com.zeflux.app"
CARGO_VERSION="$(grep -m1 '^version = ' "$REPO_ROOT/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/' || echo "0.3.0")"
RAW_VERSION="${VERSION:-$CARGO_VERSION}"
VERSION="${RAW_VERSION#v}"
TARGET_TRIPLE="${TARGET_TRIPLE:-${1:-}}"

if [[ -n "$TARGET_TRIPLE" ]]; then
  case "$TARGET_TRIPLE" in
    aarch64-apple-darwin) PKG_ARCH="macos-arm64" ;;
    x86_64-apple-darwin)  PKG_ARCH="macos-x86_64" ;;
    *)                    PKG_ARCH="$TARGET_TRIPLE" ;;
  esac
  TOOLS_TARGET="$TARGET_TRIPLE"
  BIN_PATH="$REPO_ROOT/target/${TARGET_TRIPLE}/release/zeflux"
  DMG_PATH="$DIST_DIR/${DMG_NAME:-${APP_NAME}-${VERSION}-${PKG_ARCH}.dmg}"
else
  ARCH="$(uname -m)"
  case "$ARCH" in
    arm64)  TOOLS_TARGET="aarch64-apple-darwin" ;;
    x86_64) TOOLS_TARGET="x86_64-apple-darwin" ;;
    *)      TOOLS_TARGET="${ARCH}-apple-darwin" ;;
  esac
  BIN_PATH="$REPO_ROOT/target/release/zeflux"
  DMG_PATH="$DIST_DIR/${DMG_NAME:-${APP_NAME}-${VERSION}-${ARCH}.dmg}"
fi

APP_BUNDLE="$DIST_DIR/${APP_NAME}.app"
ICON_SVG="$REPO_ROOT/assets/brand/zeflux-app-icon-dark.svg"
ICON_PNG_FALLBACK="$REPO_ROOT/assets/brand/icon-512.png"
WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/zeflux-pkg.XXXXXX")"
trap 'rm -rf "$WORK_DIR"' EXIT

cd "$REPO_ROOT"
if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  if [[ -n "$TARGET_TRIPLE" ]]; then
    echo "==> [1/6] Building optimized release binary (cargo build --release --locked --target $TARGET_TRIPLE -p zeflux-app)..."
    cargo build --release --locked --target "$TARGET_TRIPLE" -p zeflux-app
  else
    echo "==> [1/6] Building optimized release binary (cargo build --release -p zeflux-app)..."
    cargo build --release -p zeflux-app
  fi
else
  echo "==> [1/6] Using prebuilt release binary at $BIN_PATH..."
fi

if [[ ! -x "$BIN_PATH" ]]; then
  echo "ERROR: release binary not found at $BIN_PATH" >&2
  exit 1
fi

echo "==> [2/6] Rendering 1024x1024 transparent Retina icon PNG from SVG..."
ICON_1024="$WORK_DIR/Zeflux-1024.png"
if command -v rsvg-convert >/dev/null 2>&1; then
  rsvg-convert -w 1024 -h 1024 "$ICON_SVG" -o "$ICON_1024"
elif [[ "${CI:-}" == "true" && -f "$ICON_PNG_FALLBACK" ]]; then
  # Headless GitHub Actions macOS runners lack a WindowServer session for WKWebView snapshots;
  # upscale our lossless pre-rendered 512x512 RGBA transparent brand PNG cleanly instead.
  sips -z 1024 1024 "$ICON_PNG_FALLBACK" --out "$ICON_1024" >/dev/null
else
  # Native zero-dependency Apple WebKit SVG renderer preserving all <feDropShadow>,
  # <feGaussianBlur>, radial/linear gradients, and 100% transparent outer squircle alpha.
  swift - "$ICON_SVG" "$ICON_1024" <<'SWIFT'
import AppKit
import Foundation
import WebKit

final class SvgSnapshotter: NSObject, WKNavigationDelegate {
    let webView: WKWebView
    let outPath: String

    init(svgPath: String, outPath: String) throws {
        self.outPath = outPath
        let svgData = try String(contentsOfFile: svgPath, encoding: .utf8)
        let config = WKWebViewConfiguration()
        self.webView = WKWebView(frame: NSRect(x: 0, y: 0, width: 1024, height: 1024), configuration: config)
        super.init()
        self.webView.navigationDelegate = self
        self.webView.setValue(false, forKey: "drawsBackground")

        let html = """
        <!doctype html>
        <html>
        <head>
        <meta charset="utf-8">
        <style>
          html, body {
            margin: 0;
            padding: 0;
            width: 1024px;
            height: 1024px;
            background: transparent;
            overflow: hidden;
          }
          svg {
            display: block;
            width: 1024px;
            height: 1024px;
          }
        </style>
        </head>
        <body>\(svgData)</body>
        </html>
        """
        self.webView.loadHTMLString(html, baseURL: nil)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            let snapConfig = WKSnapshotConfiguration()
            snapConfig.rect = CGRect(x: 0, y: 0, width: 1024, height: 1024)
            snapConfig.snapshotWidth = 1024
            webView.takeSnapshot(with: snapConfig) { image, error in
                if let error = error {
                    fputs("ERROR: WKWebView snapshot failed: \(error)\n", stderr)
                    exit(1)
                }
                guard let image = image else {
                    fputs("ERROR: WKWebView returned nil image\n", stderr)
                    exit(1)
                }
                guard let rep = NSBitmapImageRep(
                    bitmapDataPlanes: nil,
                    pixelsWide: 1024,
                    pixelsHigh: 1024,
                    bitsPerSample: 8,
                    samplesPerPixel: 4,
                    hasAlpha: true,
                    isPlanar: false,
                    colorSpaceName: .deviceRGB,
                    bytesPerRow: 0,
                    bitsPerPixel: 0
                ) else {
                    fputs("ERROR: failed to allocate 1024x1024 RGBA bitmap\n", stderr)
                    exit(1)
                }
                rep.size = NSSize(width: 1024, height: 1024)
                NSGraphicsContext.saveGraphicsState()
                let ctx = NSGraphicsContext(bitmapImageRep: rep)
                NSGraphicsContext.current = ctx
                ctx?.imageInterpolation = .high
                NSColor.clear.set()
                NSRect(x: 0, y: 0, width: 1024, height: 1024).fill()
                image.draw(
                    in: NSRect(x: 0, y: 0, width: 1024, height: 1024),
                    from: .zero,
                    operation: .sourceOver,
                    fraction: 1.0
                )
                NSGraphicsContext.restoreGraphicsState()

                guard let png = rep.representation(using: .png, properties: [:]) else {
                    fputs("ERROR: PNG encoding failed\n", stderr)
                    exit(1)
                }
                do {
                    try png.write(to: URL(fileURLWithPath: self.outPath))
                    exit(0)
                } catch {
                    fputs("ERROR: failed writing PNG: \(error)\n", stderr)
                    exit(1)
                }
            }
        }
    }
}

let args = CommandLine.arguments
guard args.count >= 3 else {
    fputs("Usage: swift svg2png <in.svg> <out.png>\n", stderr)
    exit(2)
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let snapshotter = try SvgSnapshotter(svgPath: args[1], outPath: args[2])
withExtendedLifetime(snapshotter) {
    app.run()
}
SWIFT
fi

# Save a copy of the verified 1024x1024 preview PNG if ZEFLUX_ICON_PREVIEW_OUT is requested
if [[ -n "${ZEFLUX_ICON_PREVIEW_OUT:-}" ]]; then
  cp "$ICON_1024" "$ZEFLUX_ICON_PREVIEW_OUT"
fi

echo "==> [3/6] Compiling multi-resolution Apple Zeflux.icns..."
ICONSET_DIR="$WORK_DIR/Zeflux.iconset"
mkdir -p "$ICONSET_DIR"

make_icon() {
  local px="$1"
  local name="$2"
  sips -z "$px" "$px" "$ICON_1024" --out "$ICONSET_DIR/$name" >/dev/null
}

make_icon 16   "icon_16x16.png"
make_icon 32   "icon_16x16@2x.png"
make_icon 32   "icon_32x32.png"
make_icon 64   "icon_32x32@2x.png"
make_icon 128  "icon_128x128.png"
make_icon 256  "icon_128x128@2x.png"
make_icon 256  "icon_256x256.png"
make_icon 512  "icon_256x256@2x.png"
make_icon 512  "icon_512x512.png"
cp "$ICON_1024" "$ICONSET_DIR/icon_512x512@2x.png"

ICNS_PATH="$WORK_DIR/Zeflux.icns"
iconutil -c icns "$ICONSET_DIR" -o "$ICNS_PATH"

echo "==> [4/6] Assembling $APP_BUNDLE..."
mkdir -p "$DIST_DIR"
rm -rf "$APP_BUNDLE"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/$APP_NAME"
chmod +x "$APP_BUNDLE/Contents/MacOS/$APP_NAME"
cp "$ICNS_PATH" "$APP_BUNDLE/Contents/Resources/${APP_NAME}.icns"
printf 'APPL????' > "$APP_BUNDLE/Contents/PkgInfo"

if [[ "${BUNDLE_RUNTIME_TOOLS:-1}" != "0" ]]; then
  "$SCRIPT_DIR/fetch-runtime-tools.sh" "$TOOLS_TARGET" "$APP_BUNDLE/Contents/Resources/bin"
fi

cat > "$APP_BUNDLE/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleDisplayName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleIdentifier</key>
    <string>${BUNDLE_ID}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleExecutable</key>
    <string>${APP_NAME}</string>
    <key>CFBundleIconFile</key>
    <string>${APP_NAME}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.music</string>
    <key>NSMicrophoneUsageDescription</key>
    <string>Zeflux uses microphone input only when you enable live Mic FFT visualization.</string>
    <key>LSEnvironment</key>
    <dict>
        <key>PATH</key>
        <string>/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin</string>
    </dict>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Audio File</string>
            <key>CFBundleTypeRole</key>
            <string>Viewer</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>mp3</string>
                <string>flac</string>
                <string>wav</string>
                <string>m4a</string>
                <string>ogg</string>
                <string>opus</string>
            </array>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.audio</string>
                <string>public.mp3</string>
                <string>com.microsoft.waveform-audio</string>
                <string>public.mpeg-4-audio</string>
                <string>org.xiph.flac</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Video File</string>
            <key>CFBundleTypeRole</key>
            <string>Viewer</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>mp4</string>
                <string>mov</string>
                <string>mkv</string>
            </array>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.movie</string>
                <string>public.mpeg-4</string>
                <string>com.apple.quicktime-movie</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
EOF

echo "==> [5/6] Validating Info.plist & ad-hoc code signing $APP_BUNDLE..."
plutil -lint "$APP_BUNDLE/Contents/Info.plist"
if command -v xattr >/dev/null 2>&1; then
  xattr -cr "$APP_BUNDLE" 2>/dev/null || true
fi
if [[ -d "$APP_BUNDLE/Contents/Resources/bin" ]]; then
  # Sign all non-framework Mach-O dylibs/shared objects inside onedir _internal/ first
  if [[ -d "$APP_BUNDLE/Contents/Resources/bin/_internal" ]]; then
    while IFS= read -r -d '' bin_file; do
      if file -b "$bin_file" | grep -q "Mach-O"; then
        codesign --force --sign - "$bin_file"
      fi
    done < <(find "$APP_BUNDLE/Contents/Resources/bin/_internal" -path "*.framework" -prune -o -type f -print0)
    # Sign any embedded *.framework bundles (e.g. Python.framework) cleanly as Apple frameworks
    while IFS= read -r -d '' fw_dir; do
      codesign --force --sign - "$fw_dir"
    done < <(find "$APP_BUNDLE/Contents/Resources/bin/_internal" -maxdepth 2 -type d -name "*.framework" -print0)
  fi
  for tool in ffmpeg ffprobe yt-dlp; do
    if [[ -f "$APP_BUNDLE/Contents/Resources/bin/$tool" ]]; then
      codesign --force --sign - "$APP_BUNDLE/Contents/Resources/bin/$tool"
    fi
  done
fi
codesign --force --deep --sign - "$APP_BUNDLE"
codesign --verify --deep --strict "$APP_BUNDLE"

echo "==> [6/6] Building & verifying macOS drag-and-drop installer DMG ($DMG_PATH)..."
DMG_STAGE="$WORK_DIR/dmg-stage"
mkdir -p "$DMG_STAGE"
cp -RP "$APP_BUNDLE" "$DMG_STAGE/"
ln -s /Applications "$DMG_STAGE/Applications"

rm -f "$DMG_PATH"
DMG_CREATED=0
for attempt in 1 2 3; do
  if hdiutil create \
    -volname "$APP_NAME" \
    -srcfolder "$DMG_STAGE" \
    -ov \
    -format UDZO \
    -imagekey zlib-level=9 \
    "$DMG_PATH" >/dev/null; then
    DMG_CREATED=1
    break
  fi
  echo "    WARN: hdiutil create failed (attempt ${attempt}/3, likely Spotlight busy); retrying in 3s..." >&2
  rm -f "$DMG_PATH"
  sleep 3
done
if [[ "$DMG_CREATED" != "1" ]]; then
  echo "ERROR: hdiutil create failed after 3 attempts" >&2
  exit 1
fi
hdiutil verify "$DMG_PATH" >/dev/null

echo ""
echo "Build complete:"
du -sh "$APP_BUNDLE" "$DMG_PATH"
ls -lh "$APP_BUNDLE/Contents/MacOS/$APP_NAME" "$APP_BUNDLE/Contents/Resources/${APP_NAME}.icns" "$DMG_PATH"
shasum -a 256 "$DMG_PATH"
