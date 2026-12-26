#!/usr/bin/env python3
"""Checks linux/deck-power.py against a made-up /sys tree."""
from pathlib import Path
import runpy
import tempfile
import unittest

API = runpy.run_path(str(Path(__file__).with_name("deck-power.py")))


class DeckPower(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def put(self, path, value):
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(f"{value}\n")

    def test_battery_skips_the_charger_and_accessories(self):
        self.put("power_supply/ACAD/type", "Mains")
        self.put("power_supply/BAT1/type", "Battery")
        self.put("power_supply/BAT1/capacity", 80)
        self.put("power_supply/BAT1/power_now", 12_500_000)
        found = API["battery"](self.root)
        self.assertEqual(found.name, "BAT1")
        self.assertEqual(API["watts"](found), 12.5)

    def test_power_from_current_and_voltage(self):
        self.put("power_supply/BAT0/current_now", -1_500_000)
        self.put("power_supply/BAT0/voltage_now", 8_000_000)
        self.assertEqual(API["watts"](self.root / "power_supply/BAT0"), 12)
        self.assertIsNone(API["watts"](self.root / "power_supply/none"))

    def test_temperature_ignores_broken_sensors(self):
        self.put("hwmon/hwmon0/temp1_input", 61_000)
        self.put("hwmon/hwmon1/temp1_input", 65_261_850)
        self.assertEqual(API["hottest"](self.root), 61)
        self.assertIsNone(API["gpu_busy"](self.root))

    def test_summary(self):
        row = dict(battery=90, discharging=True, watts=10.0, celsius=50.0, gpu_percent=None)
        rows = [dict(row, seconds=0), dict(row, seconds=60, battery=88, watts=14.0)]
        report = API["summary"](rows)
        self.assertEqual((report["battery_used_pp"], report["watts"]["mean"], report["on_battery"]), (2, 12, True))
        self.assertNotIn("gpu_percent", report)
        self.assertFalse(API["summary"]([dict(row, seconds=0, discharging=False)])["on_battery"])
        self.assertEqual(API["summary"]([]), {"samples": 0})


if __name__ == "__main__":
    unittest.main()
