"use strict";

const {createHash, webcrypto} = require("node:crypto");
const {readFileSync} = require("node:fs");
const {join, dirname} = require("node:path");
const {fileURLToPath} = require("node:url");
const {gunzipSync} = require("node:zlib");
const {createContext, runInContext} = require("node:vm");
const assert = require("node:assert/strict");

const filename = process.argv[2];
assert.ok(filename, "pass the exported index.html");
const page = readFileSync(filename, "utf8");
const sources = JSON.parse(readFileSync(join(dirname(filename), "provenance.json")));
const web = join(__dirname, "../../web/force-suite");
const context = createContext({TextDecoder, TextEncoder, crypto:webcrypto, seconds:time=>String(time)});
for (const name of ["resume.js", "trace_input.js"]) {
  runInContext(readFileSync(join(web, name), "utf8"), context, {filename:name});
}
const {build, readPrefix} = runInContext("ResumeReplay", context);
const {load} = runInContext("TraceInput", context);
const sha256 = data => createHash("sha256").update(data).digest("hex");
const packedRuns = new Map();
const expected = ["E1","E2","E3a","E3b","P1","B1","B1-batcher-b31","E2-fourth-enter","E2-first-slot-miss",
  "B1-certifier-b32","E2-E-first","E2-B-first","B1-recovery-b61","P1-path-late","E2-pause"];
assert.deepEqual(sources.runs.map(r=>r.id),expected);
assert.deepEqual(Array.from(page.matchAll(/data-case="([^"]+)"/g),match=>match[1]),expected);
for(const [path,pin] of Object.entries(sources.viewer_sources)){
  const bytes=readFileSync(join(__dirname,"../../..",path));
  assert.equal(bytes.length,pin.bytes,path);
  assert.equal(sha256(bytes),pin.sha256,path);
}
for(const run of sources.runs){
  const match=page.match(new RegExp('id="data-'+run.id+'" data-sha256="([a-f0-9]+)">([A-Za-z0-9+/=]+)</script>'));
  assert.ok(match,run.id);
  const payload=Buffer.from(match[2],"base64");
  assert.equal(sha256(payload),match[1],run.id);
  assert.equal(match[1],run.compressed_sha256,run.id);
  assert.equal(payload.length,run.compressed_bytes);
  const data=JSON.parse(gunzipSync(payload));
  assert.equal(data.provenance.id,run.id);
  assert.equal(data.provenance.manifest.sha256,run.manifest.sha256);
  assert.equal(data.provenance.reports[0].status,"PASS");
  assert.equal(data.runtime.length,run.trace_rows);
  assert.equal(data.positioned.length,run.positioned_rows);
  assert.ok(data.provenance.missing.length);
  if(["E1","E2","E3a","E3b","E2-fourth-enter","B1-recovery-b61","E2-pause"].includes(run.id))
    packedRuns.set(run.id,data);
}

function seek(caseId){
  const model=build(packedRuns.get(caseId),sources.pair);
  const indices=new Map(model.rows.map((row,i)=>[row.seq,i]));
  const events=model.resume.updates.map(e=>({...e,order:indices.get(e.seq)}));
  return seq=>{
    assert.ok(indices.has(String(seq)),"unknown seq "+seq+" in "+caseId);
    return readPrefix(events,indices.get(String(seq)));
  };
}

const e2=seek("E2");
assert.equal(e2(9830).facts.get("duty").value.cause,"HALT");
assert.equal(e2("e27541").facts.get("broadcast").value.rpc_result,
  "0x97aab861e85de30ed26d975e459dcff91a165941fb628869304114f2df232ec5");
assert.equal(e2("e28404").facts.get("cut-d_a").value.resume_position.block,32);
assert.equal(e2("e32417").facts.get("apply-gfr_a").value.position.log,1);
assert.equal(e2("e32417").facts.has("apply-gfr_b"),false);
assert.equal(e2("e32455").facts.get("apply-gfr_b").value.position.block,32);
assert.equal(Math.max(...e2(54105).chains.get("d_b").keys()),77);
assert.equal(Math.max(...e2(54111).chains.get("d_b").keys()),79);
assert.equal(e2(54111).facts.has("endpoint"),false);
for(const seq of [54112,"e48190"]){
  const result=e2(seq);
  assert.equal(result.facts.get("endpoint").value.height,79);
  assert.equal(result.facts.get("regular-first").value.height,79);
  const rows=[...result.chains.values()].map(blocks=>blocks.get(79));
  assert.ok(rows.every(row=>row.hash===rows[0].hash && row.root===rows[0].root));
}
assert.equal(e2(54105).facts.has("endpoint"),false);

const fourth=seek("E2-fourth-enter");
assert.equal(fourth(38888).facts.get("first-padding").value.height,69);
assert.equal(fourth(38888).facts.has("first-physical"),false);
assert.equal(fourth(38889).facts.get("first-physical").value.height,70);
assert.equal(fourth("e37031").facts.get("first-physical").value.height,70);
assert.equal(fourth("e37031").chains.get("gfr_a").get(69).kind,"补位");
assert.equal(fourth("e37031").chains.get("gfr_a").get(70).kind,"实体");

const late=seek("B1-recovery-b61");
const hold=late("b1").facts.get("boundary-hit").value;
const release=late("b2").facts.get("boundary-release").value;
assert.equal(hold.raw_tx_sha256,release.raw_tx_sha256);
assert.equal(hold.action_id,release.action_id);
assert.equal(release.actual_next_block,61);
assert.equal(release.first,71);
assert.equal(release.last,71);
const slot61=late("e126719").facts.get("transaction-batch").value;
assert.equal(slot61.first,71);
assert.equal(slot61.last,71);
assert.equal(slot61.position.block,61);
const next=packedRuns.get("B1-recovery-b61").positioned.find(row=>
  row[2]==="l1_transaction" && row[12].position?.block===62 && row[12].first===72);
assert.ok(next);
assert.equal(next[12].last,73);

const normal=packedRuns.get("E2").provenance, paused=packedRuns.get("E2-pause").provenance;
assert.equal(normal.run_id,paused.run_id);
assert.notEqual(normal.manifest.sha256,paused.manifest.sha256);
assert.notEqual(normal.trace.sha256,paused.trace.sha256);
assert.equal(seek("E2-pause")("e1444").facts.get("wall").value.wall_pause.elapsed_us,650811);
assert.equal(sources.pair.status,"MATCH");
assert.equal(Object.values(sources.pair.streams).length,6);
assert.ok(Object.values(sources.pair.streams).every(stream=>stream.status==="MATCH"));
const e3bReasons=packedRuns.get("E3b").boundary.map(row=>row[5].reason);
assert.equal(e3bReasons.length,24);
assert.equal(e3bReasons.filter(reason=>reason==="one_finalized_empty_heartbeat").length,6);
assert.equal(e3bReasons.filter(reason=>reason==="same_object_reoffered").length,9);
for(const id of ["E1","E3a"]){
  assert.ok(packedRuns.get(id).assertions.some(a=>a.check_id==="case/zero-controls" && a.status==="PASS"));
}

async function rawImport(){
  const raw=[
    {seq:11,tick_us:500,kind:"ResumePublicHalt",detail:{height:2,position:{kind:"Expire",key_us:49}}},
    {seq:12,tick_us:500,kind:"ResumeHistoricalCut",detail:{reader:"d_a",position:{block:32,tx:0,log:1}}},
    {seq:13,tick_us:500,kind:"ResumeActivated",detail:{target:{anchor:{block:{height:68}}}}},
  ];
  const bytes=Buffer.from(raw.map(e=>JSON.stringify(e)).join("\n")+"\n");
  const file={name:"trace.jsonl",arrayBuffer:async()=>bytes};
  const model=await load(file);
  assert.equal(model.verdict,"未提供独立判定");
  assert.ok(model.suite.localInput);
  assert.equal(model.resume.updates[1].key,"cut-d_a");
  assert.equal(model.resume.updates[2].value.height,68);
  assert.equal(model.rows[0].file.locator,"bytes:0:"+(Buffer.byteLength(JSON.stringify(raw[0]))+1));
  const bad=Buffer.from(raw.slice().reverse().map(e=>JSON.stringify(e)).join("\n")+"\n");
  await assert.rejects(load({...file,arrayBuffer:async()=>bad}),/逆序/);

  const e1=packedRuns.get("E1").provenance;
  const original=readFileSync(fileURLToPath(new URL(e1.trace.path,e1.archiveURL)));
  const imported=await load({...file,arrayBuffer:async()=>original});
  assert.equal(imported.binding["文件 SHA-256"],e1.trace.sha256);
  assert.equal(imported.rows.length,e1.trace_rows);
  assert.ok(imported.resume.updates.some(e=>e.key==="fault"));
  assert.equal(imported.assertions.length,0);
}
rawImport().then(()=>console.log("15 sealed runs, report and viewer pins, prefix rollback, padding, b61, E2 pause and local import passed"))
  .catch(error=>{console.error(error);process.exitCode=1;});
