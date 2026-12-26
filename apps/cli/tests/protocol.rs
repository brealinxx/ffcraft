#![cfg(feature = "native-ffmpeg")]

use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn invoke(dir: &Path, args: &[&str], expected: i32) -> Vec<Value> {
    invoke_binary(env!("CARGO_BIN_EXE_ffcraft-cli"), dir, args, expected)
}

fn invoke_binary(binary: &str, dir: &Path, args: &[&str], expected: i32) -> Vec<Value> {
    let result = Command::new(binary)
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(expected),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn job_paths_preview_events_and_repeated_run() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let jobs = dir.join("中文 jobs");
    fs::create_dir(&jobs).unwrap();
    // PCM WAVE, mono, 8000 Hz, 16-bit, one second of silence.
    let mut wav = b"RIFF".to_vec();
    wav.extend(16036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(8000u32.to_le_bytes());
    wav.extend(16000u32.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(16000u32.to_le_bytes());
    wav.resize(16044, 0);
    fs::write(jobs.join("录音.wav"), wav).unwrap();
    fs::write(jobs.join("batch.json"),r#"{"version":1,"files":[{"input":"录音.wav","settings":{"format":"flac"}}],"output":{"directory":"out","pattern":"{name}"}}"#).unwrap();
    let ffc = env!("CARGO_BIN_EXE_ffc");
    let source = "中文 jobs/录音.wav";
    let args = [
        "convert",
        source,
        "--format",
        "flac",
        "--out-dir",
        "命令行 导出",
    ];
    let single = invoke_binary(ffc, dir, &args, 0);
    assert_eq!(single.last().unwrap()["completed"], 1);
    let path = single
        .iter()
        .find_map(|record| record["output"].as_str())
        .unwrap();
    assert_eq!(
        Path::new(path).parent().unwrap(),
        dir.join("命令行 导出").canonicalize().unwrap()
    );
    assert_eq!(
        invoke_binary(ffc, dir, &["probe", path, "--json"], 0)[0]["media"]["streams"][0]["codec"],
        "flac"
    );
    assert_eq!(invoke(dir, &args, 1).last().unwrap()["failed"], 1);
    let invalid = invoke_binary(
        ffc,
        dir,
        &["convert", source, "--target-mib", "20", "--quality", "30"],
        2,
    );
    assert_eq!(invalid[0]["code"], "invalid_arguments");
    let input = "中文 jobs/batch.json";
    let plan = invoke(dir, &["plan", "--job", input], 0);
    assert_eq!(plan[0]["files"][0]["status"], "ready");
    assert!(!jobs.join("out").exists());
    let output = invoke(dir, &["run", "--job", input, "--jsonl"], 0);
    assert_eq!(output.last().unwrap()["completed"], 1);
    assert!(output.iter().all(|event| event["version"] == 1));
    let probe = invoke(dir, &["probe", "中文 jobs/out/录音.flac", "--json"], 0);
    assert_eq!(probe[0]["media"]["streams"][0]["codec"], "flac");
    let bytes = fs::read(jobs.join("out/录音.flac")).unwrap();
    let retry = invoke(dir, &["run", "--job", input], 1);
    assert_eq!(retry.last().unwrap()["failed"], 1);
    assert_eq!(fs::read(jobs.join("out/录音.flac")).unwrap(), bytes);
    fs::write(jobs.join("batch.json"), r#"{"version":2,"files":[]}"#).unwrap();
    assert_eq!(
        invoke(dir, &["run", "--job", input], 2)[0]["code"],
        "invalid_job"
    );

    // Verify protocol_version >= 1 in capabilities and standalone MCP boundary.
    let caps = invoke_binary(ffc, dir, &["capabilities", "--json"], 0);
    assert_eq!(caps[0]["protocol_version"], 1);
    assert_eq!(caps[0]["mcp_supported"], false);
    assert_eq!(caps[0]["mcp_external_binary"], "ffcraft-mcp");

    let mcp_err = invoke_binary(ffc, dir, &["mcp"], 2);
    assert_eq!(mcp_err[0]["code"], "mcp_external_module");

    // Verify `ffc exec probe --spec <file>` structured JSON protocol.
    let spec_path = jobs.join("probe_spec.json");
    fs::write(
        &spec_path,
        serde_json::json!({ "path": jobs.join("录音.wav") }).to_string(),
    )
    .unwrap();
    let exec_probe = invoke_binary(
        ffc,
        dir,
        &["exec", "probe", "--spec", spec_path.to_str().unwrap()],
        0,
    );
    assert_eq!(exec_probe[0]["files"][0]["ok"], true);
}
