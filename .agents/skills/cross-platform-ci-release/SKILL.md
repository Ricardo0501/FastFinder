---
name: cross-platform-ci-release
description: >-
  Guides cross-platform Rust/Tauri compilation guards, deterministic mock OS
  tests, GitHub Actions 3-OS CI matrices, performance regression checks, and
  native installers (.msi, .dmg, .AppImage, .deb). Use when setting up CI/CD,
  cross-OS traits, or release packaging.
---

# Cross-Platform CI & Release Skill

## When to Activate
- Creating or modifying `.github/workflows/`, Tauri bundle configs, or `#[cfg(target_os = "...")]` platform abstractions.
- Adding cross-platform tests or preparing native installers for Windows, macOS, and Linux.

## 1. Platform Isolation Pattern
- Keep `ff-core`, `ff-index`, `ff-query`, `ff-search`, and `ff-preview` **100% platform-agnostic** (must compile and pass all tests on Windows, macOS, and Linux without conditional OS hacks).
- Isolate OS-specific APIs strictly inside `crates/ff-platform/src/{windows,macos,linux}.rs` behind a unified `VolumeScanner` and `VolumeWatcher` trait.
- Ship a deterministic `MockVolumeBackend` in `ff-platform` so index rebuilds, rename storms, permission errors, and bind-mount dedup logic can be tested on Windows CI/local dev even before running on macOS/Linux hardware.

## 2. 3-OS GitHub Actions Matrix
Configure CI with three runners:
- `windows-latest` (MSVC toolchain + WebView2)
- `macos-latest` (`universal-apple-darwin` or `aarch64`/`x86_64`)
- `ubuntu-latest` (install `libwebkit2gtk-4.1-dev`, `libappindicator3-dev`, `librsvg2-dev`, `patchelf` for Tauri v2)

Required CI gates per PR:
1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace`
4. Frontend `npm ci && npm run build` (when `apps/ff-desktop` exists)

## 3. Packaging & Signing Checklist
- **Windows:** `.msi` / NSIS `.exe` installer with optional checkbox to install `ff-service` Windows Service for instant NTFS MFT/USN indexing.
- **macOS:** `.dmg` + `.app` bundle with `Info.plist` usage descriptions, universal binary, and Apple Developer notarization notes for TCC Full Disk Access stability.
- **Linux:** `.AppImage` + `.deb` (+ optional `systemd` unit + `CAP_DAC_READ_SEARCH` / `fanotify` helper setup script).
