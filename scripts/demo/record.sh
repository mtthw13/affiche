#!/bin/bash
# Capture only Affiche's sample panel. Never fall back to recording a screen.
set -euo pipefail
assets=$1
out=$2
root=$(pwd)
(cd "$assets" && shasum -a 256 -c checksums)
mkdir "$out/raw" "$out/frames"
cp "$assets/backdrop.png" "$out/"
cargo run --locked --features demo -- --record-tidy-folder "$out/raw"
cd "$out"
# Exactly three stable, different states: date, name, and reverse name.
for ((i=8; i<66; i++)); do
    start=8
    if ((i>=29)); then start=29; fi
    if ((i>=45)); then start=45; fi
    cmp "raw/$(printf '%03d' "$i").png" "raw/$(printf '%03d' "$start").png"
done
if cmp -s raw/008.png raw/029.png || cmp -s raw/029.png raw/045.png; then
    echo "The sort actions did not change the sample panel" >&2
    exit 1
fi
swift "$root/scripts/demo/compose.swift"
frames=frames/tidy-folder%03d.png
scale='scale=1000:600:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos,pad=1000:600:(ow-iw)/2:(oh-ih)/2:0x151c2e,setsar=1'
ffmpeg -v error -framerate 12 -i "$frames" -filter_complex "$scale,split[a][b];[a]palettegen[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle" -loop 0 tidy-folder.gif
ffmpeg -v error -framerate 12 -i "$frames" -vf "${scale//1000:600/1360:816}" -pix_fmt yuv420p -c:v libx264 -crf 15 tidy-folder.mp4
node -e "require(process.argv[1])('frames/tidy-folder039.png').resize(1000,600,{fit:'contain',background:'#151c2e'}).webp({quality:94}).toFile('tidy-folder.webp')" "$HOME/projects/matthewliew-dev/node_modules/sharp"
for clip in switcher current-app dock-previews tidy-folder snapping; do
    if [[ $clip != tidy-folder ]]; then cp "$assets/$clip.mp4" .; fi
    echo "file '$clip.mp4'"
done > tour.txt
ffmpeg -loglevel error -f concat -safe 0 -i tour.txt -c copy -movflags +faststart tour.mp4
[[ $(ffprobe -v error -show_entries stream=nb_frames -of csv=p=0 tidy-folder.gif) = 66 ]]
[[ $(ffprobe -v error -show_entries stream=nb_frames -of csv=p=0 tour.mp4) = 330 ]]
shasum -a 256 tidy-folder.gif tidy-folder.webp tour.mp4 >media.sha256
