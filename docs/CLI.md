# FFCraft CLI v1

Windows 用户可在「设置 → 命令行 CLI → 将 CLI 加入用户 PATH」添加当前便携目录，然后重新打开终端或 Agent。也可在便携目录内用 `.\ffc.exe` 直接调用。原命令 `ffcraft-cli` 继续支持相同参数。两个入口都在当前进程内调用桌面端共用的 libff 引擎。

```powershell
ffc capabilities --json
ffc probe "视频.mp4" --json
ffc convert "视频.mp4" --target-mib 20 --audio copy --out-dir "导出"
ffc plan --job job.json
ffc run --job job.json --jsonl
```

单文件用 `convert`，输入和输出目录的相对路径以终端当前目录为准。上例默认输出 MP4，目标体积为 20 MiB，并复制与容器兼容的原编码音轨。实际路径与字节数见 `finished` 事件，超过目标时会返回警告。

`convert` accepts `--format`, `--codec`, either `--target-mib` or `--quality`, `--audio`, `--audio-kbps` and `--out-dir`. It streams the same JSONL events as `run` (`--jsonl` is optional). See the job fields below for values and defaults.

For batches or advanced settings, an agent translates the user's request into a UTF-8 job file. Paths inside the job resolve relative to that file. The following job targets 20 MiB and transcodes the audio to 128 kb/s.

```json
{
  "version": 1,
  "files": [
    {
      "input": "clip.mp4",
      "settings": {
        "format": "mp4",
        "codec": "h264",
        "goal": {"target_mib": 20},
        "audio": "transcode",
        "audio_kbps": 128
      }
    }
  ],
  "output": {"directory": "exports", "pattern": "{name}_{label}"}
}
```

- `capabilities` reports linked library versions, available output muxers by extension, registered encoders, parameter ranges and media defaults. Container and stream compatibility still depends on the input.
- `probe` returns duration, metadata and streams. `plan` probes each input, resolves effective settings and destinations, and reports conflicts without creating output directories. Another process may create a destination after preview. Execution checks again at publication.
- `run` processes files in array order. Each stdout line is a JSON object with `version: 1`. File events have a one-based `id` and an `input`. The `event` values are `started`, `progress` (fraction from 0 to 1), `finished` and a final batch `summary`. FFmpeg diagnostics use stderr. Capture stdout and stderr separately.
- Finished statuses are `completed`, `warning`, `failed` and `cancelled`. A size overshoot produces a usable output with code `target_exceeded`. The summary's `completed` count includes outputs with warnings. Successful items include the actual path and byte count.
- Exit codes are 0 for successful output (including warnings), 1 for plan or media failures, 2 for an invalid command or job document, and 130 for cancellation. Ctrl+C requests cleanup. Per-file failures allow the remaining batch to proceed. Top-level errors include a machine-readable `code` and diagnostic `message`.

## Job fields

Only `version`, `files`, and each file's `input` are required. Omitting `output.directory` places each result in `FFCraft-output` beside its source. The default pattern is `{name}_FFCraft_{label}`. Existing files are protected from overwrite.

| Setting | Accepted values or units |
| --- | --- |
| `format` | Extension reported by capabilities, e.g. `mp4`, `mp3`, `jpg`. Default is `mp4`. |
| `goal` | One of `{"quality":23}`, `{"bitrate":1500}` in kb/s, `{"target_mib":20}`, `{"source_percent":50}`. Audio outputs default to `"audio_bitrate"`. |
| `codec` | `h264`, `h265`, `vp9`, `av1`. WebM video uses VP9. |
| `audio`, `audio_kbps` | `transcode`, `copy` or `remove` for a video audio track. Audio-only outputs encode to the selected format. |
| `max_height`, `fps` | Upper height limit and frame rate. Zero keeps the source setting. |
| `trim_start`, `trim_end` | Seconds on the source timeline. Omit the end to retain the remainder. |
| `stream_copy`, `two_pass`, `clear_metadata` | Boolean. Two-pass requires a compatible software encoder and a bitrate or size target. |
| `png_level`, `image_target_kib`, `allow_image_resize` | PNG compression level, image size limit in KiB, and permission to shrink an image to meet its limit. |
| `subtitles`, `subtitle_burn_in`, `subtitle_embed_path`, `subtitle_font_size` | `none`/`copy_first`/`copy_all`/`burn_first`; external `.srt`/`.ass`/`.vtt` hard burn-in or soft-embed into MKV. |
| `watermark_path`, `text_watermark`, `text_watermark_position`, `watermark_opacity` | Overlay PNG/WebP/JPG logo or CJK-capable text watermark (`top_left`/`top_right`/`bottom_left`/`bottom_right`/`center`). |
| `aspect_ratio`, `aspect_fit_mode`, `auto_crop`, `blur_region` | Target aspect (`16:9`/`9:16`/`1:1`/`4:3`/`4:5`/`21:9`) with `pad_blur`/`pad_black`/`pad_white`/`crop_center`, automatic black-bar crop, and localized mosaic/blur mask. |
| `video_fade_in`, `video_fade_out`, `speed`, `gif_palette`, `gif_max_colors` | Video fade-in/out seconds, playback speed (`0.25..4.0`), and GIF palette (`diff`/`full`/`single`, 16–256 colors). |
| `audio_compress`, `audio_remove_vocals`, `audio_delay_ms`, `audio_fade_in`, `audio_fade_out`, `audio_trim_silence`, `external_audio_path` | Dynamics compressor, stereo vocal attenuation, A/V sync offset in ms, audio fades, silence trimming, and external audio track `replace` or `mix`. |

## Additional CLI Subcommands

Beyond `capabilities`, `probe`, `convert`, `plan`, `run`, and `mcp`, `ffc` provides direct subcommands for everyday workflows (all emitting `version: 1` JSON):

- `ffc presets [--mode media|audio|image] [--json]`
- `ffc analyze <file> [--crop] [--audio] [--silence] [--json]`
- `ffc concat <f1> <f2>... --output <out.mp4>`
- `ffc split <file> (--segment-seconds N | --max-mib N) [--out-dir DIR]`
- `ffc cut <file> --output <out.mp4> (--keep 0:10-0:30,1:00-1:20 | --remove 0:30-1:00)`
- `ffc reverse <file> --output <out.mp4> [--start T] [--end T]`
- `ffc stack <left> <right> --output <out.mp4> [--direction horizontal|vertical] [--audio first|second|mix|remove]`
- `ffc frames <file> [--count N | --interval S | --timestamps 1,5,10] [--format png|jpg|webp]`
- `ffc contact-sheet <file> --output <sheet.jpg> [--cols 3] [--rows 3]`
- `ffc cover-video --image <img.jpg> --audio <song.mp3> --output <out.mp4>`
- `ffc slideshow <img1> <img2>... --output <out.mp4> [--seconds 3] [--fade 0.4] [--audio bgm.mp3] [--aspect 9:16]`
- `ffc extract-subtitle <file> --output <out.srt> [--stream 0] [--format srt|ass|vtt]`
- `ffc handoff <file...> [--note TEXT] [convert flags...]`

## MCP Server (`ffc mcp`)

FFCraft 内置基于 stdio JSON-RPC 2.0 的原生 **Model Context Protocol (MCP)** 服务，支持 Claude Desktop、Cursor、Windsurf、Codex、Cherry Studio、VS Code 等 AI 客户端零 Shell 权限直接调用本机媒体引擎，并可通过「设置 → AI / MCP 与 CLI」一键生成或写入配置；桌面端右下角状态栏会实时展示 MCP 连接与运行状态。

```json
{
  "mcpServers": {
    "ffcraft": {
      "command": "F:\\Path\\To\\FFCraft-libff-Windows-x64\\ffc.exe",
      "args": ["mcp"]
    }
  }
}
```

### MCP Tools

| Tool | Purpose |
| --- | --- |
| `media_probe` | Probe local media files (streams, duration, resolution, codecs, GPU availability). |
| `media_scan_dir` | Read-only scan of a local folder for videos, audios, or images with recursion and size/kind filters. |
| `media_plan` | Read-only dry-run preflight: validates paths/settings (including spoken timestamps like `1:30`), checks non-destructive output naming, estimates bitrate, returns command preview. |
| `media_convert` | Single/batch conversion with atomic `persist_noclobber`, GPU auto-fallback, aspect-ratio adaptation (with blurred/black/white/crop fit), hard/soft subtitles, text & image watermarks, localized mosaic/blur masking, video/audio fades, auto black-bar crop, speed, diff-palette GIF, audio compressor/loudnorm/vocal-removal/silence-trim/A-V delay, external audio mix/replace, and output verification. |
| `media_compose` | Multi-file & structural operations: `concat`, `split`, `trim_segments` (keep or remove middle intervals), `reverse`, `stack_videos` (horizontal/vertical), `extract_frames`, `contact_sheet`, `image_audio_to_video`, `images_to_video` (photo slideshow), and `extract_subtitle`. |
| `media_preview_analyze` | Detect black-bar crop margins (`crop`), analyze raw vs processed audio peak/RMS dBFS & clipping (`audio`), detect silent intervals & speech segments (`silence`), or measure encoded image size savings (`image_size`). |
| `preset_manage` | List, get, save, rename, or delete presets shared directly with the desktop workspace (`presets.json`). |
| `workspace_handoff` | Send prepared files and settings into the FFCraft desktop window for live Before/After preview before starting. |

Resources: `ffcraft://capabilities`, `ffcraft://presets`, `ffcraft://recipes`. Prompts: `compress_for_chat`, `burn_subtitles`, `make_hq_gif`, `podcast_audio_master`, `vertical_social_video`, `remove_middle_or_silences`, `photo_slideshow`, `video_contact_sheet`.
