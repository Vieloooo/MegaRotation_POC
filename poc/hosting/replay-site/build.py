#!/usr/bin/env python3
"""Build or verify the allowlisted static HTTPS copy of the sealed replay."""

import argparse
import gzip
import hashlib
import html
import json
from pathlib import Path


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
REPLAY = ".build/commander-jobs/resume-replay-20261130"
DIST = ROOT / REPLAY / "https-site/dist"
LIMIT = 4 * 1024 * 1024

PAGES = (
    "index.html",
    "resume-overview/index.html",
    "resume-replay.html",
    "force-overview/index.html",
    "force-overview/details.html",
    "m1-gfr-replay/index.html",
    "m1-gfr-replay/force.html",
    "m1-gfr-replay/auto-force.html",
    "m1-gfr-replay/resume.html",
    "m1-gfr-replay/auto-resume.html",
)
STATIC = ("force-overview/overview.css", "force-overview/data.js", "force-overview/overview.js",
          "resume-overview/overview.css", "resume-overview/data.js", "resume-overview/overview.js")
DIRECT = ("index.html", "resume-overview/index.html", *STATIC)
LOADERS = ("replay-loader.js", "archive-links.js")
EXPORTS = {
    "resume-replay.html": f"{REPLAY}/index.html",
    "resume-replay-provenance.json": f"{REPLAY}/provenance.json",
    "force-overview/details.html": (
        ".build/commander-jobs/force-suite-20261128/fs06/final-suite-41d3ff2/index.html"
    ),
}
NAVIGATION = (
    "The bootstrap keeps the URL, query and fragment and restores original HTML bytes.",
    "The adapter maps the RESUME source index to sources.html and manages a full gzip download.",
    "File URLs are intercepted with a notice that originals remain on the archive server.",
)


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def pin(data):
    return {"sha256": sha256(data), "bytes": len(data)}


def expect(ok, message):
    if not ok:
        raise ValueError(message)


def original(name):
    entry = ROOT / "poc/web" / name
    expected = ROOT / EXPORTS[name] if name in EXPORTS else entry
    actual = entry.resolve(strict=True)
    expect(actual == expected, f"allowlisted input resolves to an unexpected path: {name}")
    return actual.read_bytes(), str(actual.relative_to(ROOT))


def put(dist, name, data, assets):
    expect(len(data) <= LIMIT, f"{name} exceeds 4 MiB")
    path = dist / name
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("xb") as output:
        output.write(data)
    assets[name] = pin(data)


def pack(dist, key, source, data, assets):
    compressed = gzip.compress(data, compresslevel=6, mtime=0)
    chunks = []
    for number, start in enumerate(range(0, len(compressed), LIMIT), 1):
        name = f"pack/{key}/{number:03}.bin"
        part = compressed[start:start + LIMIT]
        put(dist, "assets/" + name, part, assets)
        chunks.append({"path": name, **pin(part)})
    return {"source": source, "original": pin(data), "compressed": pin(compressed), "chunks": chunks}


def safe_json(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).replace("<", "\\u003c")


def shell(title, script, contents, payload):
    return f"""<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(title)}</title>
<style>
:root {{ color-scheme: dark; font-family: system-ui, sans-serif; background: #0c1320; color: #f0f5fb }}
main {{ max-width: 1160px; margin: 3rem auto; padding: 0 1.25rem }}
a {{ color: #73d9ef }} dl {{ display: grid; grid-template-columns: minmax(5em, 11em) 1fr; gap: .3em 1em }}
dt {{ font-weight: 600 }} dd {{ margin: 0; overflow-wrap: anywhere }}
code {{ overflow-wrap: anywhere }} button {{ padding: .6rem 1rem; font: inherit }}
article {{ margin-top: 1.2rem; padding: 1rem; border: 1px solid #2d3b51; border-radius: .6rem }}
</style>
</head>
<body>
<main>{contents}</main>
<script id="hosting-payload" type="application/json">{safe_json(payload)}</script>
<script type="module" src="{html.escape(script)}"></script>
</body>
</html>
""".encode()


def bootstrap(name, asset):
    titles = {
        "resume-replay.html": "RESUME 封存回放",
        "force-overview/index.html": "Force 场景回放",
        "force-overview/details.html": "Force 详细事件回放",
    }
    title = titles.get(name, "Sequencer Rotation 回放")
    loader = "../assets/replay-loader.js" if "/" in name else "assets/replay-loader.js"
    contents = (f'<h1>{html.escape(title)}</h1><p id="hosting-status" role="status">正在读取并验证封存页面</p>'
                '<noscript>此回放需要 JavaScript 读取封存页面。</noscript>')
    return shell(title, loader, contents, {"mode": "replay", "asset": asset})


def ref_details(ref):
    return (f'<code>{html.escape(ref.get("url", ref["path"]))}</code><br>'
            f'<code>SHA-256 {html.escape(ref["sha256"])}</code> · {int(ref["bytes"]):,} bytes')


def source_page(data, asset):
    provenance = json.loads(data)
    expect(len(provenance["runs"]) == 15, "expected 15 sealed RESUME runs")
    articles = []
    for run in provenance["runs"]:
        cards = [f'<dt>Manifest</dt><dd>{ref_details(run["manifest"])}</dd>']
        for report in run["reports"]:
            label = html.escape(report["kind"])
            if report.get("status"):
                label += " · " + html.escape(report["status"])
            cards.append(f'<dt>{label}</dt><dd>{ref_details(report)}</dd>')
        gaps = "".join(f"<li>{html.escape(gap)}</li>" for gap in run["missing"])
        cards.append(f"<dt>证据缺项</dt><dd><ul>{gaps}</ul></dd>")
        articles.append(f'<article><h2>{html.escape(run["id"])}</h2><dl>{"".join(cards)}</dl></article>')
    contents = (
        '<nav><a href="index.html">所有回放</a> · <a href="resume-replay.html">RESUME 封存回放</a></nav>'
        '<h1>RESUME 回放来源</h1>'
        '<p>原件留在归档服务器。此页列出每个运行的 manifest、报告路径、摘要和证据缺项。</p>'
        '<button type="button" id="download-provenance">下载完整来源清单（JSON gzip）</button>'
        '<p id="hosting-status" role="status"></p>' + "".join(articles)
    )
    return shell("RESUME 回放来源", "assets/replay-loader.js", contents, {"mode": "download", "asset": asset})


def build(dist):
    dist.mkdir(exist_ok=False)
    assets = {}
    copies = {}
    bundles = {}
    for name in LOADERS:
        source = HERE / name
        data = source.read_bytes()
        output = "assets/" + name
        put(dist, output, data, assets)
        copies[output] = {"source": str(source.relative_to(ROOT)), **pin(data)}
    for name in (*PAGES, *STATIC):
        data, source = original(name)
        if name in DIRECT:
            put(dist, name, data, assets)
            copies[name] = {"source": source, **pin(data)}
            continue
        key = name.removesuffix(".html").replace("/", "-")
        asset = pack(dist, key, source, data, assets)
        put(dist, name, bootstrap(name, asset), assets)
        bundles[name] = asset
    data, source = original("resume-replay-provenance.json")
    asset = pack(dist, "resume-provenance", source, data, assets)
    put(dist, "sources.html", source_page(data, asset), assets)
    bundles["sources.html"] = asset
    manifest = {
        "version": "replay-hosting-v1", "limit_bytes": LIMIT, "copies": copies,
        "bundles": bundles, "assets": assets, "navigation": NAVIGATION,
    }
    (dist / "hosting-assets.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2)+"\n")
    verify(dist)


def verify(dist):
    path = dist / "hosting-assets.json"
    expect(path.stat().st_size <= LIMIT, "hosting manifest exceeds 4 MiB")
    manifest = json.loads(path.read_bytes())
    assets = manifest["assets"]
    expect(set(manifest["copies"]) == {*DIRECT, *("assets/"+name for name in LOADERS)}, "unexpected copy")
    expect(set(manifest["bundles"]) == {*(name for name in PAGES if name not in DIRECT), "sources.html"}, "unexpected bundle")
    present = {str(path.relative_to(dist)) for path in dist.rglob("*") if path.is_file()}
    expect(present == {*assets, "hosting-assets.json"}, "unexpected dist member")
    for name, expected in assets.items():
        target = dist / name
        expect(not target.is_symlink() and target.resolve() == target and target.stat().st_size <= LIMIT,
               f"invalid dist member: {name}")
        expect(pin(target.read_bytes()) == expected, f"published digest mismatch: {name}")
    for name, record in manifest["copies"].items():
        data = (ROOT / record["source"]).read_bytes()
        expect(pin(data) == assets[name] and {**pin(data), "source": record["source"]} == record,
               f"direct copy differs: {name}")
    for name, asset in manifest["bundles"].items():
        chunks = []
        for chunk in asset["chunks"]:
            member = "assets/" + chunk["path"]
            expect(assets[member] == {"bytes": chunk["bytes"], "sha256": chunk["sha256"]},
                   f"chunk metadata mismatch: {member}")
            chunks.append((dist / member).read_bytes())
        compressed = b"".join(chunks)
        expect(pin(compressed) == asset["compressed"], f"compressed digest mismatch: {name}")
        data = gzip.decompress(compressed)
        expect(pin(data) == asset["original"] and data == (ROOT / asset["source"]).read_bytes(),
               f"original digest mismatch: {name}")
        print(name, len(chunks), len(compressed), len(data), asset["original"]["sha256"])
    print(len(present), "assets", sum(v["bytes"] for v in assets.values()) + path.stat().st_size,
          "bytes", "max", max(v["bytes"] for v in assets.values()))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify", action="store_true")
    args = parser.parse_args()
    (verify if args.verify else build)(DIST)
