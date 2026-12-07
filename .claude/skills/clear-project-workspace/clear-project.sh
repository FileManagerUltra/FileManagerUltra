#!/usr/bin/env bash
# Frees disk space in this workspace: build output and leftover temporary files. Keeps
# local files that git ignores but people need (log/, tests/, corpus/, macsigning/,
# .claude/settings.local.json, .opencode/). Lists only, unless --yes is given.
#   clear-project.sh [--yes]
set -euo pipefail

yes=0
case "${1:-}" in
  --yes) yes=1 ;;
  "") ;;
  -h|--help) sed -n '2,5p' "$0"; exit 0 ;;
  *) echo "unknown argument: $1" >&2; exit 2 ;;
esac

root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
cd "$root"

# Leftovers: failed-snapshot images next to the committed baselines, editor backups.
leftovers=$(
  {
    find crates/ui/tests/snapshots -maxdepth 1 -type f \
      \( -name '*.diff.png' -o -name '*.new.png' -o -name '*.old.png' \) 2>/dev/null
    find . -path ./target -prune -o -path ./tests -prune -o -name '*.rs.bk' -type f -print 2>/dev/null
  } | sort
)

size() { du -sh "$@" 2>/dev/null | tail -n 1 | cut -f1; }
echo "Workspace: $root"
if [ -d target ]; then
  echo "Build output (target/): $(size target)"
else
  echo "Build output (target/): none"
fi
count=$( [ -z "$leftovers" ] && echo 0 || wc -l <<<"$leftovers" | tr -d ' ')
echo "Leftover temporary files: $count"
[ -n "$leftovers" ] && sed 's/^/  /' <<<"$leftovers"
echo "Free on this disk now: $(df -h . | awk 'NR==2 {print $4}')"

if [ "$yes" -ne 1 ]; then
  echo "Dry run: nothing deleted. Run again with --yes to delete."
  exit 0
fi

cargo clean
if [ -n "$leftovers" ]; then
  while IFS= read -r f; do rm -f -- "$f"; done <<<"$leftovers"
fi
echo "Cleaned. Free on this disk now: $(df -h . | awk 'NR==2 {print $4}')"
