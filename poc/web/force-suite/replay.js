"use strict";

const byId = id => document.getElementById(id);
function mountReplay(model) {
const rows = model.rows;
const actual = model.actualCompanion;
const rowUnit = actual ? "events" : "attempts";
const pageSize = 50;
const positionKey = ref => ref.artifact + "\n" + ref.locator;
const tracePositions = new Map(rows.map((row, index) => [positionKey(row.file), index]));
const traceSequences = new Map(actual ? rows.map((row, index) => [row.seq, index]) : []);
const reportLocations = new Map(model.refs.map(ref => [positionKey(ref), ref]));
const streams = new Map(model.streams.map(stream => [stream.name, stream]));
const filters = new Map();
let visible = rows.map((row, index) => index);
let cursor = 0;
let timer = null;

function node(tag, value, parent) {
  const element = document.createElement(tag);
  if (value !== null) element.textContent = value;
  if (parent) parent.append(element);
  return element;
}

function text(id, value) {
  byId(id).textContent = value;
}

function button(label, action, parent) {
  const element = node("button", label, parent);
  element.type = "button";
  element.addEventListener("click", action);
  return element;
}

function definitionList(values, target) {
  Object.entries(values).forEach(([term, value]) => {
    node("dt", term, target);
    node("dd", value, target);
  });
}

function verdict(element, value) {
  element.textContent = value;
  element.dataset.verdict = value;
}

const selected = byId("selected");
function preview(artifact, parent) {
  if (!artifact) return;
  const note = artifact.format + (artifact.truncated ? " preview · truncated" : "");
  node("p", note, parent).className = "evidence-note";
  node("pre", artifact.preview || "(empty bytes)", parent);
}

function originalLink(path, parent) {
  if (!model.suite?.archiveURL || !path) return;
  const link = node("a", "打开封存原件", parent);
  link.href = model.suite.archiveURL + path.split("/").map(encodeURIComponent).join("/");
  link.target = "_blank"; link.rel = "noopener";
}

function showRow(row) {
  selected.replaceChildren();
  if (!row) {
    node("p", "No matching decoded " + rowUnit + ". See the stream references and FS04 evidence gaps.", selected);
    return;
  }
  node("h3", "Trace seq " + row.seq, selected);
  definitionList({
    "Trace artifact": row.file.artifact,
    "Trace locator": row.file.locator,
    "Trace artifact SHA-256": row.file.sha256,
    ...(row.file.bytes!=null ? {"Trace artifact bytes": row.file.bytes} : {}),
    ...(row.originalSeq!=null ? {"Original source seq": row.originalSeq} : {}),
    ...(row.lineSha256 ? {"Trace line SHA-256 (including LF)": row.lineSha256} : {}),
    ...(row.rawRef ? {"Raw frame": row.rawRef.path,"Referenced SHA-256": row.rawRef.sha256,
      ...(row.rawRef.bytes!=null ? {"Referenced bytes":row.rawRef.bytes} : {})} : {}),
    ...(!actual ? {"Frame codec": "Unknown in pinned FS04"} : {}),
  }, node("dl", null, selected));
  if (Object.keys(row.fixtureIds).length) {
    node("p", "Synthetic fixture identifiers", selected);
    definitionList(row.fixtureIds, node("dl", null, selected));
  }
  if(row.originalFile) {
    const evidence=node("p","",selected);
    row.originalFile.slice(row.byteStart,row.byteEnd).arrayBuffer().then(buf=>crypto.subtle.digest("SHA-256",buf)).then(hash=>{
      evidence.textContent="所选字节 SHA-256 · "+Array.from(new Uint8Array(hash),v=>v.toString(16).padStart(2,"0")).join("");
    });
  }
  node("pre", row.raw, selected);
  if(model.resume && !model.suite.localInput){
    originalLink(row.file.artifact,selected);
    for(const ref of row.externalRefs??[])referenceButton(ref,selected);
  }
  if (!row.rawRef) return;
  originalLink(row.rawRef.path, selected);
  const details = node("details", null, selected);
  node("summary", "Raw frame bytes", details);
  const artifact = model.artifacts[row.rawRef.path];
  if (actual && !artifact && !model.suite?.localInput) node("p", "Original frame bytes are available in the archive.", details);
  preview(artifact, details);
}

function inspect(ref) {
  pause();
  const tracePosition = tracePositions.get(positionKey(ref));
  const index = tracePosition ?? traceSequences.get(ref.trace_seq);
  if (index !== undefined) {
    clearFilters();
    move(index);
  }
  if (tracePosition === undefined) {
    const location = reportLocations.get(positionKey(ref));
    const artifact = model.artifacts[ref.artifact];
    selected.replaceChildren();
    node("h3", ref.artifact, selected);
    definitionList({
      "SHA-256": ref.sha256,
      "Locator": ref.locator || "Whole file",
      "Artifact bytes": ref.bytes ?? artifact?.size ?? "Unknown",
      ...(ref.trace_seq ? {"Original trace sequence": ref.trace_seq} : {}),
      ...(ref.traceAssociation ? {"Trace association": ref.traceAssociation} : {}),
    }, node("dl", null, selected));
    if (ref.locator && !location) {
      node("p", "No preview for this exact locator.", selected);
      if(model.resume)originalLink(ref.artifact,selected);
    } else {
      preview(location || artifact, selected);
      originalLink(ref.artifact, selected);
    }
  }
  byId("inspection").scrollIntoView({block: "start"});
}

function referenceButton(ref, parent, label = ref.artifact + (ref.locator ? " · " + ref.locator : "")) {
  button(label + (ref.trace_seq ? " · seq " + ref.trace_seq : ""), () => inspect(ref), parent).className = "reference";
}

function fileButton(ref, parent) {
  referenceButton({artifact: ref.path, sha256: ref.sha256}, parent);
}

function playbackState() {
  text("play", timer === null ? "Play" : "Pause");
  byId("play").disabled = visible.length < 2;
}

function pause() {
  if (timer !== null) clearInterval(timer);
  timer = null;
  playbackState();
}

function draw() {
  const index = visible[cursor];
  const row = rows[index];
  const page = Math.floor(cursor / pageSize);
  const first = page * pageSize;
  const last = Math.min(first + pageSize, visible.length);
  const body = byId("events");
  const fragment = document.createDocumentFragment();
  for (let position = first; position < last; position += 1) {
    const current = rows[visible[position]];
    const tr = node("tr", null, fragment);
    tr.dataset.seq = current.seq;
    if (position === cursor) {
      tr.setAttribute("aria-selected", "true");
      tr.setAttribute("aria-current", "step");
    }
    button(current.seq, () => { pause(); move(position); }, node("td", null, tr));
    const event = node("td", current.kind, tr);
    node("small", "ID " + current.event_id, event);
    node("td", current.source + " / " + current.source_seq, tr);
    node("td", current.recipient, tr);
    node("td", current.produced_us, tr);
    node("td", current.delivered_us, tr);
    node("td", current.outcome, tr);
    node("td", current.rawRef?.path ?? "行内记录", tr);
  }
  body.replaceChildren(fragment);
  text("cursor", row ? "Seq " + row.seq + " · " + row.delivered_us + " virtual µs" : "No matching " + rowUnit);
  text("page", visible.length ? (first + 1) + "–" + last + " of " + visible.length : "No rows");
  byId("back").disabled = cursor === 0;
  byId("forward").disabled = cursor >= visible.length - 1;
  byId("previous-page").disabled = page === 0;
  byId("next-page").disabled = last === visible.length;
  byId("seek").disabled = visible.length < 2;
  byId("seek").max = String(Math.max(0, visible.length - 1));
  byId("seek").value = String(cursor);
  playbackState();
  showRow(row);
  if (model.suite) window.updateSuiteCursor?.(row);
}

function move(position) {
  cursor = Math.max(0, Math.min(position, visible.length - 1));
  draw();
}

function rowFilterValue(row, key) {
  return row.filterIds[key] ?? row.fixtureIds[key] ?? row[key];
}

function applyFilters() {
  pause();
  const active = [...filters].filter(([, select]) => select.value !== "");
  const index = visible[cursor];
  visible = rows.flatMap((row, position) =>
    active.every(([key, select]) => rowFilterValue(row, key) === select.value) ? [position] : []);
  move(visible.indexOf(index));
}

function clearFilters() {
  filters.forEach(select => { select.value = ""; });
  visible = rows.map((row, index) => index);
}

function populateFilters() {
  const labels = {
    kind: "Event kind", outcome: "Outcome", source: "Source", recipient: "Recipient", event_id: "Event ID",
    region: model.suite?"Region":"Fixture region", pid: model.suite?"PID":"Fixture pid", cid: model.suite?"CID":"Fixture cid",
    request_id: model.suite?"Request":"Fixture request", height: model.suite?"Height":"Fixture height",
  };
  const controls = byId("filters");
  Object.entries(labels).forEach(([key, label]) => {
    const values = new Set(rows.map(row => rowFilterValue(row, key)).filter(value => value !== undefined));
    if (!values.size) return;
    const container = node("label", label, controls);
    let field;
    if (values.size <= pageSize) {
      field = node("select", null, container);
      node("option", "All", field).value = "";
      values.forEach(value => { node("option", value, field).value = value; });
    } else {
      field = node("input", null, container);
      field.type = "search";
      field.placeholder = "Exact value, e.g. " + values.values().next().value;
    }
    field.dataset.filter = key;
    field.addEventListener("change", applyFilters);
    filters.set(key, field);
  });
  byId("filter-note").hidden = !!model.suite || !["region", "pid", "cid", "request_id", "height"].some(key => filters.has(key));
}

function showStreamMembers(items, parent, display) {
  for (const item of items) {
    if (display.count === pageSize) {
      display.truncated = true;
      return;
    }
    display.count += 1;
    const li = node("li", null, parent);
    fileButton(item.ref, li);
    if (item.members.length) showStreamMembers(item.members, node("ol", null, li), display);
  }
}

function showBoundedFacts(groups) {
  const target = byId("bounded-facts");
  target.hidden = !groups.length;
  function showEntry(entry, parent, heading) {
    node(heading, entry.label, parent);
    if (Object.keys(entry.facts).length) definitionList(entry.facts, node("dl", null, parent));
    for (const [label, ref] of Object.entries(entry.refs)) referenceButton(ref, parent, label);
  }
  for (const group of groups) {
    const section = node("section", null, target);
    showEntry(group, section, "h3");
    if (!group.details) continue;
    const details = node("details", null, section);
    node("summary", group.detailsLabel, details);
    const entries = node("ol", null, details);
    details.addEventListener("toggle", () => {
      entries.replaceChildren();
      if (details.open) group.details.forEach(entry => showEntry(entry, node("li", null, entries), "h4"));
    });
  }
}

function showObservations() {
  if (actual) {
    const observations = byId("observations");
    const groups = [
      ["Runtime outcome", actual.runtime],
      ["Recorded control evidence", actual.controls],
      ["Producer observation counts", actual.producerObservations],
    ];
    for (const [label, values] of groups) {
      if (!values || !Object.keys(values).length) continue;
      const block = node("div", null, observations);
      node("h3", label, block);
      definitionList(values, node("dl", null, block));
    }
    showBoundedFacts(actual.boundedFacts);
  } else {
    showP2Observations();
  }
  model.streams.forEach(stream => {
    const block = node("div", null, byId("streams"));
    node("p", stream.name + " · " + stream.availability, block);
    if (stream.ref) fileButton(stream.ref, block);
    if (stream.members.length) {
      const display = {count: 0, truncated: false};
      showStreamMembers(stream.members, node("ol", null, block), display);
      if (display.truncated) node("p", "First " + pageSize + " member references. See the original index for the full list.", block);
    }
  });
}

function showP2Observations() {
  const groups = [
    ["Physical fault diagnostics", ["fault_receipts"]],
    ["Signer knowledge and decisions", ["probe_rounds", "signer_decisions"]],
    ["Control outcome · APPLIED / NOOP / FAILED", ["public_bytes", "l1_transactions_receipts"]],
    ["Ready and Enter", ["identity_journals"]],
    ["Final proof observation", ["identity_journals", "public_bytes"]],
    ["Regional delivery", ["identity_journals", "public_bytes"]],
    ["PublicComplete / q_avail", ["public_bytes"]],
    ["G acceptance and first physical recovery block", ["g_rows"]],
    ["Inbox and DA", ["inbox_rows", "da_frames", "l1_transactions_receipts"]],
    ["Independent D execution", ["d_rows"]],
  ];
  groups.forEach(([label, names]) => {
    const block = node("div", null, byId("observations"));
    node("h3", label, block);
    node("p", "Unknown in pinned FS04", block);
    names.forEach(name => {
      const stream = streams.get(name);
      node("p", name + " · " + stream.availability, block);
      if (stream.ref) fileButton(stream.ref, block);
    });
  });
}

function showReport() {
  model.assertions.forEach(assertion => {
    const details = node("details", null, byId("assertions"));
    const heading = node("summary", assertion.id + " · ", details);
    verdict(node("strong", null, heading), assertion.verdict);
    if (assertion.sourceURL) {
      const a=node("a",assertion.sourcePointer+" · 打开判定原件",details);
      a.href=assertion.sourceURL;a.target="_blank";a.rel="noopener";
    }
    node("pre", assertion.raw, details);
    const shown = new Set();
    assertion.refs.forEach(ref => {
      const key = positionKey(ref) + "\n" + (ref.trace_seq ?? "");
      if (!shown.has(key)) referenceButton(ref, details);
      shown.add(key);
    });
  });
  model.gaps.forEach(gap => node("li", gap, byId("gaps")));
  model.missingIntervals.forEach(ref => referenceButton(ref, byId("missing-intervals")));
  text("difference", model.firstDifferenceValue);
  text("summary", model.summary);
  if (actual) {
    text("report-label", model.resume ? "封存报告" : "Exact companion report text");
    text("gaps-label", "Missing facts");
    byId("coverage-panel").hidden = true;
    const reportPanel = byId("report-panel");
    if (actual.reportFiles) {
      reportPanel.hidden = true;
      const files = byId("report-files");
      files.hidden = false;
      for (const [label, path] of Object.entries(actual.reportFiles)) {
        const link = node("a", label, node("li", null, files));
        link.href = path;
        link.download = path;
      }
    } else {
      reportPanel.addEventListener("toggle", () => {
        if (reportPanel.open && !byId("report").firstChild) text("report", model.report);
      });
    }
    if (actual.deadline) {
      const comparison = byId("deadline-comparison");
      definitionList(actual.deadline, comparison);
      comparison.hidden = false;
    }
  } else {
    text("report", model.report);
    text("coverage", model.coverage);
  }
}

function showProvenance() {
  const label = model.sample;
  if (label.sample) {
    text("sample-banner", "SAMPLE / component fixture" + (label.synthetic ? " · SYNTHETIC" : ""));
    byId("sample-banner").hidden = false;
  }
  text("run", model.case + " · " + model.binding["Archive backend"] + " · " + model.binding["Attempt ID"]);
  verdict(byId("verdict"), model.verdict);
  let statuses;
  if (actual) {
    if(model.resume){
      text("result-label",model.suite.localInput?"本地 trace":"封存独立报告");
      byId("axes").setAttribute("aria-label","RESUME 归档来源");
      statuses={"封存独立报告":model.suite.reportVerdict,"证据完整性":actual.evidenceIntegrity};
    }else{
      text("result-label", model.suite?.localInput ? "本地 trace" : model.suite ? "FS04 正式 gate" : "FS04 scoped verdict");
      byId("axes").setAttribute("aria-label", "FS04 companion statuses");
      statuses = {"Whole F1 suite": actual.suiteVerdict, "Evidence integrity": actual.evidenceIntegrity};
      if (model.suite) statuses = {"Whole F1 suite": actual.suiteVerdict, "Companion report": model.suite.reportVerdict, "Local case": model.suite.local, "Evidence integrity": actual.evidenceIntegrity};
    }
    text("attribution", actual.codeAttribution);
    byId("attribution-panel").hidden = false;
    byId("scope-panel").hidden = true;
    byId("notice-panel").hidden = !label.sample;
    text("last", "Last event");
  } else {
    text("sut-count", "SUT cases executed · " + model.sutCount);
    const axes = {
      correctness: "Correctness", service_commitments: "Service commitments", evidence: "Evidence", coverage: "Coverage",
    };
    statuses = Object.fromEntries(Object.entries(model.axes).map(([axis, value]) => [axes[axis], value]));
    text("scope", JSON.stringify(model.scope, null, 2));
  }
  Object.entries(statuses).forEach(([label, value]) => {
    const card = node("div", null, byId("axes"));
    node("span", label, card);
    verdict(node("strong", null, card), value);
  });
  if (model.suite?.localInput || model.resume) byId("attribution-panel").hidden=true;
  definitionList({
    ...model.binding,
    "Archive provenance": model.provenance,
    ...(!actual ? {"FS04 provenance": model.scope.archive_provenance, "F1 conformance": model.scope.f1_conformance,
      "Fixture notice SHA-256": label.notice_sha256 ?? "Unknown"} : {}),
  }, byId("binding"));
  text("notice", label.notice ?? "No fixture notice supplied.");
  text("report-binding", model.reportBinding);
  text("limits", model.limits);
  text("wall-pause", model.wallPause);
  text("archive", model.archive);
  text("viewer-source", model.viewerSource);
}

byId("play").addEventListener("click", () => {
  if (model.suite) window.stopKeyPlay?.();
  if (timer !== null) {
    pause();
    return;
  }
  if (cursor >= visible.length - 1) move(0);
  timer = setInterval(() => {
    if (cursor < visible.length - 1) move(cursor + 1);
    if (cursor >= visible.length - 1) pause();
  }, 450);
  playbackState();
});
byId("back").addEventListener("click", () => { pause(); move(cursor - 1); });
byId("forward").addEventListener("click", () => { pause(); move(cursor + 1); });
byId("seek").addEventListener("input", event => { pause(); move(Number(event.target.value)); });
byId("previous-page").addEventListener("click", () => { pause(); move((Math.floor(cursor / pageSize) - 1) * pageSize); });
byId("next-page").addEventListener("click", () => { pause(); move((Math.floor(cursor / pageSize) + 1) * pageSize); });
byId("last").disabled = !rows.length;
byId("last").addEventListener("click", () => { pause(); clearFilters(); move(rows.length - 1); });
byId("first-difference").disabled = !model.firstDifference.length;
byId("first-difference").addEventListener("click", () => inspect(model.firstDifference[0]));

text("trace-range", rows.length
  ? rows.length + " decoded " + rowUnit + " · seq " + rows[0].seq + "–" + rows[rows.length - 1].seq
  : "No decoded " + rowUnit + " available");
if (model.cutConflict) {
  text("cut-conflict", "FS04 cut conflict · " + model.cutConflict);
  byId("cut-conflict").hidden = false;
}
if (model.suite) {
  window.stopReplay = () => { pause(); window.stopKeyPlay?.(); };
  window.mountSuiteControls(model, inspect, seq => {
    pause(); clearFilters(); move(traceSequences.get(String(seq)) ?? 0);
  });
}
populateFilters();
showProvenance();
showObservations();
showReport();
draw();
}

if (byId("replay-data")) mountReplay(JSON.parse(byId("replay-data").textContent));
