.PHONY: all check fmt-check test clippy wasm preview preview-browser engine-browser proxy proxy-test kernel tools image-tools qemu-tools image qemu qemu-test qemu-iso verify clean

CARGO ?= cargo
PYTHON ?= python3

all: check test wasm kernel

check:
	$(PYTHON) scripts/check_repo.py

fmt-check:
	$(CARGO) fmt --manifest-path os/Cargo.toml --all -- --check

# Host unit and integration tests for the no_std core crate.
test:
	$(CARGO) test --manifest-path os/Cargo.toml -p aurora
	$(CARGO) test --manifest-path os/Cargo.toml -p aurora --features script

# Keep clippy target-aware: the kernel and WASM crate only compile for their
# respective freestanding targets, while the shared core is host-testable.
# Run from os/ so Cargo reads os/.cargo/config.toml (target flags, custom
# getrandom backend). A --manifest-path from the repo root skips that file.
clippy:
	cd os && $(CARGO) clippy -p aurora --all-targets -- -D warnings
	cd os && $(CARGO) clippy -p aurora-wasm --target wasm32-unknown-unknown -- -D warnings
	cd os && $(CARGO) clippy -p aurora-kernel --target x86_64-unknown-none -- -D warnings

wasm:
	./os/scripts/build-wasm.sh
	$(PYTHON) os/tests/wasm_smoke.py

# Copy the freshly built module next to the self-contained preview page and
# prove that the committed module still answers the current C ABI. A byte
# comparison would fail across compiler versions; the smoke checks are the
# staleness gate.
preview: wasm
	cp os/dist/aurora.wasm docs/preview/aurora.wasm
	$(PYTHON) os/tests/wasm_smoke.py --module docs/preview/aurora.wasm
	@printf 'Preview ready: docs/preview/index.html (%s bytes of WebAssembly)\n' "$$(wc -c < docs/preview/aurora.wasm)"

# Host-level browser proof. This needs Playwright and Chromium:
#   python3 -m pip install -r tools/requirements-browser.txt
#   python3 -m playwright install chromium
preview-browser: preview proxy
	$(PYTHON) os/tests/preview_browser.py
	$(PYTHON) os/tests/proxy_browser.py
	$(PYTHON) os/tests/transport_browser.py
	$(PYTHON) os/tests/engine_browser.py

# The layout and script gate alone, with the fixtures and the real page.
engine-browser: preview proxy
	$(PYTHON) os/tests/engine_browser.py

# Rust fetch proxy for pages that do not send CORS headers. It is a local
# development server, not an internet-facing service.
proxy:
	$(CARGO) build --manifest-path tools/proxy/Cargo.toml --release

proxy-test:
	$(CARGO) test --manifest-path tools/proxy/Cargo.toml
	$(CARGO) clippy --manifest-path tools/proxy/Cargo.toml --all-targets -- -D warnings

kernel:
	./os/scripts/build-kernel.sh

# Rootless development fallback: extract GRUB, xorriso, and QEMU into os/.tools
# when the host has no sudo. The fetcher exits immediately when the host tools
# are already installed, so this is safe on CI and normal developer machines.
tools:
	./os/scripts/fetch-tools.sh --mode all

image-tools:
	./os/scripts/fetch-tools.sh --mode image

qemu-tools:
	./os/scripts/fetch-tools.sh --mode qemu

image: image-tools
	./os/scripts/build-iso.sh

qemu: kernel qemu-tools
	@if [ -f os/.tools/env.sh ]; then \
	  . os/.tools/env.sh; \
	  exec qemu-system-x86_64 -L "$$AURORA_TOOLS_ROOT/usr/share/qemu" -kernel os/dist/aurora-kernel.elf -m 128 -serial stdio; \
	else \
	  exec qemu-system-x86_64 -kernel os/dist/aurora-kernel.elf -m 128 -serial stdio; \
	fi

qemu-test: kernel qemu-tools
	$(PYTHON) os/scripts/qemu-test.py

qemu-iso: image qemu-tools
	$(PYTHON) os/scripts/qemu-test.py --iso

# One gate for the complete local check. It requires the real grub-mkrescue
# path, checks both boot paths, and proves the forced fallback and the
# data-only ISO guard before restoring the primary image.
verify:
	./os/scripts/verify.sh

clean:
	$(CARGO) clean --manifest-path os/Cargo.toml
	rm -rf os/dist
