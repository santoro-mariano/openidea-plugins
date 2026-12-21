# Rust Profiler

Rust Profiler supports Linux x64 (GNU), Windows x64 (MSVC), and macOS
on Intel and Apple Silicon. CI tests each helper on its native runner and
bundles all four in one plugin. For local development, `make profiler`
packages only the build host's helper.

## Set up the profiler

Open the chart icon on the upper right sidebar in a trusted Cargo workspace.
The panel uses `project.read` to keep the session tied to that workspace.

1. If you see **Update helper**, click it to enable live build output.
   Setup recognizes a matching installed helper on all supported platforms.
   If the host is unclear, choose the OS and processor where Cargo runs.
   On Linux and macOS,
   allow `process:chmod` in **Permissions**. Click **Install helper** and
   confirm the private path. Revoke chmod afterward if granted.
2. Click **Copy path**, then **Open Permissions**. Under
   `process:openidea-rust-profiler`, click **Choose executable…**, paste the
   path and confirm. Return to the panel and click **Check connection**.
   Both process permissions are high risk. The helper runs Cargo
   metadata to list binaries, then builds and runs the selected program
   only after confirmation. Use projects you trust.
3. Choose a package and binary, then click **Profile Rust**. The helper
   builds a release binary for the helper’s native target and launches it
   from the workspace root. This can download dependencies and update
   Cargo.lock. It bypasses Cargo runners and requires no app instrumentation.
   The panel shows elapsed time and the latest Cargo messages while compiling.
   On failure the log stays visible. On launch the live charts take its place.

## Read the charts

The graphs sample only the launched process every 250 ms. Resident memory
includes code and mapped pages. Peak is the highest sampled value. CPU
usage counts 100% per core. Hover to inspect a sample or pause the chart
while recording continues. The panel keeps up to five minutes of readings
after exit. **Stop** terminates the active build or app using a Unix process group or a Windows job object.

## Limitations

This prototype targets noninteractive apps without arguments. It discards
application output and does not attach to IDE Run or Debug sessions.
Very short runs may finish before a CPU reading. It cannot profile firmware
on a connected board.

[Back to the plugin catalog](../README.md)
