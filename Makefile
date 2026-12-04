.PHONY: web web-release web-coverage pages dist dev test coverage ts-test ts-coverage wasm-coverage lint e2e e2e-ci ci clean

# ---- Rust coverage (cargo llvm-cov, native code; the wasm-only files aren't in it) ----
# Ratchet: raise COVERAGE_MIN_LINES in the PR that raises coverage; never lower it.
COVERAGE_MIN_LINES := 86
# Files left out of the number (--ignore-filename-regex), one per line with its reason.
# Adding one needs a PR that explains why.
COVERAGE_IGNORE :=
# GPU benchmarks: #[ignore]d, they need a real GPU and never run in `cargo test`.
COVERAGE_IGNORE += client/src/render/bench\.rs
# (#72 adds client/src/render/headless\.rs here: test-only support for the headless wgpu tests.)
# Any of html (target/llvm-cov/html) and lcov (target/llvm-cov/lcov.info); CI makes both.
COVERAGE_FORMAT ?= html

# The pages are an Astro project in frontend/ that builds into web/ (what the server serves,
# XTT_WEB_DIR). The board page imports the wasm client from frontend/src/pkg, so the wasm is
# built first and bundled (content-hashed) with the rest.
PKG := ../../frontend/src/pkg
WASM_DEV := wasm-pack build crates/client --dev --target web --out-dir $(PKG)
WASM_RELEASE := wasm-pack build crates/client --profile wasm-release --target web --out-dir $(PKG)
NPM_DEPS := frontend/node_modules/.package-lock.json
E2E_DEPS := tests/e2e/node_modules/.package-lock.json
# What CI's e2e job runs: Chromium's WebGL2 backend (Linux runners can't present WebGPU frames,
# see ci.yml); perf.spec.ts is a local probe, not a check. `make e2e` runs webgpu, webgl2 and webkit (firefox is nightly).
E2E_CI_ARGS := --project=webgl2 --grep-invert 'perf\.spec'
# Ratchet for `make ts-coverage`: merged line coverage (vitest + Playwright) of
# frontend/src/scripts/*.ts. Raise it when coverage goes up; never lower it to pass.
TS_COVERAGE_MIN_LINES := 78

$(NPM_DEPS): frontend/package.json frontend/package-lock.json
	cd frontend && npm ci
$(E2E_DEPS): tests/e2e/package.json tests/e2e/package-lock.json
	cd tests/e2e && npm ci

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
test:
	cargo test --workspace --no-fail-fast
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
	cargo fmt --check
	cargo clippy --workspace --all-targets -- -D warnings
	cargo clippy -p xtt-client --target wasm32-unknown-unknown -- -D warnings
	@# astro check types the board page's import of the wasm client's bindings.
	[ -f frontend/src/pkg/xtt_client.d.ts ] || $(WASM_DEV)
	cd frontend && npm run check
e2e: web-release $(E2E_DEPS)
	cd tests/e2e && npx playwright test --project=webgpu --project=webgl2 --project=webkit
e2e-ci: web-release $(E2E_DEPS)  ## the e2e job of .github/workflows/ci.yml
	cargo build -p xtt-server -p xtt-integration-tests
	cd tests/e2e && XTT_E2E_REQUIRE_GPU=1 npx playwright test $(E2E_CI_ARGS)
ci: lint coverage e2e-ci  ## what CI runs on a PR (minus the docker build)

# The subprocess env instruments the xtt-server binary the integration tests spawn; it writes
# its profile when it exits on SIGTERM. The report is made even when tests fail, and the
# target then fails with the tests' status.
_space := $(subst ,, )
COVERAGE_REPORT := cargo llvm-cov report --ignore-filename-regex '$(subst $(_space),|,$(strip $(COVERAGE_IGNORE)))'
coverage:
	eval "$$(cargo llvm-cov show-env --export-prefix)" \
	 && cargo llvm-cov clean --workspace \
	 && cargo build -p xtt-server \
	 && { cargo test --workspace --no-fail-fast; tests=$$?; } \
	 $(if $(filter html,$(COVERAGE_FORMAT)),&& $(COVERAGE_REPORT) --html) \
	 $(if $(filter lcov,$(COVERAGE_FORMAT)),&& $(COVERAGE_REPORT) --lcov --output-path target/llvm-cov/lcov.info) \
	 && $(COVERAGE_REPORT) --json --summary-only --output-path target/llvm-cov/summary.json \
	 && $(COVERAGE_REPORT) --fail-under-lines $(COVERAGE_MIN_LINES) \
	 && exit $$tests
clean:
	cargo clean; rm -rf web frontend/src/pkg frontend/.astro
