"""Synthetic, isolated soak-report fixtures. No processes under test are launched."""
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("soak-report.py")
report = runpy.run_path(str(SCRIPT))["report"]
SECRET = "SENSITIVE_TEST_ONLY"
CSV = """seconds,rss_bytes,load_1m,sample_gap_s
0.0,1024,2.0,0.0
1.0,2048,3.0,1.0
4.0,1536,3.5,3.0
"""


def stats(n):
    return dict(delivered=n, recovered=0, lost=0, late=0, bytes=n*1000, nacks=0)


def line(n, rtt):
    fields = ", ".join(f"{k}: {v}" for k,v in stats(n).items())
    return f"{n*1000} ms RTT {rtt} Stats {{ {fields} }}\n"


class Soak(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)/"soak-5-30"
        self.root.mkdir()
        self.memory = self.root/"memory.csv"
        self.verify = self.root/"verify.log"
        self.result = self.root/"result.json"
        self.failed = self.root/"failure.json"
        self.memory.write_text(CSV)
        self.verify.write_text(SECRET+"\n"+line(1,"1500µs")+line(2,"300000ns")+line(5,"0.002s"))
        self.snapshot = dict(seconds=5, fps=30, elapsed=5.2, sha256="b"*64,
                             samples=3, peak_rss_bytes=2048)

    def test_partial_full_time_unproven(self):
        self.verify.write_text(self.verify.read_text()+"6000 ms RTT 12")
        self.memory.write_text(CSV+"5.0,23")
        data = report(self.root)
        self.assertEqual(data["status"], "partial")
        self.assertEqual(data["progress_pct"],100)
        self.assertIsNone(data["sha256"])
        self.assertNotIn(SECRET,json.dumps(data))
        self.assertEqual(data["memory"]["delta_bytes"],512)
        self.assertEqual(data["memory"]["load_1m"]["max"],3.5)
        self.assertEqual(data["memory"]["gaps"]["over_twice_period"],1)
        self.assertEqual(data["transport"]["gaps"]["max_s"],3)
        self.assertEqual(data["transport"]["rtt_ms"],
                         dict(min=.3,max=2,p50=1.5,p95=2,p99=2))

    def test_loss_and_late(self):
        self.verify.write_text(line(3,"1ms").replace("lost: 0","lost: 1").replace("late: 0","late: 2"))
        data = report(self.root)["transport"]
        self.assertEqual(data["loss_pct"],25)
        self.assertEqual(data["counters"]["late"],2)

    def test_completed(self):
        self.result.write_text(json.dumps(dict(self.snapshot,stats=stats(6))))
        data = report(self.root)
        self.assertEqual(data["status"],"completed")
        self.assertEqual(data["sha256"],"b"*64)
        self.assertEqual(data["transport"]["counters"]["delivered"],6)
        self.assertEqual(data["transport"]["tail_gap_s"],.2)

    def test_failure_without_samples(self):
        self.memory.unlink()
        self.verify.unlink()
        self.failed.write_text(json.dumps(dict(self.snapshot,sha256=None,elapsed=0,samples=0,
                                               peak_rss_bytes=0,error=SECRET,exit_codes=[],load_1m=1)))
        data = report(self.root)
        self.assertEqual(data["status"],"failed")
        self.assertNotIn(SECRET,json.dumps(data))
        self.assertIsNone(data["transport"]["loss_pct"])

    def test_bad_final(self):
        for patch in [dict(seconds=7),dict(fps=60),dict(samples=4),dict(peak_rss_bytes=3000),
                      dict(elapsed=2),dict(sha256=None),dict(stats=stats(4)),
                      dict(stats=dict(stats(6),lost=1)),dict(stats=dict(stats(6),bytes=True))]:
            with self.subTest(patch=patch), self.assertRaises(ValueError):
                data = dict(self.snapshot,stats=stats(6))
                data.update(patch)
                self.result.write_text(json.dumps(data))
                report(self.root)

    def test_conflicting_results(self):
        self.result.write_text(json.dumps(dict(self.snapshot,stats=stats(6))))
        self.failed.write_text("{}")
        with self.assertRaises(ValueError):
            report(self.root)

    def test_bad_timeline(self):
        for raw in [CSV.replace("4.0,","1.0,"),CSV.replace("3.5,3.0","3.5,1.0"),
                    CSV.replace("2048","-1"), CSV.replace("3.5","NaN")]:
            self.memory.write_text(raw)
            with self.assertRaises(ValueError):
                report(self.root)
        self.memory.write_text(CSV)
        for raw in [line(2,"1ms")*2, line(1,"1ms")+line(2,"1ms").replace("2000,","5,"),
                    line(1,"nan"),line(2,"1ms")+line(1,"1ms")]:
            self.verify.write_text(raw)
            with self.assertRaises(ValueError):
                report(self.root)

    def test_no_error_echo(self):
        self.memory.write_text(CSV+SECRET+"\n")
        cli = subprocess.run([sys.executable,str(SCRIPT),str(self.root)],capture_output=True,text=True)
        self.assertEqual(cli.returncode,2)
        self.assertEqual(json.loads(cli.stdout),dict(status="invalid"))
        self.assertEqual(cli.stderr,"")

    def test_no_stream_yet(self):
        self.verify.write_text(SECRET+"\n")
        self.assertIsNone(report(self.root)["transport"]["rtt_ms"])
        self.memory.unlink()
        with self.assertRaises(ValueError):
            report(self.root)


if __name__ == "__main__":
    unittest.main()
