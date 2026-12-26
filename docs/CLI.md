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

Beyond `capabilities`, `probe`, `convert`, `plan`, and `run`, `ffc` provides direct subcommands for everyday workflows (all emitting `version: 1` JSON):

- `ffc presets [--mode media|audio|image|pdf] [--json]`
- `ffc pdf <info|compress|merge|split|to-images|from-images|rotate|delete-pages|extract-images|watermark> ...`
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

## Structured JSON Engine Protocol (`ffc exec`)

External automation tools and companions can invoke FFCraft over a stable OS process boundary using:

```powershell
ffc capabilities --json
ffc exec <op> --spec <spec.json|->
```

Supported `<op>` values: `probe`, `plan`, `convert`, `compose`, `analyze`, `preset_manage`, `handoff`, `pdf`, `metadata`, `texture`, `qc`, `asset`. Passing `--spec -` reads the UTF-8 JSON payload from stdin and writes a single JSON response to stdout (diagnostics go to stderr).

## Standalone MCP Companion (`ffcraft-mcp`)

Model Context Protocol (MCP) server support is distributed separately as the standalone `ffcraft-mcp` binary (FFCraft Pro) to preserve a clean GPL-3.0-or-later process boundary. `ffc mcp` is not built into the open-source CLI; instead, `ffcraft-mcp` discovers `ffc.exe` and invokes it strictly via `ffc capabilities --json` and `ffc exec <op> --spec -`.

When `ffcraft-mcp.exe` is placed beside `FFCraft.exe` or on `PATH`, the desktop app automatically enables **Settings → AI / MCP & CLI** one-click client setup and live footer MCP status badges. Full MCP tool, resource, prompt, and licensing documentation lives in the `FFCraft-Pro` repository (`docs/MCP.md` and `docs/PACKAGING_AND_LICENSING.md`).
