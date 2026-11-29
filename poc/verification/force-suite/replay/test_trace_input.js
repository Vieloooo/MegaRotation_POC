// Run with Node 22+; no browser, SDK or dependencies.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const load = vm.runInNewContext(fs.readFileSync(path.resolve(__dirname, "../../../web/force-suite/trace_input.js"), "utf8")+"\nTraceInput.load", {TextEncoder,TextDecoder,crypto:require("node:crypto").webcrypto});
const file=(value,name="case.json")=>new File([typeof value==="string"?value:JSON.stringify(value)],name);

(async()=>{
  const portable={version:"fs06-replay-v1",initial_state:{reading:null}, events:[
    {seq:10,tick_us:"9007199254740993",kind:"FutureKind",lane:"新轨",state:{reading:12}},
    {seq:"9007199254740999",tick_us:"9007199254740993",kind:"AnotherKind",state:{reading:null}}
  ]};
  const model=await load(file(portable));
  assert.equal(model.rows[1].seq,"9007199254740999");
  assert.equal(model.rows[0].delivered_us,"9007199254740993");
  assert.equal(model.suite.changes[1][2],null);
  assert.equal(model.verdict,"未提供独立判定");
  await assert.rejects(()=>load(file({...portable,events:[portable.events[1],portable.events[0]]})),/逆序/);
  await assert.rejects(()=>load(file('{"seq":1,"tick_us":1.00000000000000000001,"kind":"Future"}')),/整数/);
  const line='{"kind":"探测","seq":4,"tick_us":11}';
  const m=await load(file(line+"\r\n","trace.jsonl"));
  assert.equal(m.rows[0].byteEnd,Buffer.byteLength(line)+2);
  console.log("Accepted future kinds, original precision, state clearing and UTF-8 spans; rejected invalid order and fractional time.");
})().catch(err=>{console.error(err);process.exitCode=1;});
