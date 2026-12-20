RELEASE_PLZ ?= $(or $(wildcard target/release-tools/release-plz),release-plz)

.PHONY: pio check check-versions release-prepare release-dry-run

pio: check-versions
	cargo build --locked --release --target wasm32-wasip2 -p pio-assembly
	mkdir -p plugins/pio/dist
	cp target/wasm32-wasip2/release/pio_assembly.wasm plugins/pio/dist/plugin.wasm
	cd plugins/pio && zip -q - plugin.toml NOTICE languages/pio.toml icons/*.svg dist/plugin.wasm > ../../target/pio.oiplugin
	zip -q -j target/pio.oiplugin LICENSE
	unzip -p target/pio.oiplugin LICENSE | cmp LICENSE -
	unzip -p target/pio.oiplugin NOTICE | cmp plugins/pio/NOTICE -
	unzip -t target/pio.oiplugin

check: check-versions
	python3 -m unittest discover -s tools
	cargo fmt --all --check
	cargo clippy --locked --workspace --all-targets -- -D warnings
	cargo test --locked --workspace

check-versions:
	python3 tools/plugin_versions.py

release-prepare:
	$(RELEASE_PLZ) update
	python3 tools/plugin_versions.py --write

release-dry-run: check-versions
	@test "$$(git config --get tag.gpgSign)" = true || { echo "Enable Git tag signing first"; exit 1; }
	@token=$$(gh auth token) && GIT_TOKEN="$$token" $(RELEASE_PLZ) release --dry-run --allow-dirty --forge github
