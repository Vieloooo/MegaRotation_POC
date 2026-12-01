#!/usr/bin/env python3
"""Build the offline RESUME player from the pinned, read-only evidence catalog."""

import argparse
import base64
import gzip
import hashlib
import html
import json
import re
import tempfile
from pathlib import Path

from archive import Archive, checked_bytes, require
from project import boundary_tape, positioned_tape, runtime_tape, take

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
WEB = ROOT / "poc/web/force-suite"
JOBS = ROOT / ".build/commander-jobs"
DEFAULT_SOURCE = JOBS / "resume-suite-20261130"
DEFAULT_OUTPUT = JOBS / "resume-replay-20261130"
VERSION = "resume-replay-v1"
STYLE_FILES = ("replay.css", "suite.css", "resume.css")
SCRIPT_FILES = ("replay.js", "resume.js", "trace_input.js", "suite.js")


def json_text(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def read_json(root, ref):
    data, pin = checked_bytes(root, ref)
    resolved = root / pin["path"]
    return json.loads(data), {**pin, "url": resolved.as_uri()}


def bind_report(report, manifest, manifest_pin):
    require(report.get("status") == "PASS", "independent report did not pass")
    require(report.get("run_id") == manifest["run_id"] and report.get("case_id") == manifest["case_id"],
            "independent report run or case mismatch")
    provenance = report["provenance"]
    require(provenance["evidence_manifest_sha256"] == manifest_pin["sha256"]
            and provenance["candidate_commit"] == manifest["candidate_commit"],
            "independent report manifest or candidate mismatch")


def bind_supplement(report, manifest, manifest_pin):
    attempts = report.get("attempts")
    if attempts is not None:
        require(manifest["case_id"] in attempts, "supplemental index missing selected case")
    claims = [
        report.get("manifest_sha256"), report.get("evidence_manifest_sha256"),
        (report.get("manifest") or {}).get("sha256"),
        (attempts or {}).get(manifest["case_id"], {}).get("manifest_sha256"),
    ]
    require(any(claims) and all(value in (None, manifest_pin["sha256"]) for value in claims),
            "supplemental report manifest mismatch")
    candidate = report.get("candidate_commit", report.get("candidate"))
    require(candidate in (None, manifest["candidate_commit"]), "supplemental report candidate mismatch")


def pair_report(origin, catalog):
    report, ref = read_json(origin, catalog["pair"])
    runner, runner_ref = read_json(origin, catalog["pair_runner"])
    roles = ("baseline", "paused")
    require(report["runner"]["status"] == "MATCH"
            and all(report["runner"][role+"_manifest"] == report[role+"_manifest"]["sha256"] for role in roles),
            "pair report disagrees with runner binding")
    require(runner == report["runner"], "E2 runner file differs from six-stream report")
    pair = {"source": ref, "runner": runner_ref, **take(report, "baseline_stop", "paused_stop",
            "baseline_event_count", "paused_event_count"), "status": report["runner"]["status"],
            "streams": report["streams"], "pause": report["pause_receipt"]}
    for case, role in zip(("E2", "E2-pause"), roles, strict=True):
        run = next(run for run in catalog["runs"] if run["id"] == case)
        claimed = report[role+"_manifest"]
        require(claimed["sha256"] == run["manifest"]["sha256"] and claimed["bytes"] == run["manifest"]["bytes"]
                and Path(claimed["path"]).name == "manifest.json"
                and Path(claimed["path"]).parent.name == Path(run["manifest"]["path"]).parent.name,
                f"{case} pair manifest mismatch")
    return pair


def run_projection(origin, spec, pair):
    manifest, m_pin = read_json(origin, spec["manifest"])
    expected_case = spec.get("case_id", spec["id"])
    require(manifest["case_id"] == expected_case and manifest["termination"] == "complete"
            and manifest["execution"] == "EXECUTED" and not manifest["synthetic"], "unsupported archived run")
    root = (origin / m_pin["path"]).parent.resolve(strict=True)
    archive = Archive(root, manifest)
    reports = []
    for i, ref in enumerate(spec["reports"]):
        document, r_pin = read_json(origin, ref)
        status = document.get("status")
        if i == 0 or document.get("report_version") == "rs05-report-v1":
            bind_report(document, manifest, m_pin)
        else:
            bind_supplement(document, manifest, m_pin)
        if i == 0:
            report = document
        reports.append({**r_pin, "status": status, "kind": "独立 RS05" if i == 0 else "归档来源"})
        if manifest["case_id"] == "B1-recovery-b61" and "reference_batch_shape" in document:
            reports[-1]["binding_facts"] = {"/reference_batch_shape": document["reference_batch_shape"]}
    pause = None
    if manifest.get("wall_pause"):
        ref = manifest["wall_pause_receipt"]
        witness = archive.json(ref)
        pin = archive.used[ref["path"]]
        require(witness["run_id"] == manifest["run_id"] and pin["sha256"] == pair["pause"]["sha256"]
                and pin["bytes"] == pair["pause"]["bytes"] and witness == pair["pause"]["value"],
                "pair pause receipt mismatch")
        archive.verify(witness["grant_ref"])
        pause = {"ref": pin, "value": witness}
    gaps = {
        "运行时的非关键行仅内置定位与摘要。事件检查器链接完整原件。",
        "同一虚拟刻度内保留各源内部顺序。跨源同刻度按 runtime trace、位置事件、路由回执的顺序展示；跨源因果关系须核对原件。",
        "位置日志只投影恢复与交付证据。完整位置日志可从原件列表打开。",
    }
    runtime, trace_pin = runtime_tape(archive, pause)
    positioned, event_pin, streams = positioned_tape(archive, manifest, gaps, pause)
    boundary, boundary_pin = boundary_tape(archive, manifest)
    if expected_case == "E2" and pair and spec["id"] in ("E2", "E2-pause"):
        role = "baseline" if spec["id"] == "E2" else "paused"
        for lane, pair_stream in pair["streams"].items():
            if lane in streams:
                require(pair_stream[role]["sha256"] == streams[lane]["sha256"]
                        and pair_stream[role]["bytes"] == streams[lane]["bytes"], f"pair stream binding differs: {lane}")
        require(manifest["last_tick_us"] == pair[role+"_stop"]
                and manifest["event_count"] == pair[role+"_event_count"], "pair endpoint binding mismatch")
    if not streams:
        gaps.add("归档未提供墙钟配对流。逐读者记录来自位置日志与其原件。")
    for item in report.get("limitations", []):
        gaps.add(item)
    if not any(row[12].get("fact") == "broadcast" for row in positioned):
        if not any(c["check_id"] == "case/zero-controls" and c["status"] == "PASS" for c in report["coverage"]):
            gaps.add("未记录控制广播。")
    if not any(row[2] == "ResumeActivated" for row in runtime):
        gaps.add("未记录 RESUME 激活或对应恢复切面。")
    provenance = {
        "id": spec["id"], "case_id": manifest["case_id"], "attempt_id": manifest["attempt_id"],
        "run_id": manifest["run_id"], "candidate": manifest["candidate_commit"], "manifest": m_pin,
        "reports": reports, "trace": trace_pin, "events": event_pin, "boundary": boundary_pin, "streams": streams,
        "paired": spec["id"] in ("E2", "E2-pause"), "stop_reason": manifest["stop_reason"],
        "endpoint_us": manifest["last_tick_us"], "indexed_payload_bytes": manifest.get("indexed_payload_bytes"),
        "trace_rows": len(runtime), "positioned_rows": len(positioned),
        "source_positioned_rows": manifest["event_count"], "missing": sorted(gaps),
        "archiveURL": root.as_uri() + "/",
    }
    data = {
        "version": VERSION, "provenance": provenance, "runtime": runtime, "positioned": positioned, "boundary": boundary,
        "assertions": report["coverage"], "verdict": report["status"], "pause": pause,
    }
    return data, sorted(archive.used.values(), key=lambda ref: ref["path"])


def write_static_preamble(output, case_ids, pair):
    template = (WEB / "template.html").read_text()
    nav = '<nav id="suite-nav" aria-label="封存运行选择">'
    for case in case_ids:
        label = "E2 暂停" if case == "E2-pause" else case
        nav += f'<a data-case="{html.escape(case)}" href="?case={html.escape(case)}">{html.escape(label)}</a>'
    nav += ('<label class="open-trace">打开本地 trace<input type="file" id="open-trace" '
            'accept=".json,.jsonl,.ndjson,application/json"></label>'
            f'<a id="replay-home" href="{html.escape((WEB.parent / "index.html").as_uri())}">所有回放</a></nav>'
            '<div id="import-status" role="status"></div>')
    template = template.replace("<main>", nav + "<main>").replace(
        '<section class="surface" aria-labelledby="trace-heading">',
        '<section id="milestones" class="surface" hidden></section>'
        '<section id="resume-panel" class="surface" hidden></section>'
        '<section id="pair-view" class="surface" hidden></section>'
        '<section id="trace-section" class="surface" aria-labelledby="trace-heading">',
    ).replace('aria-labelledby="checker-heading">', 'aria-labelledby="checker-heading" id="judgments">')
    for original, display in {
        'lang="en"': 'lang="zh-CN"', "Force evidence replay": "RESUME 封存回放",
        "FS04 verdict axes": "RESUME 归档来源", "FS04 summary": "封存独立报告",
        "FS04 assertions and evidence gaps": "独立 RS05 报告与证据缺项", "FS04 binding": "原件与报告绑定",
        "FS06 viewer source": "播放器版本", "FS04 scope": "报告范围",
        "Delivery trace": "原始事件表", "Raw evidence": "原件检查器", "Protocol observations": "归档运行记录",
    }.items():
        template = template.replace(original, display)
    template = template.replace('<script type="application/json" id="replay-data">@@DATA@@</script>', "@@DATA@@")
    pair_json = json_text(pair).replace("<", "\\u003c")
    values = {"STYLE": "\n".join((WEB / fname).read_text() for fname in STYLE_FILES),
              "SCRIPT": "\n".join((WEB / fname).read_text() for fname in SCRIPT_FILES)}
    page = re.sub(r"@@(STYLE|SCRIPT)@@", lambda match: values[match[1]], template)
    before, after = page.split("@@DATA@@")
    output.write(before)
    output.write(f'<script type="application/json" id="resume-pair-data">{pair_json}</script>\n')
    return after


def export(origin, output, only):
    require(not output.is_relative_to(origin), "output must be outside the sealed source archive")
    catalog = json.loads((HERE / "sources.json").read_bytes())
    require(catalog["version"] == "resume-replay-sources-v1", "unsupported source catalog")
    specs = [spec for spec in catalog["runs"] if not only or spec["id"] in only]
    case_ids = [spec["id"] for spec in specs]
    require((not only or set(case_ids) == set(only)) and len(set(case_ids)) == len(case_ids), "unknown or duplicate case")
    pair = pair_report(origin, catalog)
    output.mkdir(parents=True, exist_ok=True)
    html_file = output / "index.html"
    metadata_file = output / "provenance.json"
    require(not html_file.exists() and not metadata_file.exists(), f"output already exists: {output}")
    sources = [WEB / name for name in ("template.html", *STYLE_FILES, *SCRIPT_FILES)]
    sources += [HERE / name for name in ("archive.py", "export_replay.py", "project.py", "sources.json")]
    viewer = {}
    for path in sources:
        payload = path.read_bytes()
        viewer[str(path.relative_to(ROOT))] = {"sha256": hashlib.sha256(payload).hexdigest(), "bytes": len(payload)}
    with tempfile.TemporaryDirectory(dir=output) as temp:
        stage_html = Path(temp) / html_file.name
        stage_meta = Path(temp) / metadata_file.name
        records = []
        with stage_html.open("w", encoding="utf-8") as page, stage_meta.open("w", encoding="utf-8") as metadata:
            after = write_static_preamble(page, case_ids, pair)
            metadata.write('{"version":'+json_text(VERSION)+',"viewer_sources":'+json_text(viewer)+
                           ',"pair":'+json_text(pair)+',"runs":[\n')
            for spec in specs:
                data, members = run_projection(origin, spec, pair)
                packed = gzip.compress(json_text(data).encode(), compresslevel=6, mtime=0)
                case = spec["id"]
                digest = hashlib.sha256(packed).hexdigest()
                page.write(f'<script type="application/octet-stream" id="data-{case}" data-sha256="{digest}">')
                page.write(base64.b64encode(packed).decode("ascii"))
                page.write("</script>\n")
                summary = {**data["provenance"], "compressed_bytes": len(packed), "compressed_sha256": digest}
                metadata.write((",\n" if records else "") + json_text({**summary, "verified_sources": members}))
                records.append(summary)
                print(case, summary["trace_rows"], summary["positioned_rows"], len(packed), flush=True)
            page.write(after)
            metadata.write("]}\n")
        stage_meta.replace(metadata_file)
        stage_html.replace(html_file)
    print(f"{html_file} ({html_file.stat().st_size} bytes)", flush=True)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--source", type=Path, default=DEFAULT_SOURCE)
    cli.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    cli.add_argument("--case", action="append", help="export only the selected cases")
    a = cli.parse_args()
    export(a.source.resolve(strict=True), a.output.resolve(), a.case)
