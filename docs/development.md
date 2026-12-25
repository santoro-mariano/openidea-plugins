# Plugin development

## Build

Use Rust with Clippy and rustfmt, Python 3.11 or newer, Node.js, Make, zip, and unzip. Run from the repository root.

```sh
rustup target add wasm32-wasip2
make check pio
```

The package lands in `target/pio.oiplugin`. To work on the plugin locally,
link the built folder with `openidea-plugin link plugins/pio` and refresh
Settings → Plugins. After editing, run `make pio` and refresh again.

Each plugin has its own folder under `plugins/`. The PIO analyzer in
`crates/pio-parser/` works independently of the editor. The adapter converts
its byte ranges to UTF-16 positions for OpenIDEA editor requests.

## Development builds

For a new plugin, start with the [Graphite Marketplace icon guide and SVG template](../branding/README.md).

On Linux x86-64, build all three tool windows with `make panels`. Link the desired folder with
`openidea-plugin link plugins/electronics`, `openidea-plugin link plugins/crates`, or
`openidea-plugin link plugins/profiler`,
then refresh Settings → Plugins. The unsigned packages are
`target/electronics.oiplugin`, `target/crates.oiplugin`, and `target/profiler.oiplugin`.

Open a trusted project at its root. For the crate manager, use the Cargo
package or workspace root. Review the project and save edits first.

## Crate Manager benchmarks and browser flows

`make check` runs each page and Rust benchmark case once, and CI does the same
on three systems. It records no times. To measure them, run

```sh
cargo bench --locked -p rust-crate-manager --bench panel
node tools/panel/bench-crates.mjs
```

`make crates-flows` drives the Crates page in a real browser with sample data.
It needs the `playwright-core` package folder and a Chrome executable. The
repository has no npm packages, so `make check` and CI do not run it.

```sh
make crates-flows PLAYWRIGHT_CORE=/path/to/node_modules/playwright-core CHROME=/path/to/chrome
```

## What's New in OpenIDEA

Each plugin keeps its own `CHANGELOG.md`. Start a new plugin with a section
for its first version, such as `## [0.1.0]`. For later releases, write the
user-facing changes under `## [Unreleased]` with `###` subheadings. Include
all changes for that plugin because these notes replace the generated
commit summary during automatic release preparation. Leave the section
empty to use the generated summary.

The Make targets extract the version in `plugin.toml` into
`dist/whats-new.md` and bundle it with the plugin. Linked builds also show
pending notes under **In development**. To preview the result, rebuild
the plugin, refresh **Settings → Plugins**, and select **What's New**.

## Automatic GitHub releases

After checks pass on a push to `main`, Release-plz prepares versions and
changelogs for changed plugins. Shared styles affect all three panels.
The parser and Board Console helper receive tags, with their changes included
in the corresponding plugin releases. The job signs and verifies the
OpenIDEA packages before pushing signed version commits and tags together.
Pull requests only run checks. Marketplace submissions are separate.

The `release` environment allows only the `main` branch. It holds
`OPENIDEA_PUBLISHER_KEY` for packages and `RELEASE_SIGNING_KEY` for Git
and the Linux helper. Verify the helper from its release directory with

```sh
ssh-keygen -Y verify -f /path/to/tools/release-signers -I '41898282+github-actions[bot]@users.noreply.github.com' -n file -s openidea-board-helper-linux-x86_64.sig < openidea-board-helper-linux-x86_64
```

If publication stops after the tag push, run **Check and package** manually
on `main` while the tagged commit is still current. The job skips published
versions and resumes incomplete releases.

## Preview a release locally

Use [Release-plz 0.5.0](https://github.com/release-plz/release-plz/releases/tag/release-plz-v0.5.0)
on your PATH or at `target/release-tools/release-plz`. Sign in to the GitHub
CLI and enable Git tag signing. Start from a clean checkout with full Git
history and tags.

```sh
make release-prepare
make check pio
make release-dry-run
```

The first command updates Cargo versions, the lockfile and each affected
plugin's changelog. It copies each plugin's Cargo version into its
`plugin.toml`. Review the changes, including any new changelog files.
The dry run previews tags and GitHub Releases without pushing anything.
Neither target publishes to crates.io.

Each plugin declares its own Cargo version. Opt new plugins into
`release-plz.toml` and list shared crates in `changelog_include`.
Local packages built with Make are unsigned. Push the source changes to
`main` and let the workflow prepare the release metadata and signed assets.

[Back to the plugin catalog](../README.md)
