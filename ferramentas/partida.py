"""Relatório por etapa de uma partida entre dois computadores (C11).

    python ferramentas/partida.py metrics-host-….csv metrics-client-….csv --label lan-1 [--local local.csv]

Os dois CSV são gravados pelo próprio Stream em cada máquina, na pasta de registros. Junte-os depois
da partida. `--local` é a medição de botão até pixel do jogo jogado direto no host, e `--remoto` a mesma
medição pelo Stream (colunas elapsed_s e button_to_pixel_ms, ver m3-field.py). Sem elas o relatório cobre
só o que os programas medem, e diz isso. Nenhum endereço, nome ou caminho entra no resultado.
"""
import argparse
import csv
import json
import statistics
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# (name shown, side, column, meaning)
STAGES = (
    ("Captura e encode", "host", "capture_enc_ms", "média de cada segundo"),
    ("Captura e encode, pior quadro", "host", "capture_enc_max_ms", "pior de cada segundo"),
    ("Envio de um quadro", "host", "p_send_avg_ms", "média de cada segundo"),
    ("Envio, pior quadro", "host", "p_send_max_ms", "pior de cada segundo"),
    ("Ida e volta da rede", "client", "rtt_ms", "valor de cada segundo"),
    ("Fila de vídeo no cliente (quadros)", "client", "queue_max", "pior de cada segundo"),
)


def rows(path):
    with open(path, encoding="utf-8-sig", newline="") as stream:
        out = []
        for row in csv.DictReader(stream):
            try:
                out.append({k: float(v) if v not in ("", None) else None for k, v in row.items() if k})
            except ValueError:
                continue  # the last line may be cut when the process is killed
    if not out or "elapsed_s" not in out[0]:
        raise SystemExit(f"{Path(path).name}: não é um CSV de métricas do Stream")
    return out


def spread(values):
    values = sorted(v for v in values if v is not None)
    if not values:
        return None
    pick = lambda p: values[min(len(values) - 1, int(p * len(values)))]
    return dict(p50=round(pick(.5), 2), p95=round(pick(.95), 2), p99=round(pick(.99), 2), max=round(values[-1], 2), n=len(values))


def interruptions(client):
    """Whole seconds without a single frame, after the first picture and before the last."""
    flow = [r["delivered"] or 0 for r in client]
    alive = [i for i, v in enumerate(flow) if v]
    if not alive:
        return []
    found, start = [], None
    for i in range(alive[0], alive[-1] + 1):
        if flow[i] == 0 and start is None:
            start = i
        elif flow[i] and start is not None:
            found.append(dict(at_s=round(client[start]["elapsed_s"]), seconds=round(client[i]["elapsed_s"] - client[start]["elapsed_s"], 1)))
            start = None
    return found


def reaction(path):
    with open(path, encoding="utf-8-sig", newline="") as stream:
        values = [float(r["button_to_pixel_ms"]) for r in csv.DictReader(stream)]
    return values


def report(host, client, local=None, remote=None):
    total = lambda side, key: int(sum(r.get(key) or 0 for r in side))
    delivered, lost = total(client, "delivered"), total(client, "lost")
    cuts = interruptions(client)
    out = dict(
        minutes=round(client[-1]["elapsed_s"] / 60, 1),
        stages=[dict(stage=name, side=side, meaning=meaning, **(spread(r.get(key) for r in (host if side == "host" else client)) or {}))
                for name, side, key, meaning in STAGES],
        delivery=dict(delivered=delivered, lost=lost, recovered=total(client, "recovered"), late=total(client, "late"),
                      lost_percent=round(100 * lost / max(1, delivered + lost), 3), dropped_by_host=total(host, "dropped_frames"),
                      keyframes_requested=total(client, "idr_sent"), sound_lost=total(client, "sound_lost"),
                      video_kbps=spread(r.get("video_kbps") for r in client)),
        interruptions=cuts,
    )
    if local and remote:
        base, over = statistics.median(local), statistics.median(remote)
        out["reaction_ms"] = dict(local=spread(local), remote=spread(remote), added_median=round(over - base, 2))
    limits = ["As etapas vêm de relógios de máquinas diferentes: somá-las não dá o atraso total."]
    if "reaction_ms" not in out:
        limits.append("Sem medição de botão até pixel, então não há comparação com o jogo local.")
    if not any(r.get("capture_enc_ms") is not None for r in host):
        limits.append("O host não informou o tempo de captura e encode.")
    if out["minutes"] < 30:
        limits.append("Menos de 30 minutos: não serve de aceite para estabilidade.")
    if not cuts:
        limits.append("Nenhuma interrupção aconteceu, então a retomada não foi exercitada.")
    out["limits"] = limits
    return out


def markdown(label, data):
    number = lambda v: "—" if v is None else f"{v:g}".replace(".", ",")
    lines = [f"# Partida {label}", "", f"{number(data['minutes'])} minutos.", "",
             "| Etapa | Onde | P50 | P95 | P99 | Pior | Medida |", "|---|---|---:|---:|---:|---:|---|"]
    lines += [f"| {s['stage']} | {'Host' if s['side'] == 'host' else 'Cliente'} | " +
              " | ".join(number(s.get(k)) for k in ("p50", "p95", "p99", "max")) + f" | {s['meaning']} |" for s in data["stages"]]
    d = data["delivery"]
    lines += ["", f"Entrega: {d['delivered']} blocos, {d['lost']} perdidos ({number(d['lost_percent'])}%), {d['recovered']} recuperados, "
              f"{d['late']} atrasados. O host descartou {d['dropped_by_host']} quadros e o cliente pediu {d['keyframes_requested']} quadros-chave."]
    if cuts := data["interruptions"]:
        lines += ["", "Interrupções: " + "; ".join(f"aos {c['at_s']} s por {number(c['seconds'])} s" for c in cuts) + "."]
    if r := data.get("reaction_ms"):
        lines += ["", f"Botão até pixel: mediana de {number(r['local']['p50'])} ms no jogo local e {number(r['remote']['p50'])} ms pelo Stream, "
                  f"{number(r['added_median'])} ms a mais."]
    return "\n".join(lines + ["", "Limites:", *(f"- {text}" for text in data["limits"]), ""])


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("host")
    parser.add_argument("client")
    parser.add_argument("--label", default="partida")
    parser.add_argument("--local")
    parser.add_argument("--remoto")
    args = parser.parse_args()
    if bool(args.local) != bool(args.remoto):
        parser.error("--local e --remoto andam juntos")
    if not args.label.replace("-", "").replace("_", "").isalnum():
        parser.error("--label aceita letras, números, - e _")
    data = report(rows(args.host), rows(args.client), args.local and reaction(args.local), args.remoto and reaction(args.remoto))
    out = ROOT / "evidencias/partidas"
    out.mkdir(parents=True, exist_ok=True)
    (out / f"{args.label}.json").write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    (out / f"{args.label}.md").write_text(markdown(args.label, data), encoding="utf-8")
    print(f"evidencias/partidas/{args.label}.md")


if __name__ == "__main__":
    main()
