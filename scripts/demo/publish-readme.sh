#!/bin/bash
# Update both existing branches without switching or merging their app code.
set -euo pipefail
out=$1
[[ $(git branch --show-current) == codex/dock-previews ]]
git diff --quiet HEAD -- README.md docs/media/tidy-folder.gif
git fetch origin main codex/dock-previews
git merge-base --is-ancestor origin/codex/dock-previews HEAD
[[ $(git rev-parse main) = "$(git rev-parse origin/main)" ]]
tmp=$(mktemp -d)
git worktree add -q "$tmp/main" main
trap 'git worktree remove "$tmp/main"; rmdir "$tmp"' EXIT
for tree in "$tmp/main" .; do
    python3 scripts/demo/update.py "$tree" "$out"
    if ! git -C "$tree" diff --quiet HEAD -- README.md docs/media/tidy-folder.gif; then
        git -C "$tree" commit -m 'Refresh Tidy Folder after deployment' -- README.md docs/media/tidy-folder.gif
    fi
done
git push --atomic origin main codex/dock-previews
