CORE := core
DEFAULT_FEATURES := core,ely,fabric,quilt,neoforge,forge,profiles,modrinth,curseforge,instances,resman,resman-mods,resman-resourcepacks,resman-shaders,resman-worlds,resman-screenshots,resman-servers,resman-plugins,server,discord,ingame
FFI_FEATURES := ffi
MKDOCS ?= venv/bin/mkdocs

.PHONY: all quick test test-all test-ffi test-core test-ely test-fabric test-quilt test-neoforge test-forge \
	    fmt fmt-check clippy clippy-ffi clippy-core lint check \
	    build build-ffi build-lib dist \
	    docs docs-serve docs-check \
	    clean help

all: test

quick:
	@sh scripts/quick.sh "$(T)" $(F)

test:
	cargo test --all-features
	cargo test

test-all:
	cargo test --all-features

test-ffi:
	cargo test --features "$(FFI_FEATURES)"

test-core:
	cargo test --no-default-features --features "$(CORE)"

test-ely:
	cargo test --no-default-features --features ely

test-fabric:
	cargo test --no-default-features --features fabric

test-quilt:
	cargo test --no-default-features --features quilt

test-neoforge:
	cargo test --no-default-features --features neoforge

test-forge:
	cargo test --no-default-features --features forge

fmt:
	cargo fmt

fmt-check:
	cargo fmt --check

clippy:
	cargo clippy --all-targets -- -D warnings

clippy-ffi:
	cargo clippy --all-targets --features "$(FFI_FEATURES)" -- -D warnings

clippy-core:
	cargo clippy --all-targets --no-default-features --features "$(CORE)" -- -D warnings

lint: fmt-check clippy clippy-ffi

check: test-all lint docs-check

build:
	cargo build --release

build-ffi:
	cargo build --release --features "$(FFI_FEATURES)"

build-lib:
	cargo build --release --no-default-features --features "$(CORE)"

dist: build-ffi
	mkdir -p dist
	@for f in target/release/*.so target/release/*.dylib target/release/*.dll target/release/*.a target/release/*.lib; do \
	    if [ -e "$$f" ]; then cp "$$f" dist/; fi; \
	done
	@echo "Artifacts in dist/:"
	@ls -la dist/

docs:
	$(MKDOCS) build

docs-serve:
	$(MKDOCS) serve

docs-check:
	$(MKDOCS) build --strict

clean:
	cargo clean
	rm -rf dist site

help:
	@echo "Usage: make <target>"
	@echo ""
	@echo "  quick         fmt-check, clippy and the tests matching T: make quick T=worlds"
	@echo "                (extra cargo flags: F=\"--features ffi\")"
	@echo ""
	@echo "  test          Run tests with all features, then default ($(DEFAULT_FEATURES))"
	@echo "  test-all      Run tests with all features"
	@echo "  test-ffi      Run tests with ffi feature (needed for tests/ffi/)"
	@echo "  test-core     Run tests with only 'core' (minimal build)"
	@echo "  test-ely      Run tests with only 'ely'"
	@echo "  test-fabric   Run tests with only 'fabric'"
	@echo "  test-quilt    Run tests with only 'quilt'"
	@echo "  test-neoforge Run tests with only 'neoforge'"
	@echo "  test-forge    Run tests with only 'forge'"
	@echo ""
	@echo "  fmt           Format code"
	@echo "  fmt-check     Check formatting"
	@echo "  clippy        Clippy (default features, -D warnings)"
	@echo "  clippy-ffi    Clippy with ffi (-D warnings)"
	@echo "  clippy-core   Clippy with only 'core' (-D warnings)"
	@echo "  lint          fmt-check + clippy + clippy-ffi"
	@echo "  check         test-all + lint + docs-check"
	@echo ""
	@echo "  build         cargo build --release (rlib + cdylib, no ffi)"
	@echo "  build-ffi     cargo build --release --features ffi ->"
	@echo "                Linux: librmlib.so  macOS: librmlib.dylib  Windows: rmlib.dll"
	@echo "  build-lib     cargo build --release with only 'core' (minimal rlib)"
	@echo "  dist          build-ffi, then copy artifacts into dist/"
	@echo ""
	@echo "  docs          Build the MkDocs site into site/"
	@echo "  docs-serve    Serve the docs with live reload"
	@echo "  docs-check    Build the docs in strict mode (warnings become errors)"
	@echo ""
	@echo "  clean         cargo clean + rm -rf dist site"
	@echo "  help          Show this help"
	@echo ""
	@echo "Note: 'MKDOCS' defaults to 'venv/bin/mkdocs'. Override with: make docs MKDOCS=mkdocs"
