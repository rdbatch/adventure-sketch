#!/usr/bin/env python3
"""Builds api/crates/domain/src/cities.tsv from the GeoNames cities15000 dump (CC BY 4.0).

Usage:
  curl -sO https://download.geonames.org/export/dump/cities15000.zip && unzip cities15000.zip
  python3 api/crates/domain/scripts/gen_cities.py cities15000.txt > api/crates/domain/src/cities.tsv

Output: first line `#<tz0>,<tz1>,...`, then `name|ascii|country|tzIndex|population|geonameId`, biggest first.
`ascii` is empty when it equals `name`. Only countries in the country table (countries.rs) are kept.
"""
import re
import sys
from pathlib import Path

countries_rs = Path(__file__).resolve().parent.parent / "src" / "countries.rs"
codes = set(re.findall(r"^([A-Z]{2})\|", countries_rs.read_text(), re.M))

rows = []
for line in open(sys.argv[1], encoding="utf-8"):
    f = line.rstrip("\n").split("\t")
    gid, name, ascii_name, cc, tz, pop = f[0], f[1], f[2], f[8], f[17], int(f[14] or 0)
    if cc not in codes or not tz or "|" in name or "|" in ascii_name:
        continue
    rows.append((pop, int(gid), name, "" if ascii_name == name else ascii_name, cc, tz))

rows.sort(key=lambda r: (-r[0], r[1]))
tzs = sorted({r[5] for r in rows})
idx = {t: i for i, t in enumerate(tzs)}
out = ["#" + ",".join(tzs)]
for pop, gid, name, ascii_name, cc, tz in rows:
    out.append(f"{name}|{ascii_name}|{cc}|{idx[tz]}|{pop}|{gid}")
sys.stdout.write("\n".join(out) + "\n")
