"""C03 · Verifica registros de campo e faixas RGB24 já existentes, sem acessar a tela."""
import argparse
import hashlib
import json
import math
import re
import sys
from pathlib import Path

COLORS = [(255,255,255), (255,255,0), (0,255,255), (0,255,0),
          (255,0,255), (255,0,0), (0,0,255)]
RGB_LIMIT = 12  # Same per-channel tolerance as m2-capture.py.
HEIGHT = 64
READY = re.compile(r"capture_ready=(\d+) frame=(\d+) gap_ms=(\d+\.\d+) input=(\d+x\d+) output=(\d+x\d+)")
GPU = re.compile(r"gpu_nv12=1 kbps=\d+ bframes=0 generation=(\d+) next_frame=(\d+)(?: yuv444=[01] fps=\d+)?")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique(items):
    obj = dict(items)
    require(len(obj) == len(items), "Campo JSON duplicado")
    return obj


def log_text(raw):
    encoding = "utf-16" if raw.startswith((b"\xff\xfe", b"\xfe\xff")) else "utf-8-sig"
    return raw.decode(encoding)


def parse(raw):
    value = json.loads(log_text(raw), object_pairs_hook=unique)
    require(isinstance(value, (dict,list)), "Estrutura JSON inválida")
    return value


def dimensions(value):
    require(re.fullmatch(r"[1-9]\d{1,4}x[1-9]\d{1,4}", value), "Dimensões inválidas")
    width, height = map(int,value.split("x"))
    require(140 <= width <= 16384 and HEIGHT <= height <= 16384, "Dimensões fora da faixa")
    return width, height


def timeline(log, events):
    require(isinstance(events,list) and events, "Nenhum quadro-chave registrado")
    entries = []
    route = source = encoder = None
    restart = False
    raw = None
    for line in log.splitlines():
        if line.startswith("capture_output_changed="):
            raise ValueError("Identidade da tela alterada")
        if line.startswith("capture_restart="):
            require(re.fullmatch(r"capture_restart=\d+",line), "Reinício inválido")
            restart = True
            route = source = encoder = raw = None
        elif line.startswith("capture_output_index="):
            route = int(line.split("=")[1])
            require(0 <= route < 32, "Índice de saída DXGI inválido")
        elif line.startswith("source_size="):
            source = line.split("=")[1]
        elif line.startswith("RAW1 "):
            require(re.fullmatch(r"RAW1 (h264|hevc|av1)_nvenc \d+x\d+",line), "Encoder inesperado")
            raw = line.split()[2]
        elif line.startswith("gpu_nv12="):
            match = GPU.fullmatch(line)
            require(match, "Conversão NV12 ou geração inválida")
            encoder = tuple(map(int,match.groups()))
        elif line.startswith("capture_ready="):
            match = READY.fullmatch(line)
            require(match, "Evento de captura inválido")
            g, f, gap, size, output = match.groups()
            g, f, gap = int(g), int(f), float(gap)
            require(math.isfinite(gap) and route is not None and source == size and raw == output
                    and encoder == (g,f), "Evento sem rota, formato ou geração correspondente")
            dimensions(size)
            dimensions(output)
            if entries:
                prev = entries[-1]
                require(g>prev["generation"] and f>prev["frame"] and gap>0
                        and output == prev["output"], "Sequência ou tamanho de saída inconsistente")
                require(size == prev["input"] or restart, "Mudança de modo sem reinício da duplicação")
            else:
                require(f == 1 and gap == 0, "Início de captura ausente")
            entries.append(dict(generation=g,frame=f,gap_ms=gap,input=size,output=output,
                                route=route,restarted=restart))
            restart = False
            encoder = None
    require(not restart and len(entries) == len(events), "Captura incompleta ou gerações ausentes")
    for entry, event in zip(entries,events):
        require(isinstance(event,dict) and type(event.get("generation")) is int
                and type(event.get("frame")) is int and type(event.get("gap_ms")) in (int,float)
                and all(event.get(k) == entry[k] for k in ("generation","frame","gap_ms","input","output")),
                "capture.json difere do host.log")
    # A bitrate-only encoder reopen is not evidence of a desktop mode switch.
    changes = [e for i,e in enumerate(entries) if not i or e["input"] != entries[i-1]["input"]]
    require(len(changes)>=3 and changes[-1]["input"] == changes[0]["input"],
            "Falta a troca de resolução ou o retorno à resolução inicial")
    return entries, changes


def positive(obj, key):
    n = obj.get(key)
    require(type(n) is int and n>0, "Contador inválido "+key)
    return n


def field(host, client):
    files = {}
    for side, directory, names in (("host",host,("run.json","capture.json","host.log")),
                                   ("client",client,("run.json","stats.json","player.log"))):
        for name in names:
            files[side+"/"+name] = (directory/name).read_bytes()
    runs = [parse(files[side+"/run.json"]) for side in ("host","client")]
    for side, run in zip(("host","client"),runs):
        require(isinstance(run,dict) and run.get("side")==side and run.get("transport")=="raw"
                and run.get("source")=="desktop" and type(run.get("exit")) is int and run["exit"]==0
                and re.fullmatch("[a-fA-F0-9]{64}",str(run.get("binary",""))),
                "Exige execução desktop RAW1 bem-sucedida nas duas pontas")
        positive(run,"requested")
    require(runs[0]["binary"].lower()==runs[1]["binary"].lower() and runs[0]["requested"]==runs[1]["requested"],
            "Pacotes ou duração solicitada divergentes")
    stats = parse(files["client/stats.json"])
    require(isinstance(stats,dict) and type(stats.get("lost")) is int and stats["lost"]==0,
            "Transporte RAW1 incompleto")
    positive(stats,"delivered")
    positive(stats,"bytes")
    log = log_text(files["host/host.log"])
    entries, changes = timeline(log,parse(files["host/capture.json"]))
    output = log_text(files["client/player.log"])
    sent = re.findall(r"^encoded=(\d+) keyframes=(\d+) ",log,re.M)
    shown = re.findall(r"^decoded=(\d+) presented=(\d+) superseded=(\d+) ",output,re.M)
    require(len(sent)==len(shown)==1, "Resumo único do encoder e do player obrigatório")
    encoded, keys = map(int,sent[0])
    decoded, presented, superseded = map(int,shown[0])
    require(len(entries)<=keys<=encoded and encoded==decoded==presented+superseded
            and presented>0 and encoded>=entries[-1]["frame"], "Contagem de quadros inconsistente")
    hashes = {name:hashlib.sha256(data).hexdigest() for name,data in files.items()}
    frames = [int(n) for n in re.findall(r"^m2_strip=(\d+)\s*$",output,re.M)]
    require(frames == sorted(set(frames)) and all(1<=n<=encoded for n in frames),
            "Sequência de faixas inválida")
    return dict(records_sha256=hashes, modes=changes, generations=len(entries), strip_frames=frames,
                encoded=encoded,presented=presented,superseded=superseded,
                max_capture_gap_ms=max(e["gap_ms"] for e in entries))


def strip(data, width, bar, mask, x, y, samples):
    require(len(data)==width*HEIGHT*3, "Tamanho de faixa RGB24 inválido")
    def pixel(u,v):
        offset = (v*width+u)*3
        return data[offset:offset+3]
    # All seven reference patches must be visible, including the bar under the cursor.
    error = max(abs(a-b) for i,color in enumerate(COLORS)
                for dx in (-1,0,1) for dy in (2,3,4)
                for a,b in zip(pixel((2*i+1)*width//14+dx,dy),color))
    require(error<=RGB_LIMIT,"Barras fora da tolerância RGB")
    require(type(x) is int and type(y) is int and 6<=y<=HEIGHT-len(mask)
            and bar*width//7<=x and x+len(mask[0])<=(bar+1)*width//7,
            "Cursor fora da barra esperada")
    def matches(u, v):
        for j, row in enumerate(mask):
            for i, symbol in enumerate(row):
                rgb = pixel(u+i, v+j)
                if (symbol == "B" and max(rgb)>80) or (symbol == "W" and min(rgb)<175):
                    return False
        return True

    require(matches(x,y), "Cursor ausente ou incompatível com a referência")
    for k, sample in enumerate(samples):
        if k != bar:
            require(not matches(sample["x"],sample["y"]), "Cursor duplicado em outra barra")
    return error


def prepare(report, folder):
    phases = []
    frames = report["strip_frames"]
    for i, mode in enumerate(report["modes"]):
        stop = (report["modes"][i+1]["frame"] if i+1<len(report["modes"])
                else report["encoded"]+1)
        selected = [n for n in frames if mode["frame"]<=n<stop]
        require(len(selected)==7, "Registre exatamente sete faixas por etapa")
        samples = []
        for frame in selected:
            data = (folder/f"frame-{frame}.rgb").read_bytes()
            require(len(data)==dimensions(mode["output"])[0]*HEIGHT*3, "Faixa truncada")
            samples.append(dict(frame=frame,sha256=hashlib.sha256(data).hexdigest(),x=None,y=None))
        phases.append(dict(generation=mode["generation"],input=mode["input"],mask=[],samples=samples))
    template = dict(records_sha256=report["records_sha256"],origin=None,same_output=None,phases=phases)
    with (folder/"observations.json").open("x", encoding="utf-8") as dest:
        json.dump(template,dest,indent=2)


def inspect_visual(report, folder):
    manifest=parse((folder/"observations.json").read_bytes())
    require(isinstance(manifest,dict) and manifest.get("records_sha256")==report["records_sha256"],
            "Amostras não correspondem aos registros")
    require(manifest.get("origin") in ("synthetic","physical"), "Origem das amostras ausente")
    require(manifest.get("same_output") is True, "A mesma saída física não foi confirmada")
    phases=manifest.get("phases")
    require(isinstance(phases,list) and len(phases)==len(report["modes"]), "Faltam etapas da troca de modo")
    frames = report["strip_frames"]
    require(not frames or len(frames)==7*len(phases), "Quantidade de faixas divergente")
    for idx,(phase,mode) in enumerate(zip(phases,report["modes"])):
        require(isinstance(phase,dict) and type(phase.get("generation")) is int and
                phase["generation"]==mode["generation"] and phase.get("input")==mode["input"],
                "Etapa visual divergente do host")
        mask=phase.get("mask")
        require(isinstance(mask,list) and 3<=len(mask)<=48 and all(isinstance(row,str)
                and re.fullmatch(r"[BW.]{3,48}",row) and len(row)==len(mask[0]) for row in mask)
                and all("".join(mask).count(c)>=4 for c in "BW"),"Máscara do cursor inválida")
        samples=phase.get("samples")
        require(isinstance(samples,list) and len(samples)==7,"Exige uma amostra em cada barra")
        width,_=dimensions(mode["output"])
        fingerprints=set()
        errors=[]
        for sample in samples:
            require(isinstance(sample,dict) and type(sample.get("x")) is int and
                    type(sample.get("y")) is int and 0<=sample["x"]<=width-len(mask[0])
                    and 6<=sample["y"]<=HEIGHT-len(mask), "Posição inválida")
        for bar,sample in enumerate(samples):
            name=f'g{mode["generation"]}-b{bar}.rgb'
            if frames:
                frame = frames[idx*7+bar]
                require(sample.get("frame")==frame and frame>=mode["frame"] and
                        (idx+1==len(phases) or frame<report["modes"][idx+1]["frame"]),
                        "Faixa fora da etapa registrada")
                name = f"frame-{frame}.rgb"
            data=(folder/name).read_bytes()
            digest=hashlib.sha256(data).hexdigest()
            require(sample.get("sha256")==digest and digest not in fingerprints,
                    "Faixa repetida ou hash incorreto")
            fingerprints.add(digest)
            errors.append(strip(data,width,bar,mask,sample.get("x"),sample.get("y"),samples))
        mode.update(max_rgb_error=max(errors),cursor_positions=len(errors))
    report["origin"]=manifest["origin"]


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host",type=Path)
    parser.add_argument("client",type=Path)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--visual",type=Path)
    group.add_argument("--prepare",action="store_true",help="Cria modelo em CLIENT/dxgi")
    args=parser.parse_args()
    try:
        report=field(args.host,args.client)
        if args.prepare:
            prepare(report,args.client/"dxgi")
        if args.visual:
            inspect_visual(report,args.visual)
    except (ValueError, OSError, OverflowError) as exc:
        parser.error(str(exc))
    report["visual_checked"]=bool(args.visual)
    report["scope"]="Verificação offline. Origem e associação visual declaradas pelo operador. Sem homologação automática."
    print(json.dumps(report,ensure_ascii=False,allow_nan=False,indent=2))
    return 0 if args.visual else 1


if __name__=="__main__":
    sys.exit(main())
