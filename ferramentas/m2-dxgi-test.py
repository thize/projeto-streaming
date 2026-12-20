"""Amostras descartáveis. Nenhuma leitura de tela ou de sessão real."""
import hashlib
import json
import re
import runpy
import tempfile
import unittest
from pathlib import Path

api = runpy.run_path(str(Path(__file__).with_name("m2-dxgi.py")))
field = api["field"]
visual = api["inspect_visual"]
mask = ["B...", "BB..", "BWB.", "BWWB", "BWBB"]


def draw(data, x, y, width=350):
    for j, row in enumerate(mask):
        for i, mark in enumerate(row):
            if mark != ".":
                offset = ((y+j)*width+x+i)*3
                data[offset:offset+3] = bytes([255 if mark == "W" else 0])*3


class DXGI(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name)
        self.host = self.path/"host"
        self.client = self.path/"client"
        for side in (self.host, self.client):
            side.mkdir()
            run = dict(side=side.name, requested=60, binary="a"*64, source="desktop",
                       transport="raw", exit=0)
            (side/"run.json").write_text(json.dumps(run))
        (self.client/"stats.json").write_text('{"lost":0,"bytes":20000,"delivered":100}')
        (self.client/"player.log").write_text("decoded=90 presented=81 superseded=9 ready_to_present_ms")
        log, events, phases = [], [], []
        for g, size in enumerate(("350x200", "280x160", "350x200")):
            f = 1+30*g
            gap = 25 if g else 0
            if g:
                log.append("capture_restart=1")
            log.extend([f"capture_output_index={g}", f"source_size={size}", "RAW1 h264_nvenc 350x200",
                        f"gpu_nv12=1 kbps=6000 bframes=0 generation={g} next_frame={f}",
                        f"capture_ready={g} frame={f} gap_ms={gap}.000 input={size} output=350x200"])
            events.append(dict(generation=g, frame=f, gap_ms=gap, input=size, output="350x200"))
            samples = []
            for bar in range(7):
                x = bar*50+20
                data = bytearray(b"".join(bytes(c)*50 for c in api["COLORS"])*64)
                draw(data,x,10)
                (self.path/f"g{g}-b{bar}.rgb").write_bytes(data)
                samples.append(dict(x=x,y=10,sha256=hashlib.sha256(data).hexdigest()))
            phases.append(dict(generation=g,input=size,mask=mask,samples=samples))
        log.append("encoded=90 keyframes=3 encode_mean_ms=1")
        (self.host/"host.log").write_text("\n".join(log), encoding="utf-16")
        (self.host/"capture.json").write_text(json.dumps(events))
        self.report = field(self.host,self.client)
        self.manifest = dict(records_sha256=self.report["records_sha256"], same_output=True,
                             origin="synthetic", phases=phases)

    def inspect(self):
        (self.path/"observations.json").write_text(json.dumps(self.manifest))
        visual(self.report,self.path)

    def test_offline_chart(self):
        html = Path(__file__).with_name("m2-dxgi-bars.html").read_text(encoding="utf-8")
        self.assertIn("default-src 'none'", html)
        self.assertIn("grid-template-columns: repeat(7, 1fr)", html)
        self.assertNotRegex(html, r"(?i)<script|https?://|url\(")
        colors = [bytes.fromhex(c) for c in re.findall(r'<div style="background:#([0-9a-f]{6})">',html)]
        self.assertEqual(colors, list(map(bytes, api["COLORS"])))
        for width in (1280, 1366, 1920, 2560):
            edges = [round(i*width/7) for i in range(8)]
            line = b"".join(c*(edges[i+1]-edges[i]) for i,c in enumerate(colors))
            samples = [dict(x=(edges[i]+edges[i+1])//2,y=15) for i in range(7)]
            for i,pos in enumerate(samples):
                data = bytearray(line*64)
                draw(data,pos["x"],pos["y"],width)
                self.assertEqual(api["strip"](data,width,i,mask,pos["x"],pos["y"],samples),0)

    def test_return_with_new_index(self):
        self.assertNotIn("origin",self.report)
        self.inspect()
        self.assertEqual(self.report["origin"],"synthetic")
        self.assertEqual([m["cursor_positions"] for m in self.report["modes"]],[7]*3)

    def test_rejections(self):
        for path,old,new in [
            (self.client/"run.json","desktop","window"),
            (self.client/"run.json","a"*64,"b"*64),
            (self.client/"stats.json",'"lost":0','"lost":1'),
            (self.client/"player.log","81","80"),
            (self.host/"capture.json",'"frame": 31','"frame": 32'),
            (self.host/"host.log","capture_restart=1",""),
            (self.host/"host.log","capture_restart=1","capture_output_changed=1"),
            (self.host/"host.log","gap_ms=25.000","gap_ms=nan")]:
            with self.subTest(old=old,new=new):
                original = path.read_bytes()
                path.write_text(api["log_text"](original).replace(old,new))
                with self.assertRaises(ValueError):
                    field(self.host,self.client)
                path.write_bytes(original)

    def test_rate_only(self):
        for name in ("host.log","capture.json"):
            path = self.host/name
            path.write_text(api["log_text"](path.read_bytes()).replace("280x160","350x200"))
        with self.assertRaisesRegex(ValueError,"resolução"):
            field(self.host,self.client)

    def test_pixels(self):
        path = self.path/"g1-b0.rgb"
        original = path.read_bytes()
        for case in ("hash","cores","ausente","duplicado"):
            with self.subTest(case=case):
                data = bytearray(original)
                if case == "ausente":
                    data[350*10*3:350*11*3] = data[:350*3]
                elif case == "duplicado":
                    draw(data,70,10)
                else:
                    data[3*(350*2+25)] -= 13
                path.write_bytes(data)
                if case != "hash":
                    self.manifest["phases"][1]["samples"][0]["sha256"] = hashlib.sha256(data).hexdigest()
                with self.assertRaises(ValueError):
                    self.inspect()

    def test_lab(self):
        folder = self.client/"dxgi"
        folder.mkdir()
        with (self.client/"player.log").open("a") as log:
            for g in range(3):
                for bar in range(7):
                    n = 30*g+bar+2
                    log.write(f"\nm2_strip={n}\n")
                    (self.path/f"g{g}-b{bar}.rgb").rename(folder/f"frame-{n}.rgb")
        self.report = field(self.host,self.client)
        api["prepare"](self.report,folder)
        with self.assertRaises(FileExistsError):
            api["prepare"](self.report,folder)
        with self.assertRaises(ValueError):
            visual(self.report,folder)
        self.path = folder
        template = json.loads((folder/"observations.json").read_text())
        template.update(origin="synthetic",same_output=True)
        for phase in template["phases"]:
            phase["mask"] = mask
            for bar,sample in enumerate(phase["samples"]):
                sample.update(x=bar*50+20,y=10)
        self.manifest = template
        self.inspect()
        template["phases"][1]["samples"][0]["frame"] = 1
        with self.assertRaisesRegex(ValueError,"etapa"):
            self.inspect()

    def test_missing_phase(self):
        self.manifest["phases"].pop()
        with self.assertRaises(ValueError):
            self.inspect()


if __name__ == "__main__":
    unittest.main()
