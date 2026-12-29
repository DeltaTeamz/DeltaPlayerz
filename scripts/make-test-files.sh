#!/usr/bin/env bash
# Creates the test media used by scripts/ui-test.ps1 and scripts/reliability-test.ps1.
# Needs ffmpeg in PATH. Run from the repository root:
#   bash scripts/make-test-files.sh
set -e
cd "$(dirname "$0")/.."
out=target/testfiles
mkdir -p "$out/many"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=440:duration=3" -metadata title="Blue Tone" -metadata artist="Test Artist" -codec:a libmp3lame -b:a 128k "$out/tone3_tagged.mp3"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=523:duration=30" -metadata title="Long Tone" -metadata artist="Test Artist" -codec:a libmp3lame -b:a 128k "$out/tone30.mp3"
# MP3 with a solid green cover image (for artwork tests).
ffmpeg -y -loglevel error -f lavfi -i "color=c=0x33CC55:s=300x300" -frames:v 1 "$out/cover.png"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=523:duration=30" -i "$out/cover.png" -map 0:a -map 1:v -metadata title="Art Tone" -metadata artist="Test Artist" -codec:a libmp3lame -b:a 128k -c:v png -id3v2_version 3 -metadata:s:v title="Album cover" -metadata:s:v comment="Cover (front)" "$out/tone30_art.mp3"
rm -f "$out/cover.png"
# Small folder with three good tracks (folder-load tests).
mkdir -p "$out/album"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=660:duration=3" "$out/tone3.wav"
cp "$out/tone30_art.mp3" "$out/album/"
cp "$out/tone3_tagged.mp3" "$out/album/"
cp "$out/tone3.wav" "$out/album/"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=440:duration=3" -metadata title="Ogg Tone" -metadata artist="Test Artist" -codec:a libvorbis "$out/tone3.ogg"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=440:duration=3" -codec:a flac "$out/tone3.flac"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=440:duration=3" -codec:a aac "$out/tone3.m4a"
head -c 4000 /dev/urandom > "$out/corrupt.mp3"
printf "this is not audio\n" > "$out/notaudio.mp3"
cp "$out/tone3.wav" "$out/miss.wav"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=440:duration=0.4" "$out/base04.wav"
for i in $(seq -w 1 500); do cp "$out/base04.wav" "$out/many/track$i.wav"; done
echo "Test files created in $out"
