#!/usr/bin/env bash
# Runs every TLC configuration and checks it against its expected outcome.
#
#   spec/tla/run.sh                 all configurations
#   spec/tla/run.sh nolock broken   selected configurations
#
# Negative controls and witnesses (each a few seconds): nolock broken
# witness_commit witness_fork epochs_nocommit epochs_notruncate
# witness_epoch_commit witness_suffix amnesia_fork.
#
# Needs Java 11 or later; set JAVA to override the java binary.
set -euo pipefail

TLA_VERSION=1.7.4
TLA_SHA256=936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88
TLA_URL="https://github.com/tlaplus/tlaplus/releases/download/v${TLA_VERSION}/tla2tools.jar"

cd "$(dirname "$0")"
JAR=.tools/tla2tools.jar
JAVA=${JAVA:-java}

# Expected outcome per configuration: "pass" or the invariant TLC must
# report as violated.
expected() {
  case "$1" in
    equal | weighted | heavy) echo pass ;;
    nolock | broken) echo Safety ;;
    witness_commit) echo NoCommitAboveView2 ;;
    witness_fork) echo NoCertifiedFork ;;
    epochs) echo pass ;;
    epochs_nocommit | epochs_notruncate) echo Safety ;;
    witness_epoch_commit) echo NoEpochOneCommit ;;
    witness_suffix) echo NoCertifiedSuffix ;;
    amnesia_fork) echo Safety ;;
    amnesia_accountable | amnesia_safe) echo pass ;;
    *) return 1 ;;
  esac
}

# The model each configuration checks: the epoch handoff (E6.1) or the
# single-epoch protocol.
module() {
  case "$1" in
    epochs* | witness_epoch_commit | witness_suffix) echo MCEpochs.tla ;;
    amnesia*) echo MCAmnesia.tla ;;
    *) echo MC.tla ;;
  esac
}

sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

if [[ ! -f $JAR ]]; then
  mkdir -p .tools
  curl -fsSL -o "$JAR.tmp" "$TLA_URL"
  mv "$JAR.tmp" "$JAR"
fi
if [[ $(sha256 "$JAR") != "$TLA_SHA256" ]]; then
  echo "error: $JAR does not match the pinned sha256 for v$TLA_VERSION" >&2
  exit 1
fi

configs=("$@")
if [[ ${#configs[@]} -eq 0 ]]; then
  configs=(nolock broken witness_commit witness_fork epochs_nocommit epochs_notruncate witness_epoch_commit witness_suffix amnesia_fork amnesia_safe amnesia_accountable heavy epochs weighted equal)
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0

for cfg in "${configs[@]}"; do
  want=$(expected "$cfg") || { echo "error: unknown configuration $cfg" >&2; exit 2; }
  log="$work/$cfg.log"
  echo "== $cfg (expect: $want)"
  "$JAVA" -XX:+UseParallelGC -cp "$JAR" tlc2.TLC -workers auto \
    -metadir "$work/$cfg.states" -config "$cfg.cfg" "$(module "$cfg")" >"$log" 2>&1 || true
  grep -E "distinct states found|^Finished in" "$log" || true

  if [[ $want == pass ]]; then
    grep -q "Model checking completed. No error has been found." "$log" && ok=1 || ok=0
  else
    grep -q "^Error: Invariant $want is violated." "$log" && ok=1 || ok=0
  fi
  if [[ $ok == 1 ]]; then
    echo "   ok"
  else
    echo "   UNEXPECTED; TLC output:"
    sed 's/^/   | /' "$log"
    failed=1
  fi
done

exit "$failed"
