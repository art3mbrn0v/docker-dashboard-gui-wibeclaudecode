#!/bin/sh
# Every check this project has. Independent checks run side by side;
# clippy has its own target directory so it does not wait for the tests.
#
#   sh tools/check.sh            all checks
#   sh tools/check.sh --window   plus the tests that open the real window, out of sight
#   sh tools/check.sh --window tools builder    only these of the window tests
set -eu
cd "$(dirname "$0")/.."

mkdir -p target
logs=$(mktemp -d "${PWD}/target/check.XXXXXX")
trap 'rm -rf "$logs"' EXIT
. tools/jobs.sh

start format cargo fmt --check
start lints cargo clippy --all-targets --locked --target-dir target/clippy -- -D warnings
start tests cargo test --locked
start dependencies cargo deny --locked check
finish

# Only after the build above is done.
if [ "${1:-}" = "--window" ] && [ "$failed" = 0 ]; then
  shift
  sh tools/hidden-screen.sh sh tools/window-tests.sh "$logs" "$@" || failed=1
fi
exit "$failed"
