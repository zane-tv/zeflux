#!/usr/bin/env bash
set -euo pipefail

# Fetch and cache verified official static runtime media tools (ffmpeg, ffprobe, yt-dlp)
# for bundling into Zeflux macOS and Linux release packages.
#
# Usage:
#   ./scripts/fetch-runtime-tools.sh <target-triple> <output-bin-dir>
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
MIN_BINARY_BYTES=1048576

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
    YTDLP_ASSET="yt-dlp_macos"
    ;;
  x86_64-apple-darwin)
    FFMPEG_SUFFIX="darwin-x64"
    YTDLP_ASSET="yt-dlp_macos"
    ;;
  x86_64-unknown-linux-gnu)
    FFMPEG_SUFFIX="linux-x64"
    YTDLP_ASSET="yt-dlp_linux"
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
    if (( sz >= MIN_BINARY_BYTES )); then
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
  if (( sz < MIN_BINARY_BYTES )); then
    rm -f "$bin_tmp"
    echo "ERROR: downloaded ${name} is unexpectedly small (${sz} bytes < ${MIN_BINARY_BYTES})" >&2
    exit 1
  fi

  chmod 0755 "$bin_tmp"
  mv -f "$bin_tmp" "$cached"
}

ensure_cached_raw_binary() {
  local name="$1"
  local url="$2"
  local cached="$CACHE_DIR/$name"

  if [[ -f "$cached" ]]; then
    local sz
    sz="$(file_size_bytes "$cached")"
    if (( sz >= MIN_BINARY_BYTES )); then
      chmod 0755 "$cached"
      return 0
    fi
    rm -f "$cached"
  fi

  echo "    Fetching ${name} (${YTDLP_ASSET}, yt-dlp latest)..."
  local bin_tmp="${cached}.tmp.$$"
  download_file "$url" "$bin_tmp"

  local sz
  sz="$(file_size_bytes "$bin_tmp")"
  if (( sz < MIN_BINARY_BYTES )); then
    rm -f "$bin_tmp"
    echo "ERROR: downloaded ${name} is unexpectedly small (${sz} bytes < ${MIN_BINARY_BYTES})" >&2
    exit 1
  fi

  chmod 0755 "$bin_tmp"
  mv -f "$bin_tmp" "$cached"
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

echo "==> Staging bundled runtime media tools for ${TARGET_TRIPLE} into ${OUT_DIR}..."
ensure_cached_gz_binary "ffmpeg" "${FFMPEG_BASE_URL}/ffmpeg-${FFMPEG_SUFFIX}.gz"
ensure_cached_gz_binary "ffprobe" "${FFMPEG_BASE_URL}/ffprobe-${FFMPEG_SUFFIX}.gz"
ensure_cached_raw_binary "yt-dlp" "${YTDLP_BASE_URL}/${YTDLP_ASSET}"
ensure_cached_license "${FFMPEG_BASE_URL}/${FFMPEG_SUFFIX}.LICENSE"

for tool in ffmpeg ffprobe yt-dlp; do
  cp -f "$CACHE_DIR/$tool" "$OUT_DIR/$tool"
  chmod 0755 "$OUT_DIR/$tool"
  if command -v xattr >/dev/null 2>&1; then
    xattr -d com.apple.quarantine "$OUT_DIR/$tool" 2>/dev/null || true
  fi
  sz="$(file_size_bytes "$OUT_DIR/$tool")"
  if (( sz < MIN_BINARY_BYTES )); then
    echo "ERROR: staged ${tool} is unexpectedly small (${sz} bytes)" >&2
    exit 1
  fi
done

cp -f "$CACHE_DIR/FFMPEG-LICENSE.txt" "$OUT_DIR/FFMPEG-LICENSE.txt"
chmod 0644 "$OUT_DIR/FFMPEG-LICENSE.txt"

ls -lh "$OUT_DIR/ffmpeg" "$OUT_DIR/ffprobe" "$OUT_DIR/yt-dlp" "$OUT_DIR/FFMPEG-LICENSE.txt"
