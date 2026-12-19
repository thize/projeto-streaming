"""Synthetic fixtures only. No field or device results are produced here."""
import csv
import json
import random
import runpy
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

tool = Path(__file__).with_name("m3-field.py")
api = runpy.run_path(str(tool))


class FieldReport(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.base = Path(folder.name)

    def trace(self, name, count=1001, span=28800, offset=0, reverse=False, bad=None):
        path = self.base/name
        with path.open("w", encoding="utf-8-sig", newline="") as stream:
            writer = csv.writer(stream)
            writer.writerow(("elapsed_s", "button_to_pixel_ms", "av_delta_ms", "sample_id"))
            for i in range(count):
                key = count-i-1 if reverse else i
                row = [span*i/(count-1), 7+key%11+offset, -2, key]
                if bad and i == count-1:
                    row[bad[0]] = bad[1]
                writer.writerow(row)
        return path

    def test_pair_by_id_and_negative_differences(self):
        local = api["read_trace"](self.trace("base", reverse=True), True)
        for offset in (12, -4):
            r = api["analyze"](self.trace("case", offset=offset), local, True, "1080p60")
            self.assertEqual(r["paired_delta_ms"]["p99"], offset)
            self.assertEqual(r["paired_delta_ms"]["p95_margin_ms"], 0)
            self.assertEqual(r["added_p50_ms"], offset)
            self.assertTrue(r["reference"]["median_below_limit"])
            self.assertEqual(r["av_p95"], 2)
            self.assertTrue(r["eight_hour_span"])

    def test_bad_measurements(self):
        for bad in ((0,0), (0,"nan"), (1,-1), (1,"inf"), (2,"nan"), (3,0), (3,"")):
            with self.assertRaises(ValueError):
                api["read_trace"](self.trace("bad", bad=bad), True)
        with self.assertRaises(ValueError):
            api["read_trace"](self.trace("small", count=199), False)
        local = api["read_trace"](self.trace("base"), True)
        with self.assertRaises(ValueError):
            api["analyze"](self.trace("case", bad=(3,"different")), local, True)

    def test_percentile_intervals_match_literal_block_resampling(self):
        x = [i*i%431 for i in range(1001)]
        r = api["distribution"](x)
        blocks = [x[i:i+31] for i in range(0,len(x),31)]
        rng = random.Random(42)
        draws = {p:[] for p in (50,95,99)}
        for _ in range(500):
            sample = sorted(v for b in rng.choices(blocks,k=len(blocks)) for v in b)
            for p in draws:
                draws[p].append(sample[(len(sample)*p-1)//100])
        for p, values in draws.items():
            expected = sorted(values)
            self.assertEqual(r[f"p{p}_interval"],[expected[12],expected[487]])

    def test_optimized_python_keeps_validation(self):
        def run(*args):
            return subprocess.run([sys.executable,"-O",tool,*args], capture_output=True)
        a, b = self.trace("a",count=999), self.trace("b",span=28799)
        result = run(a,b)
        self.assertEqual(result.returncode,1)
        report=json.loads(result.stdout)
        self.assertNotIn("p99",report["lan"])
        self.assertFalse(report["wifi"]["eight_hour_span"])
        self.assertEqual(run(a,b,"--paired").returncode,2)
        self.assertEqual(run(self.trace("c",bad=(0,-1)),b).returncode,2)
        success=run(self.trace("x",offset=1), self.trace("y",offset=5), self.trace("z"),
                    "--paired","--profile","1080p120","--resolution-ms","4.17")
        self.assertEqual(success.returncode,0)
        r=json.loads(success.stdout)
        self.assertEqual(r["wifi"]["instrument_resolution_ms"],4.17)
        self.assertNotIn("sample_id",str(r))


if __name__ == "__main__":
    unittest.main(verbosity=2)

