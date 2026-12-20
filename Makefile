.PHONY: pio check

pio:
	cargo build --locked --release --target wasm32-wasip2 -p pio-assembly
	mkdir -p plugins/pio/dist
	cp target/wasm32-wasip2/release/pio_assembly.wasm plugins/pio/dist/plugin.wasm
	cd plugins/pio && zip -q - plugin.toml languages/pio.toml icons/*.svg dist/plugin.wasm > ../../target/pio.oiplugin
	zip -q -j target/pio.oiplugin LICENSE
	unzip -p target/pio.oiplugin LICENSE | cmp LICENSE -
	unzip -t target/pio.oiplugin

check:
	cargo fmt --all --check
	cargo clippy --locked --workspace --all-targets -- -D warnings
	cargo test --locked --workspace
