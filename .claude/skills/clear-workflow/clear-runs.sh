#!/usr/bin/env bash
# Deletes this repository's finished GitHub Actions runs, keeping the runs made for a
# version tag (vX.Y.Z). Lists only, unless --yes is given.
#   clear-runs.sh [--yes] [--repo owner/name]
set -euo pipefail

yes=0
repo=""
while [ $# -gt 0 ]; do
  case "$1" in
    --yes) yes=1 ;;
    --repo) repo="${2:?--repo needs owner/name}"; shift ;;
    -h|--help) sed -n '2,4p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
if [ -z "$repo" ]; then
  repo=$(gh repo view --json nameWithOwner -q .nameWithOwner)
fi

# id <TAB> workflow <TAB> ref <TAB> status, one run per line.
runs=$(gh api --paginate "repos/$repo/actions/runs?per_page=100" \
  --jq '.workflow_runs[] | [.id, .name, .head_branch // "", .status] | @tsv')

tag='^v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$'
keep=$(awk -F'\t' -v re="$tag" '$3 ~ re' <<<"$runs" || true)
busy=$(awk -F'\t' -v re="$tag" '$3 !~ re && $4 != "completed"' <<<"$runs" || true)
drop=$(awk -F'\t' -v re="$tag" '$3 !~ re && $4 == "completed"' <<<"$runs" || true)

count() { [ -z "$1" ] && echo 0 || wc -l <<<"$1" | tr -d ' '; }

echo "Repository: $repo"
echo "Kept, version-tagged: $(count "$keep")"
echo "Skipped, still running: $(count "$busy")"
echo "To delete: $(count "$drop")"
if [ -n "$drop" ]; then
  cut -f2 <<<"$drop" | sort | uniq -c | sort -rn | sed 's/^/  /'
fi

if [ "$yes" -ne 1 ]; then
  echo "Dry run: nothing deleted. Run again with --yes to delete."
  exit 0
fi

failed=0
deleted=0
while IFS=$'\t' read -r id name ref _; do
  [ -z "$id" ] && continue
  if gh api -X DELETE "repos/$repo/actions/runs/$id" >/dev/null 2>&1; then
    deleted=$((deleted + 1))
  else
    echo "could not delete run $id ($name, $ref)" >&2
    failed=$((failed + 1))
  fi
done <<<"$drop"
echo "Deleted: $deleted"
[ "$failed" -eq 0 ] || { echo "Failed: $failed" >&2; exit 1; }
