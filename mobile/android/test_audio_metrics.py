import unittest
from audio_metrics import audio_metrics

LOG = """Oboe frames=50 queueDrops=18 shortWrites=3 AudioTrack frames=20 recovered=4 invalidated=2 audioPriority=true focusMs=30 openedMs=34 firstWriteMs=40 dropsBeforeWrite=10 dropsAfterWrite=8
Video=H.264 frames=300 queueDrops=0
Hidden video=0 pausedPCM=7 resumedPCM=0
Received PCM=100 signal=100"""


class Accounting(unittest.TestCase):
    def test_both_outputs(self):
        metrics = audio_metrics(LOG)
        self.assertEqual(metrics["queueDrops"], 18)
        self.assertEqual(metrics["track"], 20)
        self.assertEqual(metrics["oboe"], 50)

    def test_missing_legacy_counters(self):
        self.assertIsNone(audio_metrics("Oboe frames=50 queueDrops=18"))

    def test_inconsistent(self):
        for old, new in [("BeforeWrite=10","BeforeWrite=9"), ("firstWriteMs=40","firstWriteMs=33"),
                         ("PCM=100","PCM=99"), ("recovered=4","recovered=71")]:
            with self.subTest(field=old), self.assertRaises(AssertionError):
                audio_metrics(LOG.replace(old, new))


if __name__ == "__main__":
    unittest.main()
