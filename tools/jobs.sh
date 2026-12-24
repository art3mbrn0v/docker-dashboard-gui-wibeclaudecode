# Runs checks side by side; to be sourced. Expects the variable "logs", an empty directory.

names=
failed=0

# start NAME COMMAND...: runs a check in the background.
start() {
  name=$1
  shift
  names="$names $name"
  { "$@" >"$logs/$name" 2>&1 && : >"$logs/$name.ok"; } &
}

# libadwaita itself prints this one when it makes a long heading of a question smaller.
known='Trying to measure GtkLabel .* for width of 324,'

# Waits for the started checks and shows what went wrong.
# Warnings of GTK also fail a check: it prints them and goes on, with a hole on the screen.
finish() {
  wait
  for name in $names; do
    if [ -e "$logs/$name.ok" ] &&
      ! grep -E '(WARNING|CRITICAL) \*\*' "$logs/$name" | grep -qv "$known"; then
      echo "ok      $name"
    else
      echo "FAILED  $name"
      cat "$logs/$name"
      failed=1
    fi
  done
  names=
}
