"""Exercise Android test diagnostics without starting ADB or an emulator."""
import importlib.util
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("emulator_ui", Path(__file__).with_name("emulator_ui.py"))
helper = importlib.util.module_from_spec(spec)
with patch.object(sys, "argv", ["test", "emulator-5580"]), patch("test_lock.reserve"), \
        patch("subprocess.check_output", return_value="1"):
    spec.loader.exec_module(helper)


class EmulatorUiTest(unittest.TestCase):
    def setUp(self):
        self.dumps = 0
        self.focus = "local.stream.mobile/local.stream.MainActivity"
        self.pid = "500"
        self.status = 137
        self.calls = []

    def shell(self, command, *args):
        self.calls.append(command)
        if command == "pidof":
            return self.pid if self.dumps else "500"
        if command == "mktemp":
            return "/data/local/tmp/stream-test.25"
        if command == "uiautomator":
            self.dumps += 1
            if self.dumps == 1:
                raise subprocess.CalledProcessError(self.status, ["adb","shell",command,*args])
        if command == "cat":
            return '<hierarchy><node package="local.stream.mobile" text="OK"/></hierarchy>'
        if command == "dumpsys":
            return "mCurrentFocus=Window{abc u0 " + self.focus + "}"
        return ""

    def read(self):
        with patch.object(helper,"shell",self.shell), patch.object(helper.time,"sleep"):
            return helper.ui()

    def test_only_retries_observation(self):
        self.assertEqual(self.read()[0]["text"],"OK")
        self.assertEqual(self.dumps,2)
        self.assertEqual(self.calls.count("rm"),2)
        self.assertNotIn("input",self.calls)

    def test_anr_identifies_process(self):
        for name in ("local.stream.mobile","com.android.systemui"):
            self.dumps = 0
            self.focus = "Application Not Responding: " + name
            with self.assertRaisesRegex(RuntimeError,name):
                self.read()
            self.assertEqual(self.dumps,1)

    def test_restarted_process_is_not_retried(self):
        self.pid = "501"
        with self.assertRaises(subprocess.CalledProcessError):
            self.read()
        self.assertEqual(self.dumps,1)

    def test_unexpected_exit_is_not_retried(self):
        self.status = 1
        with self.assertRaises(subprocess.CalledProcessError):
            self.read()
        self.assertEqual(self.dumps,1)

    def test_app_events_are_separate_from_system_ui(self):
        event = "I am_anr : [0,500,local.stream.mobile,0,timeout]"
        with patch.object(helper,"shell",return_value=event+"\nI am_crash : [0,600,com.android.systemui,0]"):
            self.assertEqual(helper.failures(),{event})


if __name__ == "__main__":
    unittest.main()
