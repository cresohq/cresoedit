#!/usr/bin/env bash
# Checks that a submitted commit is on the default branch of the submitted repository.
#
# GitHub serves commits of every fork through the parent repository, so without this check a
# fork's commit could be submitted under the original repository's name (and its ID).
#
# Usage: GH_TOKEN=… scripts/check-submission-commit.sh <owner/repository> <commit>
set -euo pipefail

if [ "$#" -ne 2 ] || ! [[ "$1" =~ ^[A-Za-z0-9-]+/[A-Za-z0-9._-]+$ ]] || ! [[ "$2" =~ ^[0-9a-f]{40}$ ]]; then
    echo "usage: $0 <owner/repository> <commit>" >&2
    exit 2
fi
repository="$1"
commit="$2"
branch="$(gh api "repos/$repository" --jq .default_branch)"
encoded="$(printf '%s' "$branch" | jq -sRr @uri)"
status="$(gh api "repos/$repository/compare/$encoded...$commit" --jq .status)"
case "$status" in
    behind|identical) ;;
    *)
        echo "Commit $commit is not on the default branch ($branch) of $repository." >&2
        exit 1
        ;;
esac
