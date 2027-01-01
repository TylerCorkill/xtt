.PHONY: web web-release pages dist dev test lint e2e e2e-build clean
# The pages are an Astro project in frontend/ that builds into web/ (what the server serves,
# XTT_WEB_DIR). The board page imports the wasm client from frontend/src/pkg, so the wasm is
# built first and bundled (content-hashed) with the rest.
PKG := ../../frontend/src/pkg
WASM_DEV := wasm-pack build crates/client --dev --target web --out-dir $(PKG)
WASM_RELEASE := wasm-pack build crates/client --profile wasm-release --target web --out-dir $(PKG)
NPM_DEPS := frontend/node_modules/.package-lock.json

$(NPM_DEPS): frontend/package.json frontend/package-lock.json
	cd frontend && npm ci

web: $(NPM_DEPS)          ## debug wasm client + pages → web/
	$(WASM_DEV)
	cd frontend && npm run build
web-release: $(NPM_DEPS)  ## optimized wasm client + pages → web/
	$(WASM_RELEASE)
	cd frontend && npm run build
pages: $(NPM_DEPS)        ## rebuild only the pages (frontend/ changed, the wasm didn't)
	cd frontend && npm run build
dist: web-release  ## precompressed copy of web/ in target/web-dist (what the Docker image serves)
	scripts/dist-web.sh web target/web-dist
dev: web        ## build client and pages, run server on :8080
	RUST_LOG=info,xtt_server=debug cargo run -p xtt-server
test:
	cargo test --workspace
	node --experimental-strip-types --test tests/frontend/*.test.mts
lint: $(NPM_DEPS)
	cargo clippy --workspace --all-targets -- -D warnings
	cargo clippy -p xtt-client --target wasm32-unknown-unknown -- -D warnings
	@# astro check types the board page's import of the wasm client's bindings.
	[ -f frontend/src/pkg/xtt_client.d.ts ] || $(WASM_DEV)
	cd frontend && npm run check
# A dummy website id, so the pages have the tracker tag; the specs never fetch the real script.
e2e e2e-build: export PUBLIC_UMAMI_WEBSITE_ID = 00000000-0000-0000-0000-000000000000
e2e-build: web-release  ## everything the browser tests run against (CI runs the tests elsewhere)
	cargo build -p xtt-server
	cargo build -p xtt-integration-tests --bin xtt-seed
e2e: e2e-build
	cd tests/e2e && npx playwright test
clean:
	cargo clean; rm -rf web frontend/src/pkg frontend/.astro
