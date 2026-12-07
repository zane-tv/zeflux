## Summary

<!-- Briefly describe what this PR changes and why. -->

## Type of Change

- [ ] Bug fix
- [ ] Feature / UX enhancement
- [ ] Performance / DSP / GPU optimization
- [ ] Cross-platform / CI / Packaging
- [ ] Documentation

## Checklist

- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings` passes with 0 warnings
- [ ] `ZEFLUX_MUTE=1 cargo test --workspace --locked` passes silently (0 failures)
- [ ] No non-test `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, `unimplemented!()`, or `dbg!()` introduced
- [ ] No hardcoded personal paths, cookies, tokens, or secrets in code or test fixtures
- [ ] Platform-specific APIs are properly gated (`#[cfg(target_os = "macos")]` / `#[cfg(unix)]` / `#[cfg(windows)]`)
- [ ] Screenshots attached (for UI / visual changes)
