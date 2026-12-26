param([Parameter(Mandatory)][string]$VcpkgRoot)
$ErrorActionPreference = 'Stop'
$revision = '1353b119a56cddfb19785e92c349caab65bfa466'
$triplet = 'x64-windows-release'
$features = 'core,avcodec,avformat,avfilter,swscale,swresample,zlib,mp3lame,opus,vorbis,vpx,aom,webp,x264,x265,nvcodec,amf,ass,gpl'
if (!(Test-Path -LiteralPath $VcpkgRoot)) {
    git clone --no-checkout https://github.com/microsoft/vcpkg.git $VcpkgRoot
    if ($LASTEXITCODE) { throw 'Cannot clone vcpkg' }
    git -C $VcpkgRoot checkout --detach $revision
    if ($LASTEXITCODE) { throw 'Cannot check out pinned vcpkg ports' }
}
$VcpkgRoot = (Resolve-Path $VcpkgRoot).Path
if ((git -C $VcpkgRoot rev-parse HEAD) -ne $revision) { throw "Expected vcpkg $revision" }
if (!(Test-Path "$VcpkgRoot/vcpkg.exe")) {
    & "$VcpkgRoot/bootstrap-vcpkg.bat" -disableMetrics
    if ($LASTEXITCODE) { throw 'vcpkg bootstrap failed' }
}
# Build an overlay from the pinned tracked port without changing the checkout.
$overlay = Join-Path $VcpkgRoot 'libff-overlay/ffmpeg'
New-Item -ItemType Directory -Force -Path $overlay | Out-Null
Copy-Item "$VcpkgRoot/ports/ffmpeg/*" $overlay -Recurse -Force
Copy-Item "$PSScriptRoot/libff-vpx-stats.patch" $overlay -Force
$port = Join-Path $overlay 'portfile.cmake'
$contents = [IO.File]::ReadAllText($port).Replace('    PATCHES', "    PATCHES`n        libff-vpx-stats.patch")
$buildOptions = '--disable-programs --disable-network --disable-encoders --enable-encoder=libx264,libx265,libvpx_vp9,libaom_av1,h264_nvenc,hevc_nvenc,av1_nvenc,h264_amf,hevc_amf,av1_amf,h264_mf,hevc_mf,mjpeg,png,libwebp,gif,aac,libopus,libvorbis,pcm_s16le,flac,libmp3lame,ac3,eac3,mov_text,srt,ass,webvtt --disable-filters --enable-filter=buffer,buffersink,abuffer,abuffersink,trim,atrim,setpts,asetpts,fps,scale,crop,pad,transpose,hflip,vflip,bwdif,yadif,hqdn3d,unsharp,cas,deband,eq,format,aformat,aresample,volume,loudnorm,acompressor,pan,cropdetect,setsar,setdar,split,palettegen,paletteuse,subtitles,ass,overlay,colorchannelmixer,atempo,afade,fade,silenceremove,concat,amix,null,anull'
$contents = $contents.Replace('--disable-autodetect"', "--disable-autodetect $buildOptions`"")
[IO.File]::WriteAllText($port, $contents)
& "$VcpkgRoot/vcpkg.exe" install "ffmpeg[${features}]:$triplet" "--overlay-ports=$overlay" --binarysource=clear --classic --recurse
if ($LASTEXITCODE) { throw 'libff SDK source build failed' }
Write-Output (Join-Path $VcpkgRoot "installed/$triplet")
