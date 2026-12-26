# libff 依赖、构建与分发清单

## 直接依赖

| 组件 | 用途 | 当前来源 |
| --- | --- | --- |
| `ffmpeg-next` 9.1.0 | Rust API 和资源生命周期封装 | Cargo registry |
| `ffmpeg-sys-next` 9.1.1 | FFmpeg C API 绑定生成 | `ffmpeg-next` 间接依赖 |
| `libavutil` | 时间基、像素格式和基础类型 | FFmpeg Libraries |
| `libavformat` | 容器读写、解封装和封装 | FFmpeg Libraries |
| `libavcodec` | 音视频编解码 | FFmpeg Libraries |
| `libavfilter` | 裁剪、缩放和滤镜管线 | FFmpeg Libraries |
| `libswscale` | 第一阶段像素格式转换 | FFmpeg Libraries |
| `libswresample` | 音频重采样 | FFmpeg Libraries |
| `serde` | 公共探测结果和进度结构序列化 | Cargo workspace |
| `tempfile` | 目标目录内的临时输出 | Cargo registry |

## Windows 测试包

桌面默认启用 `native-ffmpeg`。安装 Visual Studio x64 C++ 工具链、Windows SDK 和供 bindgen 使用的 LLVM。选择仓库外且不含空格的 SDK 工作目录。首次构建下载固定 vcpkg 端口和各组件源码。

```powershell
$sdkRoot = [IO.Path]::GetFullPath((Join-Path $PWD '../.cargo-targets/libff-sdk'))
.\scripts\rust\build-libff-sdk.ps1 -VcpkgRoot $sdkRoot
$env:FFMPEG_DIR = "$sdkRoot\installed\x64-windows-release"
$env:PATH = "$env:FFMPEG_DIR\bin;$env:PATH"
$exe = (.\scripts\rust\build-windows.ps1 -Test | Select-Object -Last 1)
& $exe
```

测试工具链单独使用 ffmpeg 和 ffprobe 生成输入并检查结果。应用从同目录加载 DLL。构建脚本列出选用的编码器和滤镜，保留广泛的输入格式，关闭命令行程序和网络协议。VP9 两遍通过小型 FFmpeg 源码补丁传递 libvpx 原生统计数据。普通开发 SDK 可验证其他功能，完整格式回归需使用同样的补丁。

## 分发材料

包内 manifest 记录 PE 文件大小和 SHA-256，licenses 目录保存 vcpkg 端口的 SPDX、版权文本、Cargo.lock、补丁与 FFmpeg 配置。FFmpeg 9.1、x264 和 x265 的本次组合为 GPL 构建，动态链接也须考虑整个分发组合的 GPL 义务。采用 LGPL 配置需重新选择外部编码器，并落实库替换、修改和重新链接等相应要求。正式分发还需提供适用的完整对应源码、修改和构建材料，核对 MSVC 运行库再分发条款及目标地区编解码专利。商业授权设计位于基础编解码流程之外。

其他平台使用相同 API。Linux 使用同版本共享库、开发头文件和 pkg-config，macOS 还需按目标架构处理 dylib 路径与签名；Windows 测试包仅适用于 Windows x64。
