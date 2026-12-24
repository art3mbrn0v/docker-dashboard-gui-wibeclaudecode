#!/bin/sh
# The tests that open the window; a part of tools/check.sh, which gives a directory for
# logs. The window opens several times at once: on the real Docker and on a fake one with
# different troubles. Names of tests after the directory choose only those.
set -eu
cd "$(dirname "$0")/.."
logs=$1
shift
. tools/jobs.sh

only=" $* "
wanted() {
  case "$only" in
    "  " | *" $1 "*) return 0 ;;
    *) return 1 ;;
  esac
}

# fake SCENARIO SECONDS: the window on a fake Docker, with this time limit for its answers.
fake() {
  wanted "$1" || return 0
  # Sign-ins of the user stay out of the tests.
  config="$logs/docker-$1"
  # An earlier run may have left its traces there.
  rm -rf "$config"
  mkdir -p "$config"
  echo '{}' >"$config/config.json"
  chmod 644 "$config/config.json"
  start "$1" env -u DOCKER_HOST PATH="$PWD/tests/fake-docker:$PATH" FAKE_DOCKER="$1" \
    SHELL=/bin/sh PS1="$ " \
    DOCKER_CONFIG="$config" XDG_CONFIG_HOME="$config/home" FAKE_DOCKER_SWITCH="$logs/switch-$1" \
    DOCKER_SERVICE_GUI_TIMEOUT="$2" \
    cargo test --locked --test fake_docker -- --ignored
}

wanted window && start window cargo test --locked --test window -- --ignored
fake slow 10
fake stuck 1
fake no-sizes 1
fake breaks-later 1
fake actions 3
for scenario in usage protected watch settings tools builder schedule terminal; do
  fake "$scenario" 5
done
finish
exit "$failed"
