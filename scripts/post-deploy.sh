#!/bin/bash
# Maintainer checkout only. Consumer installs never publish anything.
set -euo pipefail
cd "$(dirname "$0")/.."
publisher=$(git config --local --get affiche.publisher || :)
[[ -n "$publisher" ]] || exit 0
[[ "$publisher" = /* && -x "$publisher" ]] || { echo "Invalid local Affiche publisher" >&2; exit 1; }
revision=$(git rev-parse HEAD)
[[ "${1:-$revision}" = "$revision" ]] || { echo "Deployment revision changed" >&2; exit 1; }
git diff --quiet HEAD -- src Cargo.toml Cargo.lock scripts || { echo 'Commit release inputs first' >&2; exit 1; }
dir="$(git rev-parse --absolute-git-dir)/affiche-release"
mkdir -p "$dir"
mkdir "$dir/lock" || { echo "Another publication is running" >&2; exit 1; }
trap 'rmdir "$dir/lock"' EXIT
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
out="$dir/$revision"
if [[ ! -f "$out/ready" ]]; then
    tmp=$(mktemp -d "$dir/capture.XXXXXXXX")
    scripts/demo/record.sh "$dir/assets" "$tmp"
    touch "$tmp/ready"
    mv "$tmp" "$out"
fi
(cd "$out" && shasum -a 256 -c media.sha256)
"$publisher" "$revision" "$out"
