"use strict";
const $ = id => document.getElementById(id);
const names = {
  K1: ["K1 · 备用区掉线", "观察当前区保持生产，以及下一职责停滞后的换区。"],
  K2: ["K2 · 两次停产", "追踪第一次 A → B，以及恢复后的 A 在第二次控制中重新获选。"],
  "K2-pause": ["K2 · 暂停对照", "在首次受控 Grant 前暂停墙钟 650 ms。"],
  K3: ["K3 · Force 在途时常规交接", "对照发送控制与实际生效的位置，查看激活时采用的实体锚。"],
  K4: ["K4 · 预算用尽后停止", "查看目标掉线后的职责与公共 HALT；恢复心跳后继续观察至 46 秒。"],
  long: ["长测 · 暂停处的轨迹", "固定种子 20261128。这里只展示用户暂停前已记录的事件。"],
  timed: ["长测 · 一小时效率试验", "固定种子 20261128。时间轴取自本次实际保留的完整事件行。"]
};
const region = i => ["A", "B", "C"][i] ?? "未知";
const seconds = t => (t / 1000000).toFixed(6).replace(/\.?0+$/, "") || "0";
const element = (tag, text) => Object.assign(document.createElement(tag), {textContent: text});
const kinds = {duty:"常规交接",force:"Force",fault:"故障与恢复",freeze:"冻结前缀",halt:"HALT"};
const typeOf = event => event[2] === "duty" && event[3] === "Force" ? "force" : event[2];
const batches = {reachability:"可达", participation:"参与"};
let run, time = 0;

function operation(op) {
  if (op.op in batches) {
    const members = Array.from({length:5}, (_, n) => n).filter(n => op.mask & (1 << n));
    return region(op.region) + " " + batches[op.op] + " " + members.length + "/5";
  }
  if (op.op === "production" || op.op === "publication") {
    return region(op.region) + (op.op === "production" ? " 生产" : " 发布") + (op.enabled ? "开启" : "关闭");
  }
  if (op.op === "service") return op.service + (op.available ? " 可用" : " 暂停");
  if (op.op === "reader_material") return op.reader + " " + op.object_key + (op.available ? " 补齐" : " 暂扣");
  if (op.op === "lose_broadcast_reply") return "丢弃 " + op.lane + " 的广播应答";
  return op.op;
}
function describe(e) {
  if (e[2] === "duty") return kinds[typeOf(e)] + " · " + region(e[4]) + " → " + region(e[5])
    + " · 锚 h" + e[6] + " · β" + e[7].beta + "/r" + e[7].r
    + " · 窗口 h" + e[8].h_min + "–" + e[8].h_max;
  if (e[2] === "fault") return e[3].map(operation).join("，");
  if (e[2] === "freeze") return "冻结已接纳的 G 前缀至 h" + e[3];
  return "公共 HALT";
}
function evidenceLink(text, path) {
  if (location.protocol !== "file:") {
    const ref = element("span", text);
    ref.title = path;
    return ref;
  }
  const a = element("a", text);
  a.href = (forceOverview.evidenceBase || "../../../") + path;
  a.target = "_blank";
  a.rel = "noopener";
  return a;
}
function showEvents() {
  const rows = $("rows");
  rows.replaceChildren();
  const filtered = run.events.filter(e => $("filter").value === "all" || typeOf(e) === $("filter").value);
  for (const e of filtered) {
    const tr = document.createElement("tr");
    tr.dataset.time = e[0];
    const jump = element("button", seconds(e[0]));
    jump.title = "跳转到此虚拟时刻";
    jump.onclick = () => setTime(e[0]);
    tr.insertCell().append(jump);
    tr.insertCell().textContent = describe(e);
    const raw = run.source + "/runtime/trace-raw/" + String(e[1]).padStart(8, "0") + ".json";
    tr.insertCell().append(evidenceLink("#" + e[1], raw));
    rows.append(tr);
  }
  if (!filtered.length) {
    const cell = rows.insertRow().insertCell();
    cell.colSpan = 3;
    cell.textContent = "此运行没有记录这类事件。";
  }
}
function plot() {
  const canvas = $("chart"), box = canvas.getBoundingClientRect(), w = box.width, h = box.height;
  if (!w || !h) return;
  const scale = window.devicePixelRatio || 1;
  canvas.width = Math.round(w * scale);
  canvas.height = Math.round(h * scale);
  const c = canvas.getContext("2d");
  c.scale(scale, scale);
  const maxH = Math.max(1, ...Object.values(run.series).flat().map(p => p[1]));
  const yMax = Math.max(4, Math.ceil(maxH / 4) * 4);
  const X = t => 38 + t / run.end * (w-55), Y = n => h-28 - n/yMax*(h-50);
  function segment(x1,y1,x2,y2,color) {
    c.strokeStyle=color; c.beginPath(); c.moveTo(x1,y1); c.lineTo(x2,y2); c.stroke();
  }
  c.font="12px system-ui"; c.fillStyle="#adbac7"; c.textAlign="right";
  for(let n=0;n<=4;n++){
    const y=Y(yMax*n/4);
    segment(36,y,w-17,y,"#34434f"); c.fillText(String(yMax*n/4),30,y+4);
  }
  for(let n=0;n<=4;n++){
    const t=run.end*n/4;
    c.textAlign=n===4?"right":"center";
    c.fillText((t/1e6).toFixed(1)+"s",X(t),h-6);
  }
  for (const e of run.events.filter(e => ["force","halt"].includes(typeOf(e)))) {
    const x=X(e[0]); c.setLineDash([2,4]); segment(x,18,x,h-28,"#cf7d80"); c.setLineDash([]);
    c.fillStyle="#eda3a4"; c.textAlign="center"; c.fillText(kinds[typeOf(e)],x,13);
  }
  for(const [key,color,dash] of [["G","#82dfd1",[]],["d-a","#ffbb72",[]],["d-b","#baa8fe",[4,4]]]) {
    c.beginPath(); c.setLineDash(dash); c.lineWidth=key==="d-a"?3:1.7; c.strokeStyle=color;
    let prev=0; c.moveTo(X(0),Y(0));
    for(const p of run.series[key]) {c.lineTo(X(p[0]),Y(prev)); c.lineTo(X(p[0]),Y(p[1])); prev=p[1];}
    c.lineTo(X(run.end),Y(prev)); c.stroke();
  }
  c.lineWidth=1; c.setLineDash([5,3]); segment(X(time),20,X(time),h-28,"#f2f5f7"); c.setLineDash([]);
}
function setTime(t) {
  time=Math.round(Math.max(0,Math.min(run.end,t)));
  $("time").value=time; $("clock").value=seconds(time);
  const values=[];
  for(const [label,key] of [["G","G"],["D-A","d-a"],["D-B","d-b"]]){
    const rows=run.series[key].filter(r=>r[0]<=time);
    values.push(label+"  h"+(rows.length?rows[rows.length-1][1]:0));
  }
  const forces=run.events.filter(e=>typeOf(e)==="force" && e[0]<=time);
  values.push("已激活 Force  "+forces.length+" 次");
  const duty=run.events.filter(e=>e[0]<=time && (e[2]==="duty" || e[2]==="halt")).at(-1);
  if(duty) values.push(duty[2]==="halt" ? "生产已 HALT" :
    "当前职责  "+region(duty[5])+" · β"+duty[7].beta+"/r"+duty[7].r);
  $("values").replaceChildren(...values.map(v=>element("span",v)));
  for(const row of $("rows").rows) row.classList.toggle("selected",Number(row.dataset.time)===time);
  plot();
}
function select(name) {
  run=forceOverview.cases.find(c=>c.name===name) || forceOverview.cases[0];
  $("name").textContent=names[run.name][0];
  $("summary").textContent=names[run.name][1]+(run.name==="K2-pause"?" 独立配对判定 "+forceOverview.pair+"。":"");
  $("status").textContent=run.verdict==="USER_PAUSED"?"用户暂停 · 未整场验收":"独立判定 "+run.verdict;
  if(run.name==="timed"){
    const virtual=run.end/1000000;
    const ratio=virtual>0 ? "，平均每推进 1 个虚拟秒用 "+(forceOverview.elapsed/virtual).toFixed(2)+" 个墙钟秒" : "";
    $("summary").textContent+=" 实际运行 "+Number(forceOverview.elapsed).toFixed(1)+" 墙钟秒，推进 "+seconds(run.end)+" 虚拟秒"+ratio+"。";
    $("status").textContent=run.verdict==="WALL_TIME_LIMIT"?"已达墙钟限时 · 前缀回放":"运行结束 · "+run.verdict;
  }
  $("status").classList.toggle("paused",!run.gate);
  $("detail").hidden=!run.gate;
  $("detail").href="details.html?case="+encodeURIComponent(run.name);
  for(const btn of $("cases").children)btn.setAttribute("aria-pressed",String(btn.dataset.name===run.name));
  $("time").max=run.end;
  $("clock").max=seconds(run.end);
  $("filter").value="all";
  $("evidence").replaceChildren(evidenceLink("运行清单",run.source+"/manifest.json"));
  if(run.gate) $("evidence").append(" · ",evidenceLink("独立判定",run.gate));
  $("evidence").append(" · 记录至事件 #"+run.seq+"，虚拟 "+seconds(run.end)+" 秒。");
  showEvents(); setTime(run.end);
}
for (const item of forceOverview.cases) {
  const btn=element("button",item.name==="timed"?"一小时实测":item.name==="long"?"长测前缀":item.name==="K2-pause"?"K2 暂停对照":item.name);
  btn.dataset.name=item.name;
  btn.onclick=()=>{location.hash=item.name; select(item.name);};
  $("cases").append(btn);
}
$("rev").textContent="版本 "+forceOverview.candidate.slice(0,7)+" · 单机仿真";
$("filter").onchange=()=>{showEvents();setTime(time);};
$("time").oninput=()=>setTime(Number($("time").value));
$("clock").onchange=()=>{
  const t=$("clock").valueAsNumber;
  setTime(Number.isFinite(t)?t*1000000:time);
};
$("time").onkeydown=e=>{
  if(e.key==="ArrowLeft"||e.key==="ArrowRight"){
    e.preventDefault(); setTime(time+(e.key==="ArrowLeft"?-1:1)*(e.shiftKey?10000:1000000));
  }
};
$("chart").onclick=e=>{
  const r=e.currentTarget.getBoundingClientRect();
  setTime((e.clientX-r.left-38)/(r.width-55)*run.end);
};
window.addEventListener("resize",()=>plot());
window.addEventListener("hashchange",()=>{
  const name=location.hash.slice(1);
  if(name!==run.name) select(name);
});
select(location.hash.slice(1));
