.PHONY: web web-release dist dev test lint e2e clean
web:            ## build wasm client (debug) into web/pkg
	wasm-pack build crates/client --dev --target web --out-dir ../../web/pkg --no-typescript
web-release:
	wasm-pack build crates/client --profile wasm-release --target web --out-dir ../../web/pkg --no-typescript
dist: web-release  ## hashed + precompressed copy of web/ in target/web-dist (what the Docker image serves)
	scripts/dist-web.sh web target/web-dist
dev: web        ## build client and run server on :8080
	RUST_LOG=info,xtt_server=debug cargo run -p xtt-server
test:
	cargo test --workspace
lint:
	cargo clippy --workspace --all-targets -- -D warnings
	cargo clippy -p xtt-client --target wasm32-unknown-unknown -- -D warnings
e2e: web-release
	cd tests/e2e && npx playwright test
clean:
	cargo clean; rm -rf web/pkg
