# OpenIDEA plugins

## PIO Assembly

Open a Raspberry Pi `.pio` file to highlight instructions, directives, registers,
labels, constants, and comments. The plugin runs locally in OpenIDEA and
requests no extra permissions.

- After `set `, completion offers destinations. After `set x, `, it offers constants.
- After `jmp x-- `, completion includes labels from the current program.
  Go to Definition follows the same scope, even when two programs use the same label.
- Hover over an instruction to see what it does and how many cycles it takes
  with a literal delay. The count excludes stalls.
- Diagnostics flag duplicate symbols, unknown jump targets, invalid SET
  destinations, and some literal values that exceed the available bits.

The analyzer handles incomplete files. It leaves expression evaluation and
full instruction validation to your assembler. It skips embedded SDK blocks.

## Install

Download the signed `.oiplugin` file from the
[PIO Assembly release](https://github.com/santoro-mariano/openidea-plugins/releases/tag/pio-assembly-v0.1.0).
In OpenIDEA, open **Settings → Plugins → Install Plugin from Package File…**
and select the downloaded file. Open a `.pio` file to activate the plugin.

PIO Assembly requires plugin API 1.24 and was tested with OpenIDEA 0.1.61.
It runs locally without network, process, or file system permissions.

## Build

Use Rust with Clippy and rustfmt, Python 3.11 or newer, Make, zip, and unzip. Run from the repository root.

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

## Prepare a release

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
The parser gets a version tag so Release-plz knows which fixes to include
in PIO Assembly. Only the plugin gets a changelog and a draft GitHub Release.

For a real release, commit and push the reviewed changes first. Run
Release-plz with Git tag signing enabled. Keep the release in draft until
the publisher-signed OpenIDEA package is attached and verified.
The local `make pio` package is unsigned.

## License

[MIT](LICENSE)
