#!/bin/bash
# Stop hook: when Claude finishes a turn, make sure the app still compiles.
# Exit code 2 sends the compiler errors back to Claude so it fixes them before stopping.

input=$(cat)
# Already continuing because of this hook: don't block twice in a row.
case "$input" in
  *'"stop_hook_active":true'* | *'"stop_hook_active": true'*) exit 0 ;;
esac

cd "${CLAUDE_PROJECT_DIR:-$(dirname "$0")/../..}" || exit 0

out=$(powershell.exe -NoProfile -ExecutionPolicy Bypass \
  -File ".claude/skills/build-and-shot/dev.ps1" check 2>&1)
if [ $? -ne 0 ]; then
  {
    echo "The app does not compile (cargo check failed). Fix this before finishing:"
    echo "$out" | tail -n 40
  } >&2
  exit 2
fi
exit 0
