#!/usr/bin/env bash
set -euo pipefail

# Fetch and cache verified official static runtime media tools (ffmpeg + ffprobe by default;
# optional onedir yt-dlp via INCLUDE_YTDLP=1) for bundling into Zeflux macOS and Linux packages.
#
# Usage:
#   ./scripts/fetch-runtime-tools.sh <target-triple> <output-bin-dir>
#   INCLUDE_YTDLP=1 ./scripts/fetch-runtime-tools.sh <target-triple> <output-bin-dir>
#
# Supported targets:
#   - aarch64-apple-darwin
#   - x86_64-apple-darwin
#   - x86_64-unknown-linux-gnu

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

FFMPEG_STATIC_TAG="b6.1.1"
FFMPEG_BASE_URL="https://github.com/eugeneware/ffmpeg-static/releases/download/${FFMPEG_STATIC_TAG}"
YTDLP_BASE_URL="https://github.com/yt-dlp/yt-dlp/releases/latest/download"
INCLUDE_YTDLP="${INCLUDE_YTDLP:-0}"
MIN_FFMPEG_BYTES=1048576
MIN_YTDLP_BIN_BYTES=65536

default_target_triple() {
  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  case "${os}:${arch}" in
    Darwin:arm64)  echo "aarch64-apple-darwin" ;;
    Darwin:x86_64) echo "x86_64-apple-darwin" ;;
    Linux:x86_64)  echo "x86_64-unknown-linux-gnu" ;;
    *)
      echo "ERROR: unsupported host platform ${os}/${arch}; pass <target-triple> explicitly" >&2
      exit 1
      ;;
  esac
}

TARGET_TRIPLE="${1:-$(default_target_triple)}"
OUT_DIR="${2:-}"
if [[ -z "$OUT_DIR" ]]; then
  echo "Usage: $0 <target-triple> <output-bin-dir>" >&2
  exit 2
fi

case "$TARGET_TRIPLE" in
  aarch64-apple-darwin)
    FFMPEG_SUFFIX="darwin-arm64"
    YTDLP_ZIP_ASSET="yt-dlp_macos.zip"
    YTDLP_BIN_NAME="yt-dlp_macos"
    ;;
  x86_64-apple-darwin)
    FFMPEG_SUFFIX="darwin-x64"
    YTDLP_ZIP_ASSET="yt-dlp_macos.zip"
    YTDLP_BIN_NAME="yt-dlp_macos"
    ;;
  x86_64-unknown-linux-gnu)
    FFMPEG_SUFFIX="linux-x64"
    YTDLP_ZIP_ASSET="yt-dlp_linux.zip"
    YTDLP_BIN_NAME="yt-dlp_linux"
    ;;
  *)
    echo "ERROR: unsupported target triple '$TARGET_TRIPLE' for Unix runtime tool fetcher" >&2
    exit 1
    ;;
esac

CACHE_ROOT="${ZEFLUX_TOOLS_CACHE_DIR:-$REPO_ROOT/.cache/runtime-tools}"
CACHE_DIR="$CACHE_ROOT/$TARGET_TRIPLE"
mkdir -p "$CACHE_DIR" "$OUT_DIR"

file_size_bytes() {
  wc -c < "$1" | tr -d '[:space:]'
}

download_file() {
  local url="$1"
  local dest="$2"
  local tmp="${dest}.tmp.$$"
  rm -f "$tmp"
  curl \
    --fail \
    --location \
    --retry 4 \
    --retry-delay 2 \
    --connect-timeout 20 \
    --silent \
    --show-error \
    -o "$tmp" \
    "$url"
  mv -f "$tmp" "$dest"
}

ensure_cached_gz_binary() {
  local name="$1"
  local url="$2"
  local cached="$CACHE_DIR/$name"

  if [[ -f "$cached" ]]; then
    local sz
    sz="$(file_size_bytes "$cached")"
    if (( sz >= MIN_FFMPEG_BYTES )); then
      chmod 0755 "$cached"
      return 0
    fi
    rm -f "$cached"
  fi

  echo "    Fetching ${name} (${FFMPEG_SUFFIX}, ffmpeg-static ${FFMPEG_STATIC_TAG})..."
  local gz_tmp="${cached}.gz.tmp.$$"
  local bin_tmp="${cached}.tmp.$$"
  rm -f "$gz_tmp" "$bin_tmp"
  download_file "$url" "$gz_tmp"
  gzip -dc "$gz_tmp" > "$bin_tmp"
  rm -f "$gz_tmp"

  local sz
  sz="$(file_size_bytes "$bin_tmp")"
  if (( sz < MIN_FFMPEG_BYTES )); then
    rm -f "$bin_tmp"
    echo "ERROR: downloaded ${name} is unexpectedly small (${sz} bytes < ${MIN_FFMPEG_BYTES})" >&2
    exit 1
  fi

  chmod 0755 "$bin_tmp"
  mv -f "$bin_tmp" "$cached"
}

ensure_cached_ytdlp_onedir() {
  local url="$1"
  local onedir="$CACHE_DIR/yt-dlp-onedir"

  if [[ -f "$onedir/$YTDLP_BIN_NAME" && -d "$onedir/_internal" ]]; then
    local sz
    sz="$(file_size_bytes "$onedir/$YTDLP_BIN_NAME")"
    if (( sz >= MIN_YTDLP_BIN_BYTES )); then
      chmod 0755 "$onedir/$YTDLP_BIN_NAME"
      return 0
    fi
  fi

  echo "    Fetching yt-dlp onedir (${YTDLP_ZIP_ASSET}, fast ~0.3s boot)..."
  local zip_tmp="$CACHE_DIR/${YTDLP_ZIP_ASSET}.tmp.$$"
  local extract_tmp="$CACHE_DIR/yt-dlp-onedir.tmp.$$"
  rm -rf "$zip_tmp" "$extract_tmp"
  mkdir -p "$extract_tmp"

  download_file "$url" "$zip_tmp"
  if command -v unzip >/dev/null 2>&1; then
    unzip -q -o "$zip_tmp" -d "$extract_tmp"
  elif command -v python3 >/dev/null 2>&1; then
    python3 -m zipfile -e "$zip_tmp" "$extract_tmp"
  else
    rm -rf "$zip_tmp" "$extract_tmp"
    echo "ERROR: neither unzip nor python3 found to extract ${YTDLP_ZIP_ASSET}" >&2
    exit 1
  fi
  rm -f "$zip_tmp"

  if [[ ! -f "$extract_tmp/$YTDLP_BIN_NAME" || ! -d "$extract_tmp/_internal" ]]; then
    rm -rf "$extract_tmp"
    echo "ERROR: extracted ${YTDLP_ZIP_ASSET} missing ${YTDLP_BIN_NAME} or _internal/" >&2
    exit 1
  fi

  local sz
  sz="$(file_size_bytes "$extract_tmp/$YTDLP_BIN_NAME")"
  if (( sz < MIN_YTDLP_BIN_BYTES )); then
    rm -rf "$extract_tmp"
    echo "ERROR: extracted ${YTDLP_BIN_NAME} is unexpectedly small (${sz} bytes < ${MIN_YTDLP_BIN_BYTES})" >&2
    exit 1
  fi

  chmod 0755 "$extract_tmp/$YTDLP_BIN_NAME"
  # Upstream yt-dlp_macos.zip flattens symlinks inside _internal/Python.framework/, duplicating
  # the 14.6 MiB Python Mach-O binary 3x and causing Apple codesign "bundle format is ambiguous".
  # Restore canonical Apple framework symlinks cleanly (saves ~44 MiB & passes strict codesign!).
  if [[ -d "$extract_tmp/_internal/Python.framework/Versions" ]]; then
    local py_ver
    py_ver="$(find "$extract_tmp/_internal/Python.framework/Versions" -mindepth 1 -maxdepth 1 -type d ! -name Current -exec basename {} \; | head -n 1)"
    if [[ -n "$py_ver" && -f "$extract_tmp/_internal/Python.framework/Versions/$py_ver/Python" ]]; then
      rm -rf \
        "$extract_tmp/_internal/Python.framework/Versions/Current" \
        "$extract_tmp/_internal/Python.framework/Python" \
        "$extract_tmp/_internal/Python.framework/Resources"
      ln -s "$py_ver" "$extract_tmp/_internal/Python.framework/Versions/Current"
      ln -s "Versions/Current/Python" "$extract_tmp/_internal/Python.framework/Python"
      ln -s "Versions/Current/Resources" "$extract_tmp/_internal/Python.framework/Resources"
      if [[ -f "$extract_tmp/_internal/Python" ]]; then
        rm -f "$extract_tmp/_internal/Python"
        ln -s "Python.framework/Versions/Current/Python" "$extract_tmp/_internal/Python"
      fi
    fi
  fi
  rm -rf "$onedir"
  mv -f "$extract_tmp" "$onedir"
}

ensure_cached_license() {
  local url="$1"
  local cached="$CACHE_DIR/FFMPEG-LICENSE.txt"

  if [[ -s "$cached" ]]; then
    return 0
  fi

  echo "    Fetching FFMPEG-LICENSE.txt (${FFMPEG_SUFFIX})..."
  download_file "$url" "$cached"
  if [[ ! -s "$cached" ]]; then
    rm -f "$cached"
    echo "ERROR: downloaded FFMPEG-LICENSE.txt is empty" >&2
    exit 1
  fi
}

echo "==> Staging bundled runtime media tools for ${TARGET_TRIPLE} into ${OUT_DIR} (INCLUDE_YTDLP=${INCLUDE_YTDLP})..."
ensure_cached_gz_binary "ffmpeg" "${FFMPEG_BASE_URL}/ffmpeg-${FFMPEG_SUFFIX}.gz"
ensure_cached_gz_binary "ffprobe" "${FFMPEG_BASE_URL}/ffprobe-${FFMPEG_SUFFIX}.gz"
ensure_cached_license "${FFMPEG_BASE_URL}/${FFMPEG_SUFFIX}.LICENSE"
if [[ "$INCLUDE_YTDLP" == "1" ]]; then
  ensure_cached_ytdlp_onedir "${YTDLP_BASE_URL}/${YTDLP_ZIP_ASSET}"
fi

for tool in ffmpeg ffprobe; do
  cp -f "$CACHE_DIR/$tool" "$OUT_DIR/$tool"
  chmod 0755 "$OUT_DIR/$tool"
  sz="$(file_size_bytes "$OUT_DIR/$tool")"
  if (( sz < MIN_FFMPEG_BYTES )); then
    echo "ERROR: staged ${tool} is unexpectedly small (${sz} bytes)" >&2
    exit 1
  fi
done

if [[ "$INCLUDE_YTDLP" == "1" ]]; then
  # Optional fast-boot onedir yt-dlp + _internal/ (preserving symlinks via cp -RP)
  cp -f "$CACHE_DIR/yt-dlp-onedir/$YTDLP_BIN_NAME" "$OUT_DIR/yt-dlp"
  chmod 0755 "$OUT_DIR/yt-dlp"
  rm -rf "$OUT_DIR/_internal"
  cp -RP "$CACHE_DIR/yt-dlp-onedir/_internal" "$OUT_DIR/_internal"

  if [[ ! -x "$OUT_DIR/yt-dlp" || ! -d "$OUT_DIR/_internal" ]]; then
    echo "ERROR: staged yt-dlp onedir incomplete in ${OUT_DIR}" >&2
    exit 1
  fi
else
  # Zero-Python default: ensure no stale yt-dlp or Python _internal runtime lingers in OUT_DIR
  rm -rf "$OUT_DIR/yt-dlp" "$OUT_DIR/_internal"
fi

cp -f "$CACHE_DIR/FFMPEG-LICENSE.txt" "$OUT_DIR/FFMPEG-LICENSE.txt"
chmod 0644 "$OUT_DIR/FFMPEG-LICENSE.txt"

if command -v xattr >/dev/null 2>&1; then
  xattr -cr "$OUT_DIR" 2>/dev/null || true
fi

if [[ "$INCLUDE_YTDLP" == "1" ]]; then
  ls -lh "$OUT_DIR/ffmpeg" "$OUT_DIR/ffprobe" "$OUT_DIR/yt-dlp" "$OUT_DIR/FFMPEG-LICENSE.txt"
  du -sh "$OUT_DIR/_internal"
else
  ls -lh "$OUT_DIR/ffmpeg" "$OUT_DIR/ffprobe" "$OUT_DIR/FFMPEG-LICENSE.txt"
fi
