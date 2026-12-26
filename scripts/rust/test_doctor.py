"""Test that failed environment checks cannot produce a passing report."""
import subprocess
import unittest
from unittest.mock import patch

import doctor


class DoctorTests(unittest.TestCase):
    def test_missing_required_executable_fails(self):
        with patch("doctor.shutil.which", return_value=None):
            self.assertFalse(doctor.check_command("missing", ["--version"])["passed"])

    def test_nonzero_exit_fails_even_with_version_output(self):
        with patch("doctor.shutil.which", return_value="/tool"), patch(
            "doctor.subprocess.run",
            return_value=subprocess.CompletedProcess(["/tool"], 5, "version 1", "broken"),
        ):
            result = doctor.check_command("tool", ["--version"])
            self.assertFalse(result["passed"])
            self.assertEqual(5, result["exit_code"])

    def test_timeout_is_failure(self):
        with patch("doctor.shutil.which", return_value="/tool"), patch(
            "doctor.subprocess.run", side_effect=subprocess.TimeoutExpired("tool", 30),
        ):
            self.assertFalse(doctor.check_command("tool", ["--version"])["passed"])

    def test_relative_data_directory_fails(self):
        with patch("doctor.check_command", side_effect=lambda name, args, required=True: {
            "name": name, "required": required, "passed": True,
        }), patch("doctor.platform.system", return_value="Windows"), patch.dict(
            "doctor.os.environ", {"FFCRAFT_APP_DATA": "relative-config"},
        ):
            self.assertFalse(doctor.inspect()["passed"])

    def test_graphics_gate_is_explicit(self):
        with patch("doctor.check_command", side_effect=lambda name, args, required=True: {
            "name": name, "required": required, "passed": name != "vulkaninfo",
        }), patch("doctor.platform.system", return_value="Linux"), patch.dict(
            "doctor.os.environ", {}, clear=True,
        ):
            self.assertTrue(doctor.inspect()["passed"])
            self.assertFalse(doctor.inspect(require_graphics=True)["passed"])

    def test_missing_file_chooser_blocks_graphics_but_not_build_environment(self):
        with patch("doctor.check_command", side_effect=lambda name, args, required=True: {
            "name": name, "required": required, "passed": name != "gdbus", "detail": "test",
        }), patch("doctor.platform.system", return_value="Linux"), patch.dict(
            "doctor.os.environ", {"DISPLAY": ":0"}, clear=True,
        ):
            self.assertTrue(doctor.inspect()["passed"])
            report = doctor.inspect(require_graphics=True)
            self.assertFalse(report["passed"])
            self.assertEqual(["file-chooser-portal"], [
                item["name"] for item in report["checks"] if not item["passed"]
            ])


if __name__ == "__main__":
    unittest.main()
