#!/usr/bin/env bash
set -euo pipefail

tag="${1:?Expected the published app release tag}"
if [[ ! "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    exit 0
fi

download_dir="$(mktemp -d)"
trap 'rm -rf "$download_dir"' EXIT
gh release download "$tag" --pattern appcast.xml --dir "$download_dir"

feed_ref="refs/heads/sparkle-feed"
existing_feed="$(git ls-remote origin "$feed_ref")"
if [[ -n "$existing_feed" ]]; then
    git fetch origin "$feed_ref"
    git switch --detach FETCH_HEAD
    current_tag="$(cat release-tag.txt)"
    if [[ "$tag" == "$current_tag" || "$(printf '%s\n' "$tag" "$current_tag" | sort -V | tail -1)" == "$current_tag" ]]; then
        echo "The feed already serves $current_tag."
        exit 0
    fi
else
    git switch --orphan sparkle-feed
fi

cp "$download_dir/appcast.xml" appcast.xml
printf '%s\n' "$tag" > release-tag.txt
git add appcast.xml release-tag.txt
git -c user.name='github-actions[bot]' -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
    commit -m "Publish Sparkle feed for $tag"
git push origin "HEAD:$feed_ref"
