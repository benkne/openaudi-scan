"""Builds assets/obdb/signals.tsv from the OBDb signal sets for Audi (https://github.com/OBDb).

    python tools/import_obdb.py <folder for the downloads>

Needs git and Python 3.9 or newer, nothing else. The data is licensed CC BY-SA 4.0, and so
are the files written here; see assets/obdb/README.md. Every signal is decoded for all
recorded answers of real cars that OBDb publishes, and compared with the values given there.
"""
import collections
import io
import json
import os
import re
import subprocess
import sys
import tarfile

REPOS = """Audi Audi-A1 Audi-A3 Audi-A3-e-tron Audi-A4 Audi-A5 Audi-A6 Audi-A7 Audi-Q2 Audi-Q3 Audi-Q4-e-tron Audi-Q5
Audi-Q7 Audi-Q8 Audi-Q8-e-tron Audi-RS-3 Audi-RS-5 Audi-RS-e-tron Audi-S3 Audi-S4 Audi-S5 Audi-S6 Audi-SQ2 Audi-SQ5
Audi-SQ7 Audi-TT Audi-e-tron""".split()
UNITS = {
    "ampereHours": "Ah", "amps": "A", "ascii": "text", "bars": "bar", "celsius": "°C", "centimeters": "cm", "degrees": "°",
    "fahrenheit": "°F", "gramsPerSecond": "g/s", "gravity": "g", "hertz": "Hz", "hex": "hex", "hours": "h", "kelvin": "K",
    "kilograms": "kg", "kilogramsPerHour": "kg/h", "kilojoules": "kJ", "kilometers": "km", "kilometersPerHour": "km/h",
    "kiloohms": "kΩ", "kilopascal": "kPa", "kilovolts": "kV", "kilowattHours": "kWh",
    "kilowattHoursPer100Kilometers": "kWh/100 km", "kilowattHoursPer100Miles": "kWh/100 mi", "kilowatts": "kW", "liters": "l",
    "litersPerHour": "l/h", "meters": "m", "metersPerSecond": "m/s", "metersPerSecondSquared": "m/s²", "miles": "mi",
    "milesPerHour": "mph", "milliamps": "mA", "milligramsPerStroke": "mg/stroke", "millimeters": "mm", "milliohms": "mΩ",
    "milliseconds": "ms", "millivolts": "mV", "minutes": "min", "newtonMeters": "Nm", "noyes": "no/yes", "yesno": "yes/no",
    "offon": "off/on", "onoff": "on/off", "ohms": "Ω", "percent": "%", "psi": "psi", "radians": "rad", "rpm": "rpm",
    "scalar": "", "seconds": "s", "unknown": "", "normal": "", "volts": "V", "watts": "W",
}
HEAD = """# Vehicle signal definitions adapted from the OBDb (https://github.com/OBDb), by OBDb contributors,
# licensed under CC BY-SA 4.0 (https://creativecommons.org/licenses/by-sa/4.0/).
# Changed: selected, merged and rewritten in this format by tools/import_obdb.py. This file has the same licence.
"""
FORMAT = """#
# D  request address (.extended address)  data number  session, if it needs one
# Y  models and model years in which a control unit answered this number
# N  models and model years in which it did not
# V  models this meaning is written for, with :years if limited and ? if it is a guess
# S  first bit, bits, flags (s signed, l low byte first), factor, divisor, offset, no value up to, no value from,
#    lowest, highest, unit, name, texts for single values
"""


def git(*a):
    return subprocess.run(["git", *a], check=True, capture_output=True).stdout


def load(folder, repo):
    path = os.path.join(folder, repo)
    if not os.path.isdir(path):
        git("clone", "-q", "--depth", "1", "--no-checkout", f"https://github.com/OBDb/{repo}.git", path)
    out = {"commit": git("-C", path, "rev-parse", "HEAD").decode().strip(), "commands": [], "support": {}, "cases": []}
    # Some file names are not possible on Windows, so nothing is unpacked to the disk.
    tar = tarfile.open(fileobj=io.BytesIO(git("-C", path, "-c", "core.protectNTFS=false", "archive", "--format=tar", "HEAD")))
    for m in tar:
        name = m.name
        read = lambda: tar.extractfile(m).read().decode("utf-8")
        if name.startswith("signalsets/v3/") and name.endswith(".json"):
            # Besides default.json there are files for certain years, such as 2017-2017.json.
            span = re.fullmatch(r"(\d+)-(\d+)\.json", os.path.basename(name))
            for c in json.loads(read())["commands"]:
                if span:
                    c.setdefault("filter", {"from": int(span[1]), "to": int(span[2])})
                out["commands"].append(c)
        elif name.endswith("/command_support.yaml"):
            out["support"][int(name.split("/")[2])] = read()
        elif "/commands/" in name and name.endswith(".yaml"):
            out["cases"].append((int(name.split("/")[2]), read()))
    return out


def num(x):
    return "" if x is None else format(x, ".10g")


def signal(s):
    f = s["fmt"]
    name = re.sub(r"[\u200b-\u200f\ufeff]", "", s.get("name") or s["id"])
    texts = ";".join(f"{k}={re.sub('[;=]', ',', v.get('description') or str(v['value']))}" for k, v in f.get("map", {}).items())
    unit = f.get("unit", "scalar")
    if unit not in UNITS:
        sys.exit(f"unknown unit {unit}")
    flags = ("s" if f.get("sign") else "") + ("l" if f.get("blsb") else "")
    return "\t".join(["S", str(f.get("bix", 0)), str(f["len"]), flags, num(f.get("mul", 1)), num(f.get("div", 1)), num(f.get("add", 0)),
                      num(f.get("nullmin")), num(f.get("nullmax")), num(f.get("min")), num(f.get("max")), UNITS[unit],
                      " ".join(name.split()), " ".join(texts.split())]).rstrip("\t")


def decode(s, data):
    """The value of a signal, or None. `data` starts after the data number."""
    f = s["fmt"]
    a, n = f.get("bix", 0), f["len"]
    if a + n > len(data) * 8:
        return None
    raw = int.from_bytes(data, "big") >> (len(data) * 8 - a - n) & ((1 << n) - 1)
    if f.get("blsb"):
        raw = int.from_bytes(raw.to_bytes(n // 8, "big"), "little")
    if f.get("sign") and raw >> (n - 1):
        raw -= 1 << n
    if "map" in f:
        m = f["map"].get(str(raw))
        return m["value"] if m else None
    v = raw * f.get("mul", 1) / f.get("div", 1) + f.get("add", 0)
    if "nullmin" in f and v <= f["nullmin"] or "nullmax" in f and v >= f["nullmax"]:
        return None
    return v


def years(filt):
    if not filt:
        return ""
    a, b, l = filt.get("from"), filt.get("to"), [str(y) for y in filt.get("years", [])]
    if a and b and a <= b:
        l.append(f"{a}-{b}")
    else:
        l += [f"-{b}"] if b else []
        l += [f"{a}-"] if a else []
    return ":" + ",".join(l)


def runs(ys):
    """2015,2016,2017,2020 as 2015-2017,2020."""
    out = []
    for y in sorted(ys):
        if out and out[-1][1] == y - 1:
            out[-1][1] = y
        else:
            out.append([y, y])
    return ",".join(str(a) if a == b else f"{a}-{b}" for a, b in out)


def answers(text):
    """(expected values, message bytes) of every recorded case; only complete ISO-TP messages."""
    for part in re.split(r"(?m)^- ", text)[1:]:
        want = {}
        head, _, resp = ("\n" + part).partition("response:")
        for k, v in re.findall(r"(?m)^    ([A-Z0-9_]+): (.+)$", head):
            v = v.strip().strip("'\"")
            want[k] = None if v == "null" else v
        frames = [l.strip(" '\"") for l in resp.splitlines() if re.fullmatch(r"[ '\"]*[0-9A-F]{5,}[ '\"]*", l)]
        msg, size = b"", None
        for fr in frames:
            b = bytes.fromhex(fr[8:] if len(fr) % 2 == 0 else fr[3:])
            if not b:
                continue
            if b[0] >> 4 == 0 and size is None:
                size, msg = b[0], b[1:]
            elif b[0] >> 4 == 1:
                size, msg = (b[0] & 15) << 8 | b[1], b[2:]
            elif b[0] >> 4 == 2:
                msg += b[1:]
        if size and len(msg) >= size and want:
            yield want, msg[:size]


def only(msg, signals):
    """The answer with every bit blanked that none of the signals uses: it may identify a car or its owner."""
    keep = 0
    size = len(msg) * 8
    for s in signals:
        first, bits = s["fmt"].get("bix", 0), s["fmt"]["len"]
        if first + bits <= size:
            keep |= ((1 << bits) - 1) << (size - first - bits)
    return (int.from_bytes(msg, "big") & keep).to_bytes(len(msg), "big")


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    app = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
    os.makedirs(sys.argv[1], exist_ok=True)
    data = {r: load(sys.argv[1], r) for r in REPOS}
    # address, data number -> meaning (all signal lines) -> models
    table = collections.defaultdict(lambda: collections.defaultdict(list))
    session, by_id = {}, {}
    for r, d in data.items():
        model = r[5:] or "*"
        for c in d["commands"]:
            did = c["cmd"].get("22")
            if not did:
                continue
            key = (c["hdr"] + ("." + c["eax"] if c.get("eax") else "." + c["rax"][-2:] if c["hdr"] == "FC00" and c.get("rax") else ""), did)
            if key[0] == "FC00":
                continue
            sig = sorted(c["signals"], key=lambda s: (s["fmt"].get("bix", 0), s["fmt"]["len"]))
            lines = tuple(dict.fromkeys(map(signal, sig)))
            who = model + years(c.get("filter")) + ("?" if c.get("dbg") else "")
            if who not in table[key][lines]:
                table[key][lines].append(who)
            if c.get("din"):
                session[key] = c["din"]
            for s in sig:
                by_id.setdefault((r, did, s["id"]), []).append((key, lines, s))
    # Which numbers did real cars answer?
    yes, no = (collections.defaultdict(lambda: collections.defaultdict(set)) for _ in range(2))
    for r, d in data.items():
        for year, text in d["support"].items():
            into = None
            for l in text.splitlines():
                if l.startswith("supported"):
                    into = yes
                elif l.startswith("unsupported"):
                    into = no
                m = re.match(r"\s+- ([0-9A-F]{3,4})\.(?:([0-9A-F]+)\.)?22([0-9A-F]{4})(?:\|([^:]*))?", l)
                if m and into is not None:
                    hdr, rax, did, opt = m.groups()
                    ta = re.search(r"ta=(..)", opt or "")
                    if hdr == "FC00":
                        hdr += "." + (ta[1] if ta else (rax or "")[-2:])
                    into[(hdr, did)][r[5:] or "*"].add(year)
    # Check against the recorded answers and keep two of each for the program's own test.
    good = bad = 0
    kept, seen = [], collections.Counter()
    for r, d in data.items():
        for year, text in d["cases"]:
            for want, msg in answers(text):
                if msg[0] != 0x62:
                    continue
                did, row = msg[1:3].hex().upper(), {}
                for k, v in want.items():
                    options = by_id.get((r, did, k))
                    if not options:
                        continue
                    results = []
                    for key, lines, s in options:
                        got = decode(s, msg[3:])
                        f = s["fmt"]
                        if isinstance(got, (int, float)):
                            # OBDb limits values to the expected range; the program marks them instead.
                            got = min(max(got, f.get("min", 0)), f.get("max", got))
                            ok = v is not None and re.fullmatch(r"-?[\d.]+(e-?\d+)?", v) and abs(float(v) - got) <= max(0.002, abs(got) * 1e-4)
                        else:
                            ok = got == v
                        results.append((bool(ok), key, lines, s))
                    best = max(results, key=lambda x: x[0])
                    good, bad = good + best[0], bad + (not best[0])
                    if best[0]:
                        row.setdefault((best[1], best[2]), []).append((best[3], v))
                    elif bad <= 12:
                        print("differs:", r, year, did, k, v, decode(best[3], msg[3:]), msg.hex())
                for (key, lines), vals in row.items():
                    # The radio number of a tyre sensor belongs to one single car.
                    vals = [(s, v) for s, v in vals if not s["name"].lower().endswith("tire sensor id")]
                    if not vals:
                        continue
                    if seen[key, lines] < 2:
                        seen[key, lines] += 1
                        kept.append((key, sorted(table[key], key=order(table[key])).index(lines), only(msg[3:], [s for s, _ in vals]).hex().upper(),
                                     " ".join(f"{lines.index(signal(s))}={'-' if v is None else v}" for s, v in vals if " " not in (v or ""))))
    print(f"recorded values decoded: {good} right, {bad} different")
    with open(os.path.join(app, "assets/obdb/signals.tsv"), "w", encoding="utf-8", newline="\n") as f:
        f.write(HEAD + "# Source commits: " + " ".join(f"{r}@{d['commit'][:10]}" for r, d in data.items()) + "\n" + FORMAT)
        for key in sorted(table):
            f.write("\t".join(["D", *key, session.get(key, "")]).rstrip("\t") + "\n")
            for tag, src in (("Y", yes), ("N", no)):
                if src[key]:
                    f.write(tag + "\t" + " ".join(f"{m}:{runs(y)}" for m, y in sorted(src[key].items())) + "\n")
            for lines in sorted(table[key], key=order(table[key])):
                f.write("V\t" + " ".join(table[key][lines]) + "\n" + "\n".join(lines) + "\n")
    with open(os.path.join(app, "tests/data/obdb-recorded.tsv"), "w", encoding="utf-8", newline="\n") as f:
        f.write(HEAD + "# Answers recorded on real cars: address, data number, meaning, bytes, expected values by signal.\n# Bits that no listed signal uses are blanked.\n")
        for (a, did), i, b, v in sorted(kept):
            f.write(f"{a}\t{did}\t{i}\t{b}\t{v}\n")
    print(len(table), "data numbers,", sum(len(l) for v in table.values() for l in v), "signals,", len(kept), "recordings kept")


def order(meanings):
    """Meanings that are not a guess first, then by how many models share them."""
    return lambda lines: (all(m.endswith("?") for m in meanings[lines]), -len(meanings[lines]), lines)


if __name__ == "__main__":
    main()
