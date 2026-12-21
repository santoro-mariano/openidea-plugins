# Changelog

## [Unreleased]

## [0.1.1](https://github.com/santoro-mariano/openidea-plugins/compare/rust-profiler-v0.1.0...rust-profiler-v0.1.1) - 2026-12-21

### Native desktop profiling

- Follow the guided setup to install the helper and check its connection.
- Watch Cargo output and elapsed build time before the graphs appear.
- Profile Rust apps on Windows x64, Intel Macs and Apple Silicon Macs as well as Linux x64.
- Select the project host during helper setup. Windows skips the chmod permission.

## [0.1.0]

### Live profiling on Linux x86-64

- Choose a Cargo package and binary, then select **Profile Rust** to build and run it.
- Track resident memory, CPU usage and thread count in live charts.
- Hover over a chart to inspect a sample. Pause the chart while recording continues, or review the last five minutes after the app exits.

Profiling requires the bundled helper and starts only for apps launched from the profiler.
