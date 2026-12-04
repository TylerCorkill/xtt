#!/usr/bin/env bash
# Check the soak's latency against docs/TEST_PLAN.md §6 and print a Markdown table.
#
#   scripts/soak-check.sh soak.log >> "$GITHUB_STEP_SUMMARY"
#
# Reads the `SOAK_RESULT mode=… p50_ms=… p95_ms=… p99_ms=… max_ms=… ack_p99_ms=…` lines that
# tests/integration/tests/soak.rs prints (one per run), writes the table to stdout and exits
# 1 when a run's p99 remote-op (fan-out) latency is at or over SOAK_P99_BUDGET_MS (default 50,
# the §6 soak budget), or when the log has no SOAK_RESULT line at all.
set -euo pipefail
log=${1:?usage: $0 soak.log}
budget=${SOAK_P99_BUDGET_MS:-50}

awk -v budget="$budget" '
  /^SOAK_RESULT / {
    delete f
    for (i = 2; i <= NF; i++) { split($i, kv, "="); f[kv[1]] = kv[2] }
    ok = (f["p99_ms"] + 0 < budget + 0)
    if (!ok) bad++
    rows = rows sprintf("| %s | %s×%ss | %s | %s | **%s** | %s | %s | %s |\n",
      f["mode"], f["clients"], f["secs"], f["p50_ms"], f["p95_ms"], f["p99_ms"], f["max_ms"],
      f["ack_p99_ms"], ok ? "ok" : "OVER")
    n++
  }
  END {
    print "### Soak: remote-op latency (ms)"
    print ""
    if (n == 0) { print "No `SOAK_RESULT` line in the log: the soak did not finish."; exit 1 }
    print "| traffic | clients×time | p50 | p95 | p99 | max | ack p99 | p99 < " budget " ms |"
    print "|---|---|---|---|---|---|---|---|"
    printf "%s", rows
    print ""
    print "Budget: p99 fan-out under " budget " ms (docs/TEST_PLAN.md §6)."
    exit (bad > 0 ? 1 : 0)
  }
' "$log"
