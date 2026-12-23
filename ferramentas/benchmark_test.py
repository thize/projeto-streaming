#!/usr/bin/env python3
"""Unit tests for ferramentas/benchmark.py."""

import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import benchmark  # noqa: E402


SAMPLE_ARTEMIS_LOG = """
00:01:23 - SDL Info (0): Global video stats
----------------------------------------------------------
Incoming frame rate from network: 119.85 FPS
Decoding frame rate: 119.80 FPS
Rendering frame rate: 119.72 FPS
Host processing latency min/max/average: 2.1/6.8/3.4 ms
Frames dropped by your network connection: 0.02%
Frames dropped due to network jitter: 0.05%
Average network latency: 1.8 ms (variance: 0.4 ms)
Average decoding time: 0.92 ms
Average frame queue delay: 0.31 ms
Average rendering time (including monitor V-sync latency): 1.45 ms
"""


class BenchmarkTest(unittest.TestCase):
    def test_parse_artemis_log(self):
        parsed = benchmark.parse_artemis_log(SAMPLE_ARTEMIS_LOG)
        self.assertEqual(parsed["incoming_fps"], 119.85)
        self.assertEqual(parsed["decoding_fps"], 119.8)
        self.assertEqual(parsed["rendering_fps"], 119.72)
        self.assertEqual(parsed["host_min_ms"], 2.1)
        self.assertEqual(parsed["host_max_ms"], 6.8)
        self.assertEqual(parsed["host_avg_ms"], 3.4)
        self.assertEqual(parsed["network_rtt_ms"], 1.8)
        self.assertEqual(parsed["network_var_ms"], 0.4)
        self.assertEqual(parsed["decode_ms"], 0.92)
        self.assertEqual(parsed["queue_ms"], 0.31)
        self.assertEqual(parsed["render_ms"], 1.45)
        self.assertEqual(parsed["network_drop_pct"], 0.02)
        self.assertEqual(parsed["jitter_drop_pct"], 0.05)

    def test_parse_artemis_log_invalid(self):
        with self.assertRaises(ValueError):
            benchmark.parse_artemis_log("no stats here")

    def test_parse_tailremote_stats(self):
        sample = {
            "host": {
                "encoderImplementation": "VideoToolbox HEVC",
                "framesPerSecond": 60,
                "framesEncoded": 120,
                "totalEncodeTime": 0.612,
                "availableOutgoingBitrate": 24000000,
                "networkPath": "direct",
            },
            "client": {
                "framesDecoded": 120,
                "totalDecodeTime": 0.24,
                "currentRoundTripTime": 0.0045,
            },
        }
        parsed = benchmark.parse_tailremote_stats(sample)
        self.assertEqual(parsed["codec"], "VideoToolbox HEVC")
        self.assertEqual(parsed["fps"], 60)
        self.assertAlmostEqual(parsed["encode_ms"], 5.1, places=1)
        self.assertAlmostEqual(parsed["decode_ms"], 2.0, places=1)
        self.assertAlmostEqual(parsed["rtt_ms"], 4.5, places=1)
        self.assertEqual(parsed["bitrate_mbps"], 24.0)
        self.assertEqual(parsed["path"], "direct")

    def test_render_html_contains_data_and_no_cdn(self):
        fake = {
            "generated_at": "2026-12-21T09:00:00-03:00",
            "machine": {"os": "macOS 27.2", "arch": "arm64", "cpu": "Apple M-series", "ram_gb": 16.0},
            "apps": {
                "stream": {"name": "Stream", "size_mb": 7.5, "version": "0.2.0", "arch": "arm64"},
                "artemis": {"name": "Artemis", "size_mb": 85.0, "version": "1.0", "arch": "arm64"},
                "tailremote": {"name": "TailRemote", "size_mb": 1.3, "version": "2.1.0", "arch": "arm64"},
            },
            "stream_loopback": {"available": True, "elapsed_s": 4.0, "frames": 120, "lost": 0, "mbps": 12.3, "rtt_ms": 1.2},
            "profiles": [
                {**benchmark.PROFILES[0], "measured_vt": {"available": True, "encode_ms": 3.4, "achieved_fps": 294.0, "cpu_pct": 42.0, "rss_mb": 90.0, "within_budget": True}},
                {**benchmark.PROFILES[1], "measured_vt": {"available": False, "error": "skip"}},
            ],
            "artemis_imported": benchmark.parse_artemis_log(SAMPLE_ARTEMIS_LOG),
            "tailremote_imported": None,
            "tailremote_live": None,
            "feature_matrix": [{"category": "Vídeo", "feature": "HDR", "stream": "Sim", "artemis": "Sim", "tailremote": "Não"}],
        }
        html = benchmark.render_html(fake)
        self.assertIn("Stream vs Artemis vs TailRemote", html)
        self.assertIn("vtSvg", html)
        self.assertIn("1080p60 H.264", html)
        self.assertNotIn("https://cdn", html)
        self.assertNotIn("http://cdn", html)

    def test_render_html_includes_live_mac_win_section(self):
        fake = {
            "generated_at": "2026-12-21T14:40:00-03:00",
            "machine": {"os": "macOS 27.2", "arch": "arm64", "cpu": "Apple M5", "ram_gb": 24.0},
            "apps": {
                "stream": {"name": "Stream", "size_mb": 7.9, "version": "0.2.0", "arch": "arm64"},
                "artemis": {"name": "Artemis", "size_mb": 159.2, "version": "0.5.6", "arch": "arm64"},
                "tailremote": {"name": "TailRemote", "size_mb": 1.5, "version": "2.2.0", "arch": "arm64"},
            },
            "stream_loopback": {"available": False, "error": "skip"},
            "profiles": [
                {**benchmark.PROFILES[1], "measured_vt": {"available": False, "error": "skip"}},
            ],
            "artemis_imported": None,
            "tailremote_imported": None,
            "tailremote_live": None,
            "live_mac_win": {
                "baseline": {
                    "artemis_apollo": {
                        "hevc_2880x1800_60_warm_yuv444_requested": {
                            "codec": "HEVC Main (4:2:0 fallback)",
                            "fps": 59.96,
                            "rtt_ms": 56.0,
                            "host_avg_ms": 2.1,
                            "decode_avg_ms": 2.55,
                            "queue_avg_ms": 0.01,
                            "render_avg_ms": 1.32,
                            "client_total_ms": 3.88,
                        },
                        "hevc_1920x1080_120": {
                            "fps": 62.73,
                            "rtt_ms": 61.0,
                            "host_avg_ms": 1.8,
                            "decode_avg_ms": 2.07,
                            "queue_avg_ms": 0.01,
                            "render_avg_ms": 1.12,
                            "client_total_ms": 3.20,
                        },
                    },
                    "tailremote_v2_2_0": {
                        "hevc_2880x1800_60": {
                            "encoder": "hevc_mf",
                            "target_bitrate_kbps": 4834,
                            "delta_fps_5s": 20.0,
                            "host_delta_encode_ms": 6.53,
                        }
                    },
                    "stream_baseline_58fa6c9": {
                        "host_capture_standalone": {
                            "hevc_2880x1800_60_420_game": {"encode_mean_ms": 3.44},
                        },
                        "live_mac_win_tailscale": {
                            "hevc_2880x1800_60_420_game": {"rtt_ms_steady": 58.6, "nacks": 1},
                        },
                    },
                },
                "after": {
                    "host_capture_standalone": {
                        "ab2_best_2s": {
                            "hevc_2880x1800_60_420_game": {"steady_mean_ms": 2.68, "encode_p95_ms": 2.82},
                            "hevc_2880x1800_60_444_desktop": {"steady_mean_ms": 4.35, "encode_p95_ms": 4.40},
                            "hevc_1728x1080_120_420_game": {"steady_mean_ms": 1.27, "encode_p95_ms": 1.32},
                        }
                    },
                    "live_mac_win_tailscale": {
                        "hevc_2880x1800_60_420_game": {
                            "decode_avg_ms": 1.87, "queue_avg_ms": 0.10, "render_avg_ms": 1.81,
                            "client_total_ms": 3.78, "render_fps": 60.22, "rtt_ms_steady": 58.6, "lost": 0,
                        },
                        "hevc_2880x1800_60_444_desktop": {
                            "decode_avg_ms": 2.95, "queue_avg_ms": 0.14, "render_avg_ms": 2.06,
                            "client_total_ms": 5.15, "render_fps": 62.88, "rtt_ms_steady": 58.9, "lost": 0,
                        },
                        "hevc_1920x1080_120_420_game": {
                            "decode_avg_ms": 1.16, "queue_avg_ms": 0.06, "render_avg_ms": 0.46,
                            "client_total_ms": 1.67, "render_fps": 60.39, "rtt_ms_steady": 58.0, "lost": 0, "recovered": 4,
                        },
                    },
                },
            },
            "feature_matrix": [],
        }
        html = benchmark.render_html(fake)
        self.assertIn("liveSvg", html)
        self.assertIn("Sessões medidas", html)
        self.assertIn("Medido Mac ↔ Windows", html)
        self.assertIn("1.67", html)
        self.assertNotIn("https://cdn", html)
        self.assertNotIn("http://cdn", html)

    def assert_no_invented_labels(self, html):
        lowered = html.lower()
        for banned in ("radar", "(ref)", "ref ~", "referência"):
            self.assertNotIn(banned, lowered)

    def unmeasured_results(self):
        return {
            "generated_at": "2026-12-21T09:00:00-03:00",
            "machine": {"os": "macOS", "arch": "arm64", "cpu": "Apple", "ram_gb": None},
            "apps": {
                key: {"name": key, "size_mb": None, "version": None, "arch": None}
                for key in ("stream", "artemis", "tailremote")
            },
            "stream_loopback": {"available": False, "error": "skip"},
            "profiles": [{**p, "measured_vt": {"available": False, "error": "skip"}} for p in benchmark.PROFILES],
            "artemis_imported": None,
            "tailremote_imported": None,
            "tailremote_live": None,
            "live_mac_win": None,
            "feature_matrix": benchmark.build_feature_matrix(),
        }

    def test_render_html_without_measurements_has_no_invented_numbers(self):
        html = benchmark.render_html(self.unmeasured_results())
        self.assert_no_invented_labels(html)
        self.assertIn("não medido", html)
        start = html.index('<script id="bench-data"')
        end = html.index("</script>", start)
        outside = html[:start] + html[end:]
        for invented in ("4.2", "2.68", "1.87", "3.44", "5.97", "6.53"):
            if invented == "4.2":
                self.assertNotRegex(outside, r"(?<![0-9.])4\.2(?![0-9])")
            else:
                self.assertNotIn(invented, outside)

    def test_from_results_rebuilds_html_without_touching_results(self):
        stored = self.unmeasured_results()
        stored["radar_axes"] = []
        stored["feature_matrix"] = []
        with tempfile.TemporaryDirectory() as tmp:
            evid = Path(tmp)
            results_path = evid / "results.json"
            results_path.write_text(json.dumps(stored), encoding="utf-8")
            before = results_path.read_bytes()
            out = evid / "benchmark.html"
            with mock.patch.object(benchmark, "EVID_DIR", evid), \
                    mock.patch.object(benchmark, "collect_results", side_effect=AssertionError("mediu")), \
                    contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(benchmark.main(["--from-results", "--output", str(out)]), 0)
            self.assertEqual(results_path.read_bytes(), before)
            html = out.read_text(encoding="utf-8")
            self.assertEqual(html, (evid / "index.html").read_text(encoding="utf-8"))
            self.assertIn("2026-12-21T09:00:00-03:00", html)
            self.assert_no_invented_labels(html)

    def test_checked_in_results_render_without_invented_labels(self):
        stored = json.loads((benchmark.EVID_DIR / "results.json").read_text(encoding="utf-8"))
        self.assertNotIn("radar_axes", stored)
        stored["feature_matrix"] = benchmark.build_feature_matrix()
        self.assert_no_invented_labels(benchmark.render_html(stored))


if __name__ == "__main__":
    unittest.main()
