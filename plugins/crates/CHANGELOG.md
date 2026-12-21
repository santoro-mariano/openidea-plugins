# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.5](https://github.com/santoro-mariano/openidea-plugins/compare/rust-crate-manager-v0.1.4...rust-crate-manager-v0.1.5) - 2026-12-21

### Added

- *(branding)* unify Marketplace icons with the Graphite template

## [0.1.4](https://github.com/santoro-mariano/openidea-plugins/compare/rust-crate-manager-v0.1.3...rust-crate-manager-v0.1.4) - 2026-12-21

### Dependency review

- See the installed version alongside the workspace requirement, even outside a release cooldown.
- Review available updates in order of the installed release date, oldest first.
- Hover over a red **!** to see RustSec advisories for an installed version. This requires `cargo-audit` and a local advisory database.

### Release cooldown

- Set a minimum release age or a fixed UTC cutoff in **Settings → Plugins → Rust Crate Manager**. Refresh Crates to apply the setting.
- Search results, update suggestions and the version picker respect the cutoff. **Update all** is disabled while filtering.

### Crate details

- The **Info** tab shows authors and the publisher of the selected version when available.

## [0.1.3] - 2026-12-20

### Changed

- The Crates panel now handles errors reported by the shared plugin bridge.

## [0.1.2](https://github.com/santoro-mariano/openidea-plugins/compare/rust-crate-manager-v0.1.1...rust-crate-manager-v0.1.2) - 2026-12-20

### Fixed

- Search skips crates with no usable releases.

## [0.1.1](https://github.com/santoro-mariano/openidea-plugins/compare/rust-crate-manager-v0.1.0...rust-crate-manager-v0.1.1) - 2026-12-20

### Fixed

- Download counts appear next to the crate name.

## [0.1.0](https://github.com/santoro-mariano/openidea-plugins/releases/tag/rust-crate-manager-v0.1.0) - 2026-12-20

### Added

- Search crates.io, choose versions and features, and preview dependency changes for a package or workspace.
