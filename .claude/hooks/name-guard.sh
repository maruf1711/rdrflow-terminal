#!/bin/bash
# PostToolUse hook (Edit|Write): the original program's name must not appear in rdrflow files.
# The name is taken from the project folder's own name, so it is not written here either.
# Exit code 2 sends the offending lines back to Claude so it renames them.

input=$(cat)
f=$(printf '%s' "$input" | grep -o '"file_path"[[:space:]]*:[[:space:]]*"[^"]*"' | head -n1 |
  sed 's/^"file_path"[[:space:]]*:[[:space:]]*"//; s/"$//; s#\\\\*#/#g') # backslashes -> /
[ -n "$f" ] && [ -f "$f" ] || exit 0

root="${CLAUDE_PROJECT_DIR:-$(cd "$(dirname "$0")/../.." && pwd)}"
name=$(basename "${root//\\//}")

# Only files of the app itself; the evidence sheets and build config may quote real names.
shopt -s nocasematch
case "$f" in
  */"$name"/app/target/* | */"$name"/app/.toolchain/* | */"$name"/app/.cargo/*) exit 0 ;;
  */"$name"/app/MECHANICS.md | */"$name"/app/mechanics.json) exit 0 ;;
  */"$name"/app/*) ;;
  *) exit 0 ;;
esac

# The original's data folder under the user profile (".<name>...") is a real address: allowed.
hits=$(sed "s/\.$name[-a-z]*//Ig" "$f" | grep -in -- "$name" | cut -c1-160 | head -n 10)
if [ -n "$hits" ]; then
  {
    echo "The original program's name appears in $(basename "$f"). Use 'premindi' or 'Premium indicators':"
    echo "$hits"
  } >&2
  exit 2
fi
exit 0
