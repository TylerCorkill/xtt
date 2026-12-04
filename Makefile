.PHONY: web web-release web-coverage pages dist dev test ts-test ts-coverage wasm-coverage lint e2e clean
# The pages are an Astro project in frontend/ that builds into web/ (what the server serves,
# XTT_WEB_DIR). The board page imports the wasm client from frontend/src/pkg, so the wasm is
# built first and bundled (content-hashed) with the rest.
PKG := ../../frontend/src/pkg
WASM_DEV := wasm-pack build crates/client --dev --target web --out-dir $(PKG)
WASM_RELEASE := wasm-pack build crates/client --profile wasm-release --target web --out-dir $(PKG)
NPM_DEPS := frontend/node_modules/.package-lock.json
E2E_DEPS := tests/e2e/node_modules/.package-lock.json
# Ratchet for `make ts-coverage`: merged line coverage (vitest + Playwright) of
# frontend/src/scripts/*.ts. Raise it when coverage goes up; never lower it to pass.
TS_COVERAGE_MIN_LINES := 78

$(NPM_DEPS): frontend/package.json frontend/package-lock.json
	cd frontend && npm ci

web: $(NPM_DEPS)          ## debug wasm client + pages → web/
	$(WASM_DEV)
	cd frontend && npm run build
web-release: $(NPM_DEPS)  ## optimized wasm client + pages → web/
	$(WASM_RELEASE)
	cd frontend && npm run build
web-coverage: $(NPM_DEPS) ## web-release, plus source maps and unminified JS (XTT_COVERAGE=1) for ts-coverage
	$(WASM_RELEASE)
	cd frontend && XTT_COVERAGE=1 npm run build
pages: $(NPM_DEPS)        ## rebuild only the pages (frontend/ changed, the wasm didn't)
	cd frontend && npm run build
dist: web-release  ## precompressed copy of web/ in target/web-dist (what the Docker image serves)
	scripts/dist-web.sh web target/web-dist
dev: web        ## build client and pages, run server on :8080
	RUST_LOG=info,xtt_server=debug cargo run -p xtt-server
$(E2E_DEPS): tests/e2e/package.json tests/e2e/package-lock.json
	cd tests/e2e && npm ci
test:
	cargo test --workspace
ts-test: $(NPM_DEPS)  ## vitest unit tests of frontend/src/scripts
	cd frontend && npm test
# vitest and the chromium e2e projects, each with V8 coverage, merged into
# target/ts-coverage/merged (lcov.info, index.html); fails under TS_COVERAGE_MIN_LINES.
ts-coverage: web-coverage $(E2E_DEPS)
	rm -rf target/ts-coverage
	cd frontend && npm run test:coverage
	cargo build -p xtt-server
	cd tests/e2e && XTT_TS_COVERAGE=1 npx playwright test --project=webgpu --project=webgl2
	cd frontend && node coverage-merge.mjs --min-lines $(TS_COVERAGE_MIN_LINES)
# Nightly only, not gated: coverage of the wasm client (app.rs, ui/dom.rs, render/web.rs)
# under the e2e suite. Leaves an instrumented client in web/; `make web` after.
wasm-coverage: $(NPM_DEPS) $(E2E_DEPS)
	scripts/wasm-coverage.sh all
lint: $(NPM_DEPS)
	cargo clippy --workspace --all-targets -- -D warnings
	cargo clippy -p xtt-client --target wasm32-unknown-unknown -- -D warnings
	@# astro check types the board page's import of the wasm client's bindings.
	[ -f frontend/src/pkg/xtt_client.d.ts ] || $(WASM_DEV)
	cd frontend && npm run check
e2e: web-release
	cd tests/e2e && npx playwright test
clean:
	cargo clean; rm -rf web frontend/src/pkg frontend/.astro
