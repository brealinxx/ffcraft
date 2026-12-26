#!/usr/bin/env bash
set -euo pipefail
prefix=${1:?Pass an absolute SDK install directory}
[[ "$prefix" == /* ]] || { echo 'SDK prefix must be absolute' >&2; exit 1; }
patch_file="$(cd "$(dirname "$0")" && pwd)/libff-vpx-stats.patch"
build_dir=$(mktemp -d)
git clone --quiet --depth 1 --branch n9.1 https://github.com/FFmpeg/FFmpeg.git "$build_dir/ffmpeg"
cd "$build_dir/ffmpeg"
test "$(git rev-parse HEAD)" = 74e4393595cf2b5857f0da925c4e0dd74ea306e5
git apply "$patch_file"
./configure --prefix="$prefix" --enable-shared --disable-static --disable-doc \
  --disable-programs --disable-network --disable-autodetect --enable-gpl --enable-zlib \
  --enable-libx264 --enable-libx265 --enable-libvpx --enable-libaom --enable-libwebp \
  --enable-libopus --enable-libmp3lame --enable-libvorbis --enable-libass --disable-avdevice \
  --disable-encoders --enable-encoder=libx264,libx265,libvpx_vp9,libaom_av1,mjpeg,png,libwebp,gif,aac,libopus,libvorbis,pcm_s16le,flac,libmp3lame,ac3,eac3,mov_text,srt,ass,webvtt \
  --disable-filters --enable-filter=buffer,buffersink,abuffer,abuffersink,trim,atrim,setpts,asetpts,fps,scale,crop,pad,transpose,hflip,vflip,bwdif,yadif,hqdn3d,unsharp,cas,deband,eq,format,aformat,aresample,volume,loudnorm,acompressor,pan,cropdetect,setsar,setdar,split,palettegen,paletteuse,subtitles,ass,overlay,colorchannelmixer,atempo,afade,fade,silenceremove,concat,amix,null,anull
make -j"$(getconf _NPROCESSORS_ONLN)"
make install
