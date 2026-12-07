# Contributing to Zeflux

Thank you for your interest in improving **Zeflux**! Contributions of bug fixes, performance improvements, cross-platform polish, and well-scoped features are always welcome.

## Prerequisites

- **Rust `1.89+`** (`rustup`)
- **Runtime media tools:** `ffmpeg` and `yt-dlp`

### macOS
```bash
xcode-select --install
brew install ffmpeg yt-dlp
```

### Linux (Ubuntu / Debian)
```bash
sudo apt-get update
sudo apt-get install -y --no-install-recommends \
  build-essential pkg-config cmake \
  libasound2-dev libvulkan-dev libssl-dev \
  libfontconfig1-dev libfreetype-dev \
  libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libx11-dev libx11-xcb-dev \
  libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcb-render0-dev \
  ffmpeg yt-dlp
```

### Windows
- Visual Studio Build Tools (C++ Desktop / MSVC toolchain)
- Install runtime media tools:
```powershell
winget install Gyan.FFmpeg yt-dlp.yt-dlp
```

## Development Workflow

```bash
# Run in release mode
cargo run --release -p zeflux-app

# Run the full test suite silently (0 speaker audio)
ZEFLUX_MUTE=1 cargo test --workspace --locked

# Lint with strict warnings-as-errors
cargo clippy --workspace --all-targets --locked -- -D warnings

# Run local hardware DSP, FFT, SQLite WAL & shader benchmarks
cargo run --release -p zeflux-app -- --bench
```

## Engineering Guidelines

- **Zero Non-Test Panics:** Do not introduce `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, `unimplemented!()`, or `dbg!()` in production code paths (`crates/*/src/**` outside `#[cfg(test)]`).
- **Real-Time Audio Discipline:** Never allocate, lock mutexes, or perform I/O inside the `cpal` / `RtRenderKernel` audio callback.
- **Privacy & Security:** Never log session cookies, `SAPISID`, OAuth tokens, `Authorization` headers, or hardcoded personal paths. Respect Incognito mode on every network read and mutation.
- **Cross-Platform Hygiene:** Gate OS-specific APIs cleanly behind `#[cfg(target_os = "macos")]`, `#[cfg(unix)]`, or `#[cfg(windows)]` so CI stays green across macOS, Linux, and Windows.
- **Silent Tests:** Keep unit and integration tests 100% silent under `ZEFLUX_MUTE=1` and independent of live network access by default (mark live network E2E tests `#[ignore]`).

## Submitting a Pull Request

1. Fork the repository and create a focused branch from `main`.
2. Ensure `cargo clippy --workspace --all-targets -- -D warnings` and `ZEFLUX_MUTE=1 cargo test --workspace` pass cleanly.
3. Keep commits clear and concise (Conventional Commits such as `feat:`, `fix:`, `perf:`, `docs:`).
4. Open a PR using the repository's pull request template.
