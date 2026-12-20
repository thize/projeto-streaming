"""Traços exclusivamente sintéticos, gerados em diretório temporário."""
import csv
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("g08-field.py")
API = runpy.run_path(str(SCRIPT))
HEADER = "platform,profile,elapsed_s,frames,battery_pct,thermal,charging,interruptions,brightness_pct".split(",")


class FieldTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def trace(self, profile="auto", platform="ios", mutate=None):
        path = self.root/(profile+".csv")
        rows = []
        for i in range(961):
            elapsed = i*30
            fast = profile == "auto"
            frames = 1 + 60*min(1800,elapsed) + max(0,elapsed-1800)*(50 if fast else 30)
            rows.append([platform,profile,f"{elapsed:.3f}",frames,95-i//(16 if fast else 24),
                         2 if platform=="ios" else 4,0,0,60])
        if mutate:
            mutate(rows)
        with path.open("w",encoding="utf-8-sig",newline="") as fp:
            writer = csv.writer(fp)
            writer.writerow(HEADER)
            writer.writerows(rows)
        return path

    def cli(self, *paths):
        return subprocess.run([sys.executable,"-O",str(SCRIPT),*paths,"--device","synthetic",
                               "--scene","fixture","--network","simulated"],
                              text=True,capture_output=True,timeout=10)

    def test_complete_reversed_pair_and_warmup(self):
        for platform in ("ios","android"):
            with self.subTest(platform=platform):
                output = self.cli(self.trace("economy",platform),self.trace("auto",platform))
                self.assertEqual(output.returncode,0,output.stderr)
                report = json.loads(output.stdout)
                auto = report["profiles"]["auto"]
                self.assertEqual(auto["fps_after_30min"],50)
                self.assertEqual(auto["sustained_window_s"],27000)
                self.assertEqual(auto["duration_s"],28800)
                self.assertEqual(auto["drain_pp_per_hour"],7.5)
                self.assertEqual(auto["thermal_peak"],2 if platform=="ios" else 4)
                self.assertAlmostEqual(report["economy_drain_reduction_pct"],100/3)
                self.assertNotIn(str(self.root),output.stdout)

    def test_short_and_interrupted_traces_report_partial_results(self):
        for mutate in (lambda r:r.pop(30),lambda r:r[-1].__setitem__(2,"28799.999"),
                       lambda r:r[-1].__setitem__(7,1),lambda r:r[9].__setitem__(7,""),
                       lambda r:r[4].__setitem__(3,r[3][3])):
            path = self.trace(mutate=mutate)
            report = API["analyze"]([path,self.trace("economy")])
            self.assertFalse(report["profiles"]["auto"]["eight_hours_covered"])
            self.assertIsNone(report["economy_drain_reduction_pct"])

    def test_two_points_are_not_eight_hours_of_coverage(self):
        path = self.trace(mutate=lambda r:r.__delitem__(slice(1,-1)))
        proc = self.cli(path)
        self.assertEqual(proc.returncode,1)
        report=json.loads(proc.stdout)
        self.assertIn("auto.sampling_gap",report["comparison_issues"])
        self.assertIsNone(report["profiles"]["auto"]["fps_after_30min"])

    def test_partial_fields_and_charging_never_imply_a_gain(self):
        for index,value in ((4,""),(5,""),(6,""),(8,""),(6,1),(8,61),(4,99)):
            with self.subTest(index=index,value=value):
                auto = self.trace(mutate=lambda r:r[50].__setitem__(index,value))
                report = API["analyze"]([auto,self.trace("economy")])
                self.assertIsNone(report["economy_drain_reduction_pct"])
                self.assertTrue(report["profiles"]["auto"]["eight_hours_covered"])

    def test_invalid_traces_fail_even_with_python_optimized(self):
        for index,value in ((0,"android"),(1,"economy"),(2,"NaN"),(2,"0.000"),(3,-1),
                            (3,2),(4,101),(4,"inf"),(5,4),(6,2),(7,-1),(8,"NaN")):
            with self.subTest(index=index,value=value):
                path = self.trace(mutate=lambda r:r[50].__setitem__(index,value))
                with self.assertRaises(ValueError):
                    API["summarize"](path)
        self.assertEqual(self.cli(path).returncode,2)

    def test_comparison_requires_matched_conditions(self):
        auto=self.trace()
        for index,value in ((4,96),(8,61)):
            def change(rows):
                if index==4:
                    rows[0][index]=value
                else:
                    for row in rows:
                        row[index]=value
            report=API["analyze"]([auto,self.trace("economy",mutate=change)])
            self.assertIn("different_"+("battery_start_pct" if index==4 else "brightness_range_pct"),
                          report["comparison_issues"])
        self.assertEqual(self.cli(auto,auto).returncode,2)
        self.assertEqual(self.cli(auto,self.trace("economy","android")).returncode,2)

    def test_no_measurable_baseline_and_negative_gain(self):
        def flat(rows):
            for row in rows:
                row[4]=95
        auto=self.trace(mutate=flat)
        economy=self.trace("economy")
        report=API["analyze"]([auto,economy])
        self.assertIn("no_measurable_baseline_drain",report["comparison_issues"])
        def slow(rows):
            for i,row in enumerate(rows):
                row[4]=95-i//32
        report=API["analyze"]([self.trace(mutate=slow),economy])
        self.assertLess(report["economy_drain_reduction_pct"],0)

    def test_terminal_sample_and_gap_boundary(self):
        def extra(rows):
            rows.append(rows[-1].copy())
            rows[-1][2]="28800.001"
            rows[1][2]="45.000"
        report=API["summarize"](self.trace(mutate=extra))
        self.assertTrue(report["eight_hours_covered"])
        self.assertEqual(report["max_gap_s"],45)
        row=API["summarize"](self.trace(mutate=lambda r:r[1].__setitem__(2,"45.001")))
        self.assertFalse(row["eight_hours_covered"])

    def test_platform_specific_thermal_range_and_missing_values(self):
        def unknown(rows):
            for row in rows:
                row[4:]=["","","","",""]
        report=API["analyze"]([self.trace("auto","android",unknown)])
        self.assertIsNone(report["profiles"]["auto"]["thermal_peak"])
        self.assertIsNone(report["profiles"]["auto"]["drain_pp_per_hour"])
        path=self.trace("auto","android",lambda r:r[1].__setitem__(5,6))
        self.assertEqual(API["summarize"](path)["thermal_peak"],6)
        with self.assertRaises(ValueError):
            API["summarize"](self.trace("auto","android",lambda r:r[1].__setitem__(5,7)))

    def test_duplicate_header_invalid(self):
        path=self.trace()
        path.write_text(path.read_text().replace("brightness_pct","thermal"))
        self.assertEqual(self.cli(path).returncode,2)


if __name__=="__main__":
    unittest.main()
