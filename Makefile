RELEASE_PLZ ?= $(or $(wildcard target/release-tools/release-plz),release-plz)

.PHONY: pio check check-versions release-prepare release-dry-run crates-flows

pio: check-versions
	cargo build --locked --release --target wasm32-wasip2 -p pio-assembly
	mkdir -p plugins/pio/dist
	cp target/wasm32-wasip2/release/pio_assembly.wasm plugins/pio/dist/plugin.wasm
	python3 tools/releases.py --whats-new plugins/pio
	cd plugins/pio && zip -q - plugin.toml NOTICE languages/pio.toml icons/*.svg dist/plugin.wasm dist/whats-new.md > ../../target/pio.oiplugin
	zip -q -j target/pio.oiplugin LICENSE
	unzip -p target/pio.oiplugin LICENSE | cmp LICENSE -
	unzip -p target/pio.oiplugin NOTICE | cmp plugins/pio/NOTICE -
	unzip -t target/pio.oiplugin

check: check-versions
	python3 -m unittest discover -s tools
	node --test tools/panel/test-*.mjs
	node tools/panel/bench-crates.mjs --once
	rustfmt --edition 2024 --check tools/panel/bridge.rs
	cargo fmt --all --check
	cargo clippy --locked --workspace --all-targets -- -D warnings
	cargo test --locked --workspace
	cargo test --locked -p rust-crate-manager --bench panel

check-versions:
	python3 tools/plugin_versions.py

release-prepare:
	$(RELEASE_PLZ) update
	python3 tools/plugin_versions.py --write

release-dry-run: check-versions
	@test "$$(git config --get tag.gpgSign)" = true || { echo "Enable Git tag signing first"; exit 1; }
	@token=$$(gh auth token) && GIT_TOKEN="$$token" $(RELEASE_PLZ) release --dry-run --allow-dirty --forge github

.PHONY: panels electronics crates board-helper

board-helper:
	@test "$$(uname -sm)" = "Linux x86_64" || { echo "Board Console requires a Linux x86-64 build host"; exit 1; }
	cargo build --locked --release -p openidea-board-helper

electronics: board-helper
electronics: export BOARD_HELPER_LINUX_X64 := $(CURDIR)/target/release/openidea-board-helper

panels: electronics crates profiler

electronics: package = electronics-toolkit
crates: package = rust-crate-manager
crates: panel_assets = settings.schema.json web/cargo.png web/git.png NOTICE

profiler: package = rust-profiler
.PHONY: profiler profiler-helper
ifeq ($(PROFILER_UNIVERSAL),1)
profiler: export PROFILER_HELPERS := $(CURDIR)/target/profiler-helpers
else
profiler: export PROFILER_HELPERS := $(CURDIR)/target/release
profiler: profiler-helper
endif
profiler-helper:
	cargo build --locked --release -p rust-profiler --bin openidea-rust-profiler

electronics crates profiler: check-versions
	cargo build --locked --release --target wasm32-wasip2 --lib -p $(package)
	mkdir -p plugins/$@/dist
	cp target/wasm32-wasip2/release/$(subst -,_,$(package)).wasm plugins/$@/dist/plugin.wasm
	cp tools/panel/panel.css $(if $(filter-out profiler,$@),tools/panel/bridge.js) plugins/$@/web/
	python3 tools/releases.py --whats-new plugins/$@
	cd plugins/$@ && zip -q - plugin.toml *.svg web/*.html web/*.css web/*.js $(panel_assets) dist/plugin.wasm dist/whats-new.md > ../../target/$@.oiplugin
	zip -q -j target/$@.oiplugin LICENSE
	unzip -t target/$@.oiplugin

# Browser flows of the Crates page. Needs PLAYWRIGHT_CORE (the folder) and CHROME (the executable).
crates-flows:
	node tools/panel/flows-crates.mjs
