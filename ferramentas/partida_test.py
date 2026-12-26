"""Séries inventadas para o relatório de partida."""
import runpy
import tempfile
import unittest
from pathlib import Path

API = runpy.run_path(str(Path(__file__).with_name("partida.py")))


def host(seconds, **extra):
    return [dict(elapsed_s=float(i), capture_enc_ms=3.0 + i % 2, capture_enc_max_ms=6.0, p_send_avg_ms=1.0, p_send_max_ms=4.0,
                 dropped_frames=0.0, **extra) for i in range(seconds)]


def client(seconds, dead=()):
    return [dict(elapsed_s=float(i), rtt_ms=2.0, queue_max=1.0, delivered=0.0 if i in dead or i < 2 else 60.0, lost=0.0,
                 recovered=1.0, late=0.0, idr_sent=0.0, sound_lost=0.0, video_kbps=9000.0) for i in range(seconds)]


class Match(unittest.TestCase):
    def test_interruption_is_found_and_startup_is_not_one(self):
        data = API["report"](host(100), client(100, range(40, 50)))
        self.assertEqual(data["interruptions"], [dict(at_s=40, seconds=10.0)])
        self.assertFalse(any("retomada" in text for text in data["limits"]))
        self.assertTrue(any("30 minutos" in text for text in data["limits"]))
        self.assertIn("aos 40 s por 10 s", API["markdown"]("x", data))

    def test_stage_percentiles(self):
        data = API["report"](host(2000), client(2000))
        stage = data["stages"][0]
        self.assertEqual((stage["p50"], stage["p95"], stage["n"]), (4.0, 4.0, 2000))
        self.assertFalse(any("30 minutos" in text for text in data["limits"]))

    def test_comparison_needs_both_measurements(self):
        self.assertNotIn("reaction_ms", API["report"](host(10), client(10), [20.0], None))
        data = API["report"](host(10), client(10), [20.0, 21.0, 22.0], [30.0, 31.0, 32.0])
        self.assertEqual(data["reaction_ms"]["added_median"], 10.0)
        self.assertIn("10 ms a mais", API["markdown"]("x", data))

    def test_missing_host_capture_and_cut_line(self):
        rows = [dict(r, capture_enc_ms=None, capture_enc_max_ms=None) for r in host(10)]
        data = API["report"](rows, client(10))
        self.assertTrue(any("captura e encode" in text for text in data["limits"]))
        self.assertIn("—", API["markdown"]("x", data))
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "m.csv"
            path.write_text("unix_ms,elapsed_s,rtt_ms\n1,1.0,\n2,2.0,3.5\n3,x")
            self.assertEqual([r["rtt_ms"] for r in API["rows"](path)], [None, 3.5])


if __name__ == "__main__":
    unittest.main()
