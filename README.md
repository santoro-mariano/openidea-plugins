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

Download the `pio-assembly` artifact from a successful GitHub Actions run
and extract it. In OpenIDEA, open **Settings → Plugins → Install Plugin from
Package File…** and select `pio.oiplugin`. The local package has no marketplace
signature. It targets plugin API 1.24, using the SDK from OpenIDEA 0.1.61.

## Build

Use Rust with Clippy and rustfmt, Make, zip, and unzip. Run from the repository root.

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

## License

[MIT](LICENSE)
