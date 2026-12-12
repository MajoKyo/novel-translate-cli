.PHONY: build run test vet install

build:
	cargo build --workspace --release --locked

run:
	cargo run --locked -p novel-translate

test:
	cargo test --workspace --all-features --locked

vet:
	cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

install:
	sh scripts/install.sh
