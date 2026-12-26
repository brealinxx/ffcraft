//! Test-only process fixture; never launched by the GUI.
use std::{
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};
fn no_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(not(windows))]
    let _ = command;
}
fn child(mode: &str, path: &str) {
    let mut command = Command::new(env::current_exe().unwrap());
    command.arg(mode).arg(path);
    no_window(&mut command);
    let _ = command.spawn().unwrap().wait();
}
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("argv") => println!("{}", serde_json::to_string(&args[1..]).unwrap()),
        Some("flood") => {
            for _ in 0..100 {
                print!("{}", "x".repeat(8192));
                eprint!("{}", "y".repeat(8192));
            }
        }
        Some("tree") => child("branch", &args[1]),
        Some("orphan") | Some("orphan-detached") => {
            let mut command = Command::new(env::current_exe().unwrap());
            command.arg("branch").arg(&args[1]);
            no_window(&mut command);
            if args[0] == "orphan-detached" {
                command.stdout(Stdio::null()).stderr(Stdio::null());
            }
            let _child = command.spawn().unwrap();
            for _ in 0..500 {
                if Path::new(&args[1]).exists() {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            std::process::exit(3);
        }
        Some("branch") => child("heartbeat", &args[1]),
        Some("heartbeat") => loop {
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&args[1])
                .unwrap();
            file.write_all(b"tick\n").unwrap();
            thread::sleep(Duration::from_millis(20));
        },
        // Act as ffmpeg at the real executor's subprocess boundary.
        Some("-hide_banner") => {
            let input = Path::new(&args[args.iter().position(|s| s == "-i").unwrap() + 1]);
            fs::write(args.last().unwrap(), b"partial invalid encoded output").unwrap();
            if input
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("partial-fail")
            {
                eprintln!("injected encoder failed after partial write");
                std::process::exit(42);
            }
        }
        // Act as ffprobe: source probes use the real tool; output probes can
        // pause at a filesystem barrier immediately before output validation.
        Some("-v") => {
            let input = Path::new(args.last().unwrap());
            if input
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("probe-wait")
            {
                fs::write(input.with_extension("probe-started"), b"started").unwrap();
                child(
                    "branch",
                    input.with_extension("heartbeat").to_str().unwrap(),
                );
                return;
            }
            let parent = input.parent().unwrap();
            if input
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".ffcraft-")
                && parent.join("hold-validation").exists()
            {
                fs::write(parent.join("validation-started"), b"started").unwrap();
                while !parent.join("validation-release").exists() {
                    thread::sleep(Duration::from_millis(10));
                }
            }
            let tools = ffcraft_core::Tools::discover().unwrap();
            let mut command = Command::new(tools.ffprobe);
            command.args(&args);
            no_window(&mut command);
            std::process::exit(command.status().unwrap().code().unwrap_or(1));
        }
        _ => std::process::exit(2),
    }
}
