"use strict";

const el = id => document.getElementById(id);
const node = (tag, text) => Object.assign(document.createElement(tag), {textContent: text});
const tracks = {
  gfr_a: ["G-A", "#71e7d4", []],
  gfr_b: ["G-B", "#99c1ff", [6, 4]],
  d_a: ["D-A", "#ffbd75", []],
  d_b: ["D-B", "#d7a9ff", [3, 3]],
};
const phaseGroups = {
  broadcast: ["RESUME 广播", "#f2c36b"],
  inclusion: ["L1 收录", "#6ebdff"],
  finalized: ["L1 Finalized", "#e5a1fb"],
  activation: ["激活", "#8ee8ab"],
};
const phaseGroup = phase => ["public_activation","activation_record","application"].includes(phase) ? "activation" : phase;
const purposes = {
  E1: "观察排序短停时旧块的交付。",
  E2: "观察排序长停、公共 HALT 与 D 推进后的治理。",
  E3a: "观察断续排序期间原链的交付。",
  E3b: "观察空心跳、排队原件与恢复后的交付。",
  P1: "观察排序仍运行时共享发布中断的影响。",
  B1: "观察 G 继续生产时，旧批次与 D 原生窗口的位置关系。",
  "B1-batcher-b31": "观察旧批在原生窗口最后一块附近的交付。",
  "E2-fourth-enter": "观察恢复会话中第四名参与者晚到的过程。",
  "E2-first-slot-miss": "观察首槽缺少锚材料时副本准备与出块的过程。",
  "B1-certifier-b32": "观察 Certifier 中断及旧批次重新进入 L1。",
  "E2-E-first": "对照排序先恢复时治理如何观察交付服务。",
  "E2-B-first": "对照 Batcher 先恢复时治理如何观察排序证据。",
  "B1-recovery-b61": "检查恢复首批在父窗口末块的实际收录范围。",
  "P1-path-late": "观察发布进程恢复与签署人获得路径证据之间的延迟。",
  "E2-pause": "对照首个受控 Grant 前暂停墙钟的运行。",
};
let run, time = 0, phaseRows = [];
const seconds = tick => (tick / 1000000).toFixed(6).replace(/\.?0+$/, "");
const caseLabel = id => id === "E2-pause" ? "E2 暂停" : id;

function detailURL(seq) {
  const query = new URLSearchParams({case:run.id});
  if (seq != null) query.set("seq",seq);
  return "../resume-replay.html?"+query;
}

function draw(series) {
  const canvas = el("chart"), box = canvas.getBoundingClientRect();
  const {width,height} = box;
  if (!width || !height) return;
  const scale = window.devicePixelRatio || 1;
  canvas.width = Math.round(width * scale);
  canvas.height = Math.round(height * scale);
  const c = canvas.getContext("2d");
  c.scale(scale,scale);
  const top = 14, bottom = height-30, left = 37, right = width-12;
  const maxHead = Math.max(0,...Object.values(series).flatMap(rows=>rows.map(row=>row[1])));
  const yMax = Math.max(4,Math.ceil(maxHead/4)*4);
  const x = tick=>left+tick/Math.max(1,run.end)*(right-left);
  const y = h=>bottom-h/yMax*(bottom-top);
  function line(x0,y0,x1,y1,color) {
    c.strokeStyle=color; c.beginPath(); c.moveTo(x0,y0); c.lineTo(x1,y1); c.stroke();
  }
  c.font="14px system-ui"; c.fillStyle="#c5d0dd"; c.textAlign="right";
  for (let i=0;i<=4;i++){
    const h=yMax*i/4, py=y(h);
    line(left,py,right,py,"#34434f");
    c.fillText(String(h),left-7,py+4);
    const px=x(run.end*i/4);
    c.textAlign=i===0?"left":i===4?"right":"center";
    c.fillText((run.end*i/4000000).toFixed(1)+"s",px,height-6);
    c.textAlign="right";
  }
  for (const marker of run.milestones) {
    const tick=marker.public_key_us??marker.tick;
    if(tick<0 || tick>run.end)continue;
    c.globalAlpha=marker.tick <= time ? .72 : .28;
    c.lineWidth=1.8;
    c.setLineDash(marker.phase==="public_activation"?[3,3]:[]);
    line(x(tick),top,x(tick),bottom,phaseGroups[phaseGroup(marker.phase)][1]);
  }
  c.globalAlpha=1;
  for (const [key,points] of Object.entries(series)){
    if (!points.length) continue;
    const [,color,dash]=tracks[key];
    c.beginPath(); c.setLineDash(dash); c.lineWidth=2.2; c.strokeStyle=color;
    let prior=points[0][1];
    c.moveTo(x(points[0][0]),y(prior));
    for (const [tick,head] of points.slice(1)){
      c.lineTo(x(tick),y(prior)); c.lineTo(x(tick),y(head)); prior=head;
    }
    c.lineTo(x(time),y(prior)); c.stroke();
    c.fillStyle=color; c.beginPath(); c.arc(x(time),y(prior),3,0,Math.PI*2); c.fill();
  }
  c.lineWidth=1; c.setLineDash([3,3]); line(x(time),top,x(time),bottom,"#edf4fb");
}

function showPhases() {
  const grid=el("phase-grid");
  phaseRows=[];
  grid.replaceChildren();
  el("phase-empty").hidden=run.milestones.length>0;
  if(!run.milestones.length)return;
  for(const [group,[title,color]] of Object.entries(phaseGroups)){
    const card=node("div","");
    card.className="phase-card";
    card.dataset.group=group;
    card.style.setProperty("--phase",color);
    card.append(node("h5",title));
    const markers=run.milestones.filter(marker=>phaseGroup(marker.phase)===group);
    if(!markers.length)card.append(node("p","未记录"));
    for(const marker of markers){
      const row=node("div","");
      row.className="phase-row";
      row.dataset.phase=marker.phase;
      row.dataset.seq=marker.seq;
      row.dataset.tick=marker.tick;
      const publicKey=marker.public_key_us;
      if(marker.reader){
        row.dataset.reader=marker.reader;
        row.append(node("p",tracks[marker.reader][0]+" 实际应用"));
      }else if(publicKey!=null) {
        row.append(node("p","公共激活键 "+seconds(publicKey)+" s"));
      }else if(marker.phase==="activation_record"){
        row.append(node("p","激活记录"));
      }
      const actions=node("div",""); actions.className="phase-actions";
      const jump=node("button",(publicKey!=null?"记录 ":"")+seconds(marker.tick)+" s");
      jump.type="button";jump.dataset.seek=marker.tick;
      jump.setAttribute("aria-label","跳转到记录的 "+seconds(marker.tick)+" 虚拟秒");
      jump.onclick=()=>setTime(marker.tick);
      const link=node("a","#"+marker.seq);
      link.href=detailURL(marker.seq);
      actions.append(jump,link);
      row.append(actions);
      if(marker.position){
        const {block,tx,log}=marker.position;
        const where=block==null?[]:["b"+block];
        if(tx!=null)where.push("tx"+tx);
        if(log!=null)where.push("log"+log);
        if(where.length)row.append(node("p",where.join("/")));
      }
      const pending=node("span",publicKey!=null?"尚未到达该记录时刻":"尚未到达");
      pending.className="phase-pending";
      row.append(pending);
      phaseRows.push({row,pending,tick:marker.tick});
      card.append(row);
    }
    grid.append(card);
  }
}

function updatePhases() {
  for(const {row,pending,tick} of phaseRows){
    row.dataset.reached=String(tick<=time);
    pending.hidden=tick<=time;
  }
}

function eventRows() {
  const filter=el("filter").value, body=el("rows");
  const rows=[];
  for (const [tick,seq,group,text,kind] of run.events){
    if (tick>time) break;
    if (filter!=="all" && group!==filter) continue;
    const row=document.createElement("tr");
    row.dataset.time=tick; row.dataset.seq=seq; row.dataset.kind=kind;
    row.classList.toggle("selected",tick===time);
    const jump=node("button",seconds(tick));
    jump.type="button"; jump.setAttribute("aria-label","跳转到 "+seconds(tick)+" 虚拟秒");
    jump.onclick=()=>setTime(tick,seq);
    row.insertCell().append(jump);
    row.insertCell().textContent=text;
    const link=node("a","#"+seq); link.href=detailURL(seq); row.insertCell().append(link);
    rows.push(row);
  }
  if (!rows.length){
    const row=document.createElement("tr"), cell=row.insertCell();
    cell.colSpan=3; cell.textContent="当前刻度前没有符合筛选的事件。";
    rows.push(row);
  }
  body.replaceChildren(...rows);
}

function atCursor() {
  return Object.fromEntries(Object.entries(run.tracks).map(([key,points])=>[key,points.filter(point=>point[0]<=time)]));
}

function setTime(t, focusSeq) {
  time=Math.round(Math.max(0,Math.min(run.end,t)));
  el("time").value=time; el("clock").value=seconds(time);
  const series=atCursor(), readings=[];
  for (const [key,[name,color]] of Object.entries(tracks)){
    const card=node("div","");
    card.dataset.reader=key;
    card.style.setProperty("--track",color);
    const latest=series[key].at(-1);
    card.append(node("span",name), node("strong",latest?"h"+latest[1]:"未记录"));
    if (latest) {
      const link=node("a",seconds(latest[0])+" s · #"+latest[2]);
      link.href=detailURL(latest[2]);card.append(link);
    }
    readings.push(card);
  }
  el("values").replaceChildren(...readings);
  el("zero-control").hidden=!(run.zero_control==="PASS" && time===run.end);
  el("zero-control").textContent="独立报告在完整运行中确认零控制。";
  updatePhases();
  eventRows();
  if(focusSeq)el("rows").querySelector('tr[data-seq="'+focusSeq+'"] button')?.focus({preventScroll:true});
  draw(series);
}

function showSources() {
  const area=el("source-contents");
  area.replaceChildren();
  for (const [label,ref] of [["Manifest",run.manifest],
    ...run.reports.map(ref=>[ref.kind+(ref.status?" "+ref.status:""),ref]),
    ...(run.paired?[["E2 配对报告 "+resumeOverview.pair.status,resumeOverview.pair.source]]:[])]){
    const item=node("p",label+" ");
    if (location.protocol==="file:") {
      const link=node("a","原件"); link.href=ref.url; item.append(link);
    }
    item.append(node("br",""),node("code",ref.path+" · "+ref.sha256));
    area.append(item);
  }
  const missing=node("ul","");
  missing.append(...run.missing.map(gap=>node("li",gap)));
  area.append(missing);
}

function choose(id) {
  run=resumeOverview.runs.find(item=>item.id===id)??resumeOverview.runs[0];
  el("name").textContent=caseLabel(run.id);
  el("summary").textContent=purposes[run.id];
  el("rev").textContent="运行版本 "+run.candidate.slice(0,7);
  el("status").textContent="独立报告 "+run.reports[0].status;
  el("pair").hidden=!run.paired;
  if (run.paired) {
    const pair=resumeOverview.pair;
    el("pair").textContent=run.wall_pause_us!=null
      ? "暂停臂，墙钟实测 "+run.wall_pause_us+" µs。六流配对 "+pair.status+"。"
      : "正常臂。六流配对 "+pair.status+"，暂停臂墙钟实测 "+pair.pause_us+" µs。";
  }
  const endpoint=run.endpoint;
  el("endpoint").textContent="封存虚拟终点 "+seconds(run.end)+" 秒"+(endpoint?" · 恢复端点 h"+endpoint.height:"")+
    "。上方显示游标所选时刻的各读者最新记录。";
  el("detail").href=detailURL();
  for (const item of el("cases").children) {
    if (item.dataset.case===run.id) item.setAttribute("aria-current","page");
    else item.removeAttribute("aria-current");
  }
  el("time").max=run.end; el("clock").max=seconds(run.end); el("filter").value="all";
  showSources(); showPhases(); setTime(run.end);
}

const currentCase = ()=>location.hash.slice(1)||new URLSearchParams(location.search).get("case");
for (const item of resumeOverview.runs) {
  const link=node("a",caseLabel(item.id));
  link.href="#"+item.id;link.dataset.case=item.id;el("cases").append(link);
}
for (const [name,color,dash] of Object.values(tracks)){
  const label=node("span",name);label.className=dash.length?"track dashed":"track";
  label.style.setProperty("--track",color);el("legend").append(label);
}
el("filter").onchange=eventRows;
el("time").oninput=()=>setTime(el("time").valueAsNumber);
el("clock").onchange=()=>{
  const value=el("clock").valueAsNumber;
  setTime(Number.isFinite(value)?value*1000000:time);
};
el("chart").onclick=event=>{
  const box=event.currentTarget.getBoundingClientRect();
  setTime((event.clientX-box.left-37)/(box.width-49)*run.end);
};
window.addEventListener("resize",()=>draw(atCursor()));
window.addEventListener("hashchange",()=>choose(currentCase()));
if(location.protocol!=="file:"){
  // Plain local static serving has the provenance symlink. Sites also
  // provides a readable index with a verified download.
  const sources=new URL("../sources.html",location.href);
  fetch(sources,{method:"HEAD"}).then(response=>{
    if(response.ok)el("source-index").href=sources.href;
  }).catch(()=>{});
}
choose(currentCase());
