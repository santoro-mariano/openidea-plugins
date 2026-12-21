# OpenIDEA plugins

Tools for Rust development, embedded boards, and Raspberry Pi PIO assembly.
Select a plugin for setup instructions and examples.

| | Plugin | What you can do |
| --- | --- | --- |
| <img src="plugins/crates/icon.svg" width="36" alt=""> | **[Rust Crate Manager](docs/rust-crate-manager.md)** | Search crates.io, choose features, and review dependency changes across a Cargo workspace. |
| <img src="plugins/profiler/icon.svg" width="36" alt=""> | **[Rust Profiler](docs/rust-profiler.md)** | Launch a native Rust app and watch memory, CPU usage, and thread count in real time. |
| <img src="plugins/electronics/icon.svg" width="36" alt=""> | **[Board Console](docs/board-console.md)** | Flash firmware and monitor serial output. The bundled helper runs on Linux x64. |
| <img src="plugins/pio/icons/pulse.svg" width="36" alt=""> | **[PIO Assembly](docs/pio-assembly.md)** | Edit `.pio` files with syntax highlighting, completions, diagnostics, and Go to Definition. |

## Install

In OpenIDEA, open **Settings → Plugins → Available**, search for the plugin by name, and select **Install**.

If a release isn’t listed yet, download its signed `.oiplugin` file from
[GitHub Releases](https://github.com/santoro-mariano/openidea-plugins/releases).
In **Settings → Plugins**, choose **Install Plugin from Package File…** and select the file.

[Development and releases](docs/development.md) · [Icon guide](branding/README.md) · [MIT license](LICENSE)
