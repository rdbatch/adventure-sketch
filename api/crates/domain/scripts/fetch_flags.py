#!/usr/bin/env python3
"""Vendors country flag SVGs from Wikimedia Commons after checking each file's licence.

Run from the repo root:  python3 api/crates/domain/scripts/fetch_flags.py
Writes api/crates/domain/flags/<ISO2>.svg, api/crates/domain/flags/ATTRIBUTION.md and
api/crates/domain/src/flags_table.rs. Countries whose file is missing or whose licence is not
in ALLOWED are skipped and listed in ATTRIBUTION.md (clients then show the emoji).

Licence check: the Commons API (prop=imageinfo, iiprop=extmetadata) gives LicenseShortName,
Artist, AttributionRequired and Restrictions per file. A file is used only when its licence is
public domain or a free licence in ALLOWED. Commons tags every national flag with the
`insignia` notice (an official symbol whose misuse, for example implying government endorsement,
may be restricted by national law; it is not a copyright term). Showing a flag to name a country
is not such a use, so `insignia` is accepted and recorded. Any other restriction (for example
`trademarked`) makes the file unusable. The Commons notices `communist`, `israelflag` and `noresize` on a
national flag are the same kind of caution (symbol-use laws, a layout hint), so they are accepted too.
"""
import html
import json
import re
import sys
import time
import urllib.parse
import urllib.request
from pathlib import Path

UA = "AdventureSketch-flag-vendoring/1.0 (https://github.com/rdbatch/adventure-sketch; build-time script, run by hand)"
ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "flags"
API = "https://commons.wikimedia.org/w/api.php"
OK_RESTRICTIONS = {"insignia", "communist", "israelflag", "noresize"}
ALLOWED = re.compile(r"^(Public domain|PD[- ].*|CC0|OGL-om 1\.0|CC BY(-SA)? [0-9.]+|CC BY-SA [0-9.]+)$", re.I)

# Commons file names that do not follow "Flag of <name>.svg" / "Flag of the <name>.svg".
OVERRIDES = {
    "CN": "Flag of the People's Republic of China.svg",
    "TW": "Flag of the Republic of China.svg",
    "MO": "Flag of Macau.svg",
    "CZ": "Flag of the Czech Republic.svg",
    "KR": "Flag of South Korea.svg",
    "US": "Flag of the United States.svg",
    "GB": "Flag of the United Kingdom.svg",
    "AE": "Flag of the United Arab Emirates.svg",
    "DO": "Flag of the Dominican Republic.svg",
    "NL": "Flag of the Netherlands.svg",
    "PH": "Flag of the Philippines.svg",
    "MV": "Flag of Maldives.svg",
    "RU": "Flag of Russia.svg",
    "TR": "Flag of Turkey.svg",
}


def api(params):
    params = {**params, "format": "json", "formatversion": "2"}
    req = urllib.request.Request(API + "?" + urllib.parse.urlencode(params), headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def strip_html(s):
    return html.unescape(re.sub(r"<[^>]+>", "", s or "")).strip()


def info(title):
    d = api({"action": "query", "titles": "File:" + title, "prop": "imageinfo",
             "iiprop": "url|extmetadata|mime", "redirects": "1"})
    pages = d.get("query", {}).get("pages", [])
    if not pages or pages[0].get("missing") or "imageinfo" not in pages[0]:
        return None
    ii = pages[0]["imageinfo"][0]
    md = ii.get("extmetadata", {})
    val = lambda k: strip_html(md.get(k, {}).get("value", ""))
    return {
        "title": pages[0]["title"].removeprefix("File:"),
        "url": ii["url"],
        "page": ii.get("descriptionurl", ""),
        "mime": ii.get("mime", ""),
        "license": val("LicenseShortName"),
        "artist": val("Artist"),
        "attribution": val("AttributionRequired").lower() == "true",
        "restrictions": val("Restrictions"),
    }


def countries():
    rs = (ROOT / "src" / "countries.rs").read_text()
    return re.findall(r"^([A-Z]{2})\|([^|]+)\|", rs, re.M)


def rs_str(s):
    return json.dumps(s, ensure_ascii=False)


def main():
    OUT.mkdir(exist_ok=True)
    used, skipped = [], []
    for code, name in countries():
        cands = [OVERRIDES[code]] if code in OVERRIDES else [f"Flag of {name}.svg", f"Flag of the {name}.svg"]
        meta = None
        for c in cands:
            meta = info(c)
            time.sleep(0.3)
            if meta:
                break
        if not meta:
            skipped.append((code, name, "no Commons file found", ""))
            continue
        lic = meta["license"]
        if meta["mime"] != "image/svg+xml":
            skipped.append((code, name, f"not SVG ({meta['mime']})", meta["page"]))
        elif set(meta["restrictions"].split("|")) - OK_RESTRICTIONS - {""}:
            skipped.append((code, name, f"usage restriction: {meta['restrictions']} ({lic})", meta["page"]))
        elif not ALLOWED.match(lic):
            skipped.append((code, name, f"licence not allowed: {lic}", meta["page"]))
        else:
            req = urllib.request.Request(meta["url"], headers={"User-Agent": UA})
            with urllib.request.urlopen(req, timeout=60) as r:
                svg = r.read().decode("utf-8")
            if "<script" in svg.lower() or "<svg" not in svg:
                skipped.append((code, name, "SVG contains script or is invalid", meta["page"]))
                continue
            (OUT / f"{code}.svg").write_text(svg)
            used.append((code, name, meta))
            time.sleep(0.3)
        print(code, lic, file=sys.stderr)

    lines = ["# Flag attribution", "",
             "Country flags in this folder are vendored from [Wikimedia Commons](https://commons.wikimedia.org).",
             "Each file's licence was read from the Commons API (`extmetadata`) by `scripts/fetch_flags.py`.",
             "Only public domain or free-licence files are used. Commons marks national flags as `insignia`:",
             "official symbols whose misuse (for example implying government endorsement) may be limited by",
             "national law. Adventure Sketch only shows a flag next to the country name. Files with any other",
             "restriction are not used.", "",
             "| Code | Country | Commons file | Licence | Notice | Author / credit |", "|---|---|---|---|---|---|"]
    for code, name, m in used:
        artist = m["artist"].replace("|", "/") or "unknown"
        lines.append(f"| {code} | {name} | [{m['title']}]({m['page']}) | {m['license']} | {m['restrictions'] or '-'} | {artist} |")
    lines += ["", "## Not used (clients show the emoji flag)", ""]
    if not skipped:
        lines.append("None.")
    for code, name, why, page in skipped:
        lines.append(f"- {code} {name}: {why}" + (f" ({page})" if page else ""))
    (OUT / "ATTRIBUTION.md").write_text("\n".join(lines) + "\n")

    rs = ["// Generated by scripts/fetch_flags.py. Do not edit.", "const FLAGS: &[Entry] = &["]
    for code, name, m in used:
        rs.append(
            f"    Entry {{ code: \"{code}\", svg: include_str!(\"../flags/{code}.svg\"), "
            f"license: {rs_str(m['license'])}, author: {rs_str(m['artist'][:200])}, "
            f"source: {rs_str(m['page'])}, attribution: {'true' if m['attribution'] else 'false'} }},")
    rs.append("];")
    (ROOT / "src" / "flags_table.rs").write_text("\n".join(rs) + "\n")
    print(f"used {len(used)}, skipped {len(skipped)}", file=sys.stderr)


if __name__ == "__main__":
    main()
