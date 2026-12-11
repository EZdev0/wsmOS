.PHONY: all check test clippy wasm kernel image qemu qemu-test qemu-iso clean

CARGO ?= cargo
PYTHON ?= python3

all: check test wasm kernel

check:
	$(PYTHON) scripts/check_repo.py

# Host unit and integration tests for the no_std core crate.
test:
	$(CARGO) test --manifest-path os/Cargo.toml -p aurora

# Keep clippy target-aware: the kernel and WASM crate only compile for their
# respective freestanding targets, while the shared core is host-testable.
clippy:
	$(CARGO) clippy --manifest-path os/Cargo.toml -p aurora --all-targets
	$(CARGO) clippy --manifest-path os/Cargo.toml -p aurora-wasm --target wasm32-unknown-unknown
	$(CARGO) clippy --manifest-path os/Cargo.toml -p aurora-kernel --target x86_64-unknown-none

wasm:
	./os/scripts/build-wasm.sh
	$(PYTHON) os/tests/wasm_smoke.py

kernel:
	./os/scripts/build-kernel.sh

image:
	./os/scripts/build-iso.sh

qemu: kernel
	qemu-system-x86_64 -kernel os/dist/aurora-kernel.elf -m 128 -serial stdio

qemu-test: kernel
	$(PYTHON) os/scripts/qemu-test.py

qemu-iso: image
	$(PYTHON) os/scripts/qemu-test.py --iso

clean:
	$(CARGO) clean --manifest-path os/Cargo.toml
	rm -rf os/dist
