#!/usr/bin/env python3
"""Read-only environment checks; never installs packages or requests sudo."""
import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

LINUX_PACKAGES = (
    "fontconfig", "wayland-client", "xkbcommon", "xkbcommon-x11", "x11-xcb",
    "openssl", "libzstd", "vulkan", "alsa",
)


def check_command(name, arguments, required=True):
    executable = shutil.which(name)
    result = {"name": name, "required": required, "passed": False}
    if executable is None:
        result["detail"] = "executable not found on PATH"
        return result
    result["executable"] = executable
    try:
        completed = subprocess.run(
            [executable, *arguments], capture_output=True, text=True,
            encoding="utf-8", errors="replace", timeout=30, check=False,
        )
        result["passed"] = completed.returncode == 0
        result["exit_code"] = completed.returncode
        result["detail"] = (completed.stdout + completed.stderr).strip()[:8192]
    except (OSError, subprocess.TimeoutExpired) as error:
        result["detail"] = str(error)
    return result


def inspect(require_graphics=False):
    system = platform.system()
    checks = [
        check_command("rustc", ["--version"]),
        check_command("cargo", ["--version"]),
        check_command("rustup", ["show"]),
        check_command("ffmpeg", ["-version"]),
        check_command("ffprobe", ["-version"]),
    ]
    if system == "Linux":
        checks += [check_command(name, ["--version"]) for name in (
            "cc", "clang", "ld.lld", "cmake", "ninja", "pkg-config",
        )]
        for package in LINUX_PACKAGES:
            result = check_command("pkg-config", ["--modversion", package])
            result["name"] = "pkg-config:" + package
            checks.append(result)
        checks.append(check_command("vulkaninfo", ["--summary"], require_graphics))
        connected = bool(os.getenv("DISPLAY") or os.getenv("WAYLAND_DISPLAY"))
        checks.append({
            "name": "display-environment", "required": require_graphics,
            "passed": connected,
            "detail": "DISPLAY/ WAYLAND_DISPLAY present" if connected else "no display configured",
        })
        fonts = check_command("fc-list", [":lang=zh", "family"], require_graphics)
        fonts["name"] = "chinese-fonts"
        if fonts["passed"] and not fonts.get("detail", "").strip():
            fonts["passed"] = False
            fonts["detail"] = "no Chinese font reported by fontconfig"
        checks.append(fonts)
        portal = check_command("gdbus", [
            "call", "--session", "--dest", "org.freedesktop.portal.Desktop",
            "--object-path", "/org/freedesktop/portal/desktop",
            "--method", "org.freedesktop.DBus.Properties.Get",
            "org.freedesktop.portal.FileChooser", "version",
        ], require_graphics)
        portal["name"] = "file-chooser-portal"
        checks.append(portal)
    elif system == "Darwin":
        checks.append(check_command("xcodebuild", ["-version"]))
        checks.append(check_command("clang", ["--version"]))
    elif system == "Windows":
        # Cargo builds below are the authoritative MSVC/SDK check, not a PATH guess.
        checks.append(check_command("powershell.exe", ["-NoProfile", "-Command", "$PSVersionTable.PSVersion.ToString()"], False))
    else:
        checks.append({"name": "supported-os", "required": True, "passed": False, "detail": system})
    override = os.getenv("FFCRAFT_APP_DATA") or os.getenv("FFGUITOOL_APP_DATA")
    if override is not None:
        checks.append({
            "name": "isolated-app-data", "required": True,
            "passed": Path(override).is_absolute(), "detail": "override must be an absolute native path",
        })
    return {
        "schema_version": 1, "stage": "rust", "system": system,
        "machine": platform.machine(), "os_release": platform.release(),
        "wsl": "microsoft" in platform.release().lower(),
        "graphics_required": require_graphics,
        "passed": all(item["passed"] for item in checks if item["required"]),
        "checks": checks,
        "acceptance": "Environment checks only; no GUI, IME, media, or target-platform acceptance implied.",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--require-graphics", action="store_true")
    parser.add_argument("--output", type=Path, help="write the diagnostic JSON to a test artifact path")
    arguments = parser.parse_args()
    report = inspect(arguments.require_graphics)
    for result in report["checks"]:
        tag = "PASS" if result["passed"] else ("FAIL" if result["required"] else "INFO")
        first_line = (result.get("detail") or "").splitlines()[0:1]
        print(f"{tag} {result['name']}: {' '.join(first_line)}")
    if arguments.output is not None:
        arguments.output.parent.mkdir(parents=True, exist_ok=True)
        arguments.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
