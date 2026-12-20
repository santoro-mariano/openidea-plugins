.PHONY: pio check

pio:
	cargo build --locked --release --target wasm32-wasip2 -p pio-assembly
	mkdir -p plugins/pio/dist
	cp target/wasm32-wasip2/release/pio_assembly.wasm plugins/pio/dist/plugin.wasm
	cd plugins/pio && zip -q - plugin.toml languages/pio.toml icons/*.svg dist/plugin.wasm > ../../target/pio.oiplugin
	unzip -t target/pio.oiplugin

check:
	cargo fmt --all --check
	cargo clippy --locked --workspace --all-targets -- -D warnings
	cargo test --locked --workspace
