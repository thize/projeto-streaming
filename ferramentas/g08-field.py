"""G08 · Analisa localmente um CSV de sessão ou compara os perfis do mesmo aparelho."""
import argparse
import csv
import json
import re
import sys
from dataclasses import dataclass
from pathlib import Path

COLUMNS = "platform,profile,elapsed_s,frames,battery_pct,thermal,charging,interruptions,brightness_pct".split(",")
THERMAL_MAX = {"ios": 3, "android": 6}
HOURS_8 = 28_800_000
WARMUP = 1_800_000
# Half a nominal sampling interval of scheduling slack. Never impute a missing reading.
MAX_GAP = 45_000


@dataclass(frozen=True)
class Sample:
    ms: int
    frames: int
    battery: float | None
    thermal: int | None
    charging: int | None
    interruptions: int | None
    brightness: float | None


def integer(value, maximum=2**63-1):
    if not re.fullmatch(r"[0-9]{1,19}", value) or int(value) > maximum:
        raise ValueError("contador ou estado fora da faixa")
    return int(value)


def percent(value):
    if not re.fullmatch(r"[0-9]{1,3}(?:\.[0-9]+)?", value) or float(value) > 100:
        raise ValueError("percentual fora da faixa")
    return float(value)


def parse(values, platform):
    elapsed, frames, battery, thermal, charging, interruptions, brightness = values
    if not re.fullmatch(r"[0-9]{1,12}(?:\.[0-9]{1,3})?", elapsed):
        raise ValueError("tempo inválido")
    whole, _, fraction = elapsed.partition(".")
    return Sample(int(whole)*1000 + int(fraction.ljust(3, "0")), integer(frames),
                  percent(battery) if battery else None,
                  integer(thermal, THERMAL_MAX[platform]) if thermal else None,
                  integer(charging, 1) if charging else None,
                  integer(interruptions) if interruptions else None,
                  percent(brightness) if brightness else None)


def read_trace(path):
    rows = []
    identity = None
    last_interruptions = 0
    with Path(path).open(encoding="utf-8-sig", newline="") as fp:
        reader = csv.reader(fp, strict=True)
        if next(reader, None) != COLUMNS:
            raise ValueError("Cabeçalho esperado " + ",".join(COLUMNS))
        for line in reader:
            if len(line) != len(COLUMNS):
                raise ValueError(f"Linha {reader.line_num} com número incorreto de campos")
            platform, profile = line[:2]
            if platform not in THERMAL_MAX or profile not in ("auto", "economy"):
                raise ValueError(f"Plataforma ou perfil inválido na linha {reader.line_num}")
            if identity and identity != (platform, profile):
                raise ValueError("Não misture plataformas ou perfis em uma sessão")
            identity = platform, profile
            try:
                sample = parse(line[2:], platform)
                if rows and (sample.ms <= rows[-1].ms or sample.frames < rows[-1].frames):
                    raise ValueError("relógio ou contador de quadros reiniciado")
                if sample.interruptions is not None:
                    if sample.interruptions < last_interruptions:
                        raise ValueError("contador de interrupções reiniciado")
                    last_interruptions = sample.interruptions
            except ValueError as exc:
                raise ValueError(f"Linha {reader.line_num} com {exc}") from exc
            rows.append(sample)
    if len(rows) < 2:
        raise ValueError("Exige ao menos duas amostras da mesma sessão")
    return identity[0], identity[1], rows


def summarize(path):
    platform, profile, rows = read_trace(path)
    start, end = rows[0], rows[-1]
    duration = end.ms-start.ms
    intervals = list(zip(rows, rows[1:]))
    gaps = [b.ms-a.ms for a,b in intervals]
    after = next((a for a,b in intervals if a.ms-start.ms >= WARMUP), None)
    levels = [r.thermal for r in rows if r.thermal is not None]
    brightness = [r.brightness for r in rows if r.brightness is not None]
    missing = {field: sum(getattr(r,field) is None for r in rows)
               for field in ("battery","thermal","charging","interruptions","brightness")}
    duration_issues = []
    if duration < HOURS_8:
        duration_issues.append("shorter_than_8h")
    if max(gaps) > MAX_GAP:
        duration_issues.append("sampling_gap")
    if missing["interruptions"] or end.interruptions:
        duration_issues.append("unknown_or_interrupted_session")
    # A terminal sample can arrive just milliseconds after the periodic one.
    # Only a full nominal interval without counter progress is a stalled interval.
    last_progress = start
    for row in rows[1:]:
        if row.frames != last_progress.frames:
            last_progress = row
        elif row.ms-last_progress.ms >= 30_000:
            duration_issues.append("interval_without_frames")
            break
    battery_issues = []
    if missing["battery"]:
        battery_issues.append("battery_unavailable")
    elif any(b.battery > a.battery for a,b in intervals):
        battery_issues.append("battery_increased")
    if missing["charging"] or any(r.charging for r in rows):
        battery_issues.append("unknown_or_external_power")
    change = None if battery_issues else start.battery-end.battery
    # Only the sampled ordinal state is reported. No conversion to degrees.
    return dict(platform=platform, profile=profile, samples=len(rows), duration_s=duration/1000,
                max_gap_s=max(gaps)/1000, gaps_over_limit=sum(g>MAX_GAP for g in gaps),
                interruptions=end.interruptions, eight_hours_covered=not duration_issues,
                duration_issues=duration_issues, missing_samples=missing,
                frames=end.frames-start.frames, fps=(end.frames-start.frames)*1000/duration,
                sustained_window_s=(end.ms-after.ms)/1000 if after else 0,
                fps_after_30min=(end.frames-after.frames)*1000/(end.ms-after.ms) if after else None,
                battery_start_pct=start.battery, battery_end_pct=end.battery,
                drain_pp_per_hour=change*3600000/duration if change is not None else None,
                battery_issues=battery_issues, brightness_range_pct=[min(brightness),max(brightness)] if brightness else None,
                thermal_peak=max(levels,default=None),
                thermal_samples_by_level={str(i):levels.count(i) for i in range(THERMAL_MAX[platform]+1)})


def analyze(paths):
    reports = [summarize(path) for path in paths]
    profiles = {r["profile"]:r for r in reports}
    if len(profiles) != len(reports) or len({r["platform"] for r in reports}) != 1:
        raise ValueError("Use perfis distintos da mesma plataforma")
    issues = []
    for name,r in profiles.items():
        issues.extend(name+"."+item for item in r["duration_issues"]+r["battery_issues"])
        if r["missing_samples"]["thermal"]:
            issues.append(name+".thermal_unavailable")
        if r["missing_samples"]["brightness"] or len(set(r["brightness_range_pct"])) != 1:
            issues.append(name+".brightness_unknown_or_variable")
    if len(profiles) != 2:
        issues.append("missing_profile")
    else:
        auto, economy = profiles["auto"], profiles["economy"]
        for field in ("brightness_range_pct","battery_start_pct"):
            if auto[field] != economy[field]:
                issues.append("different_"+field)
        if auto["drain_pp_per_hour"] == 0:
            issues.append("no_measurable_baseline_drain")
    gain = None
    if not issues:
        gain = (1-economy["drain_pp_per_hour"]/auto["drain_pp_per_hour"])*100
    return dict(profiles=profiles, comparison_issues=issues, economy_drain_reduction_pct=gain,
                nominal_interval_s=30, max_gap_allowed_s=MAX_GAP/1000, required_s=HOURS_8/1000,
                limitations="FPS de quadros distintos concluídos pelo Metal no iOS atual e envios ao renderizador no Android e em versões anteriores do iOS. Níveis térmicos ordinais. Consumo em pontos percentuais por hora. "
                "Amostras não comprovam continuidade entre leituras, entrada física, temperatura em °C ou energia em Wh. "
                "Aparelho, cena e rede declarados pelo operador. Sem homologação automática.")


def label(value):
    if not value.strip() or len(value)>100 or not value.isprintable():
        raise argparse.ArgumentTypeError("Use um rótulo curto sem identificadores pessoais")
    return value.strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__,
        epilog="Um arquivo por sessão. Use a mesma cena, rede, carga inicial e brilho. "
               "Saídas 0 para comparação disponível, 1 para dados parciais e 2 para entrada inválida.")
    parser.add_argument("csv",type=Path)
    parser.add_argument("other",nargs="?",type=Path)
    parser.add_argument("--device",type=label,required=True,help="modelo ou apelido local, sem número de série")
    parser.add_argument("--scene",type=label,required=True,help="mesma cena e ajustes de vídeo")
    parser.add_argument("--network",type=label,required=True,help="tipo de conexão, sem IP ou SSID")
    args=parser.parse_args()
    try:
        report=analyze([args.csv,args.other] if args.other else [args.csv])
    except (ValueError,OSError,csv.Error) as exc:
        parser.error(str(exc))
    report.update(device=args.device,scene=args.scene,network=args.network)
    print(json.dumps(report,ensure_ascii=False,allow_nan=False,indent=2))
    return int(bool(report["comparison_issues"]))


if __name__=="__main__":
    sys.exit(main())
