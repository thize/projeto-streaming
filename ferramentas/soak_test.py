"""Confere o julgamento de tendência do soak.py com séries inventadas."""
import runpy
import unittest
from pathlib import Path

API = runpy.run_path(str(Path(__file__).with_name("soak.py")))
MIB = 2**20


def series(hours, memory, handles=lambda t: 300):
    return [(t, memory(t), handles(t)) for t in range(0, hours * 3600, 10)]


class Trend(unittest.TestCase):
    def test_flat_with_spikes_is_not_a_leak(self):
        got = API["trend"](series(3, lambda t: 200 * MIB + (80 * MIB if t % 1000 == 0 else (t % 70) * 1000)), 600)
        self.assertTrue(got["judged"])
        self.assertFalse(got["leaking"])

    def test_steady_growth_is_a_leak(self):
        got = API["trend"](series(3, lambda t: 200 * MIB + t * 2000), 600)
        self.assertTrue(got["leaking"])
        self.assertAlmostEqual(got["rss_mib_per_day"], 2000 * 86400 / MIB, delta=1)

    def test_warmup_growth_does_not_count(self):
        got = API["trend"](series(3, lambda t: 100 * MIB + min(t, 600) * 100_000), 600)
        self.assertFalse(got["leaking"])

    def test_short_run_is_not_judged(self):
        got = API["trend"](series(1, lambda t: 200 * MIB + t * 9000)[:200], 600)
        self.assertFalse(got["judged"] or got.get("leaking", False))
        self.assertEqual(API["trend"]([], 1), {"judged": False})

    def test_handles(self):
        got = API["trend"](series(2, lambda t: 200 * MIB, lambda t: 300 + t // 100), 600)
        self.assertGreater(got["handles_per_day"], 800)


if __name__ == "__main__":
    unittest.main()
