const suiteNode = (tag, value, parent) => {
  const el = document.createElement(tag);
  if (value !== null) el.textContent = value;
  parent.append(el); return el;
};
const seconds = us => {
  const n=BigInt(us);
  return (n/1000000n)+"."+String(n%1000000n).padStart(6,"0").replace(/0{1,3}$/,"").padEnd(3,"0")+" s";
};

function mountSuiteControls(model, inspect, goTo) {
  const s=model.suite, section=byId("milestones");
  section.hidden=false;
  const seqIndex=new Map(model.rows.map((r,i)=>[r.seq,i]));
  const byField=new Map(), atSeq=seq=>seqIndex.get(String(seq));
  for(const [seq,field,value] of s.changes) {
    if(!byField.has(field))byField.set(field,[]);
    byField.get(field).push({index:atSeq(seq),seq,value});
  }
  function prior(list,index) {
    let lo=0,hi=list.length;
    while(lo<hi){const mid=(lo+hi)>>>1;if(list[mid].index<=index)lo=mid+1;else hi=mid;}
    return lo;
  }
  const fieldAt=(field,i)=>{
    const list=byField.get(field)??[],n=prior(list,i);
    return n?list[n-1]:{value:s.initialState?.[field]};
  };
  const intro=suiteNode("div",null,section);intro.className="section-heading";
  suiteNode("h2","动态回放",intro);
  const position=suiteNode("span",null,intro);position.id="live-position";
  const markers=s.markers.map(m=>({...m,index:atSeq(m.seq)}));
  const keys=[...new Set([0,...markers.map(m=>m.index),model.rows.length-1])].sort((a,b)=>a-b);
  const keyList=keys.map(index=>({index}));
  let current=0,clock=null;
  const toolbar=suiteNode("div",null,section);toolbar.className="controls";
  function action(id,label,fn){
    const el=suiteNode("button",label,toolbar);el.id=id;el.onclick=fn;return el;
  }
  const jump=index=>goTo(model.rows[index].seq);
  const play=action("key-play","播放关键事件",()=>{
    if(clock){stop();return;}
    if(current===keys.at(-1))jump(keys[0]);
    play.textContent="暂停关键事件";
    clock=setInterval(()=>{const next=keys[prior(keyList,current)];if(next==null){stop();return;}jump(next);if(next===keys.at(-1))stop();},Math.max(120,900/Number(speed.value)));
  });
  function stop(){clearInterval(clock);clock=null;play.textContent="播放关键事件";}
  window.stopKeyPlay=stop;
  action("key-prev","上一个关键事件",()=>{stop();jump(keys[Math.max(0,prior(keyList,current-1)-1)]);});
  action("key-next","下一个关键事件",()=>{stop();jump(keys[Math.min(keys.length-1,prior(keyList,current))]);});
  const speed=suiteNode("select",null,toolbar);speed.ariaLabel="关键事件播放速度";
  for(const n of [1,2,4])suiteNode("option",n+"×",speed).value=n;
  speed.onchange=stop;
  const seqInput=suiteNode("input",null,toolbar);seqInput.type="search";seqInput.placeholder="跳转到原始 seq";seqInput.ariaLabel="原始序号";
  const search=()=>{const idx=atSeq(seqInput.value.trim());if(idx===undefined){seqInput.setCustomValidity("未找到该原始序号");seqInput.reportValidity();}else{seqInput.setCustomValidity("");stop();jump(idx);}};
  seqInput.oninput=()=>seqInput.setCustomValidity("");seqInput.onkeydown=ev=>{if(ev.key==="Enter")search();};action("jump-seq","定位",search);

  const start=BigInt(model.rows[0].delivered_us), end=BigInt(model.rows.at(-1).delivered_us);
  const pct=us=>end===start?0:Number((BigInt(us)-start)*100000n/(end-start))/1000;
  const lanes=new Map();
  for(const m of markers){if(!lanes.has(m.lane))lanes.set(m.lane,[]);lanes.get(m.lane).push(m);}
  for(const [name,points] of lanes){
    const line=suiteNode("div",null,section);line.className="suite-lane";suiteNode("span",name,line);
    const rail=suiteNode("div",null,line);rail.className="suite-rail";
    // One selectable representative per screen bin. Every row remains seekable.
    const bins=new Map();
    for(const m of points){const bin=Math.floor(pct(m.tick));if(!bins.has(bin))bins.set(bin,[]);bins.get(bin).push(m);}
    for(const bucket of bins.values()){
      const m=bucket[0],dot=suiteNode("button",null,rail);
      dot.type="button";dot.dataset.seq=m.seq;dot.style.left=pct(m.tick)+"%";
      dot.title=seconds(m.tick)+" · "+m.label+" · #"+m.seq+(bucket.length>1?" · 此段 "+bucket.length+" 条":"");
      dot.ariaLabel=dot.title;dot.onclick=()=>{stop();jump(m.index);};
    }
  }
  const ticks=suiteNode("div",null,section);ticks.className="suite-ticks";suiteNode("span",seconds(start),ticks);suiteNode("span",seconds(end),ticks);
  const live=suiteNode("div",null,section);live.id="live-state";
  const cards=suiteNode("div",null,live);cards.className="state-cards";
  const chains=suiteNode("div",null,live);chains.className="chain-strips";
  const extras=suiteNode("details",null,live);suiteNode("summary","当前游标的状态字段与来源",extras);
  const rawState=suiteNode("pre","",extras);
  const fieldNames=[...new Set([...Object.keys(s.initialState??{}),...byField.keys()])];
  const updateResume=model.resume && typeof ResumeReplay!=="undefined" ? ResumeReplay.mount(model,inspect,goTo) : null;
  if(updateResume)live.hidden=true;
  function updateState(row){
    if(updateResume)updateResume(row);
    if(!row){position.textContent="无匹配事件";cards.replaceChildren();chains.replaceChildren();rawState.textContent="";return;}
    current=atSeq(row.seq);section.style.setProperty("--playhead",pct(row.delivered_us)+"%");
    position.textContent="τ "+seconds(row.delivered_us)+" · seq "+row.seq;
    if(updateResume)return;
    const state=Object.fromEntries(fieldNames.map(k=>[k,fieldAt(k,current)]));
    const val=k=>state[k]?.value;
    function card(name,value,field){
      const el=suiteNode("div",null,cards);el.className="state-card";el.dataset.field=field;
      suiteNode("small",name,el);suiteNode("strong",value??"待记录",el);
      const record=state[field];if(record?.seq!=null){const a=suiteNode("button","#"+record.seq,el);a.onclick=()=>{stop();jump(record.index);};}
    }
    cards.replaceChildren();chains.replaceChildren();
    const duty=val("duty"),sig=val("sign"),fault=val("fault");
    const asText=v=>v==null?"未知":typeof v==="object"?JSON.stringify(v):String(v);
    card("当前职责",duty==null?null:duty.cause==="HALT"?"HALT":duty.session?
      "R"+duty.region+" · β"+duty.session.beta+"/r"+duty.session.r+" · 锚 h"+duty.anchor:asText(duty),"duty");
    card("Hub 故障真值 · 可达掩码",Array.isArray(fault?.reachability)?fault.reachability.map((m,i)=>"R"+i+" "+Number(m).toString(2).padStart(5,"0")).join("  "):(fault==null?null:asText(fault)),"fault");
    card("最近签署决策",sig?.signer!=null?"S"+sig.signer+" · "+sig.reason+" · mask "+sig.mask:(sig==null?null:asText(sig)),"sign");
    const probes=Object.entries(state).filter(([k,v])=>/^signer-\d+\/R\d+$/.test(k)&&v.seq!=null&&Array.isArray(v.value?.pids));
    if(probes.length){
      const [k,v]=probes.reduce((a,b)=>a[1].index>b[1].index?a:b);
      card("最近送达探测 · 原始回复",k+" · 第 "+v.value.round+" 轮 · "+v.value.pids.length+" 份",k);
    }
    for(const k of fieldNames.filter(k=>!["duty","fault","sign","G","G-record","Inbox","d-a","d-b"].includes(k)&&!k.startsWith("signer-")).slice(0,16))
      card(k,asText(val(k)),k);
    for(const [k,title] of [["G","G · 已接纳"],["Inbox","Inbox · 已收录"],["d-a","D · 读者 A"],["d-b","D · 读者 B"]]){
      const strip=suiteNode("div",null,chains);strip.dataset.track=k;suiteNode("strong",title,strip);
      const latest=state[k]?.value !== undefined ? val(k) : (k==="G"?val("G-record"):null);
      let height=k==="G"?(latest?.last??latest?.height):latest;
      const h=suiteNode("b",height==null?"—":"h"+height,strip);
      if(height==null || !Number.isSafeInteger(Number(height)))continue;
      // Draw only heights actually covered by an observed append/delivery.
      const list=byField.get(k)??[],cut=prior(list,current);
      const tail=[];let ceiling=Number(height);for(let n=cut-1;n>=0 && tail.length<12;n--){
        const r=list[n],obj=r.value;
        const first=k==="G"?obj?.first:obj,last=k==="G"?obj?.last:obj;
        // A replacement or cleared head ends the current branch history.
        if(!Number.isSafeInteger(first)||!Number.isSafeInteger(last)||last>ceiling)break;
        for(let j=last;j>=first && tail.length<12;j--)tail.push({j,seq:r.seq,index:r.index,padding:k==="G"&&j<last});
        ceiling=first-1;
      }
      for(const t of tail.reverse()){
        const btn=suiteNode("button",String(t.j),strip);btn.className=t.padding?"padding":"block";
        btn.title="h"+t.j+(k==="G"?(t.padding?" · padding":" · physical"):"")+" · seq "+t.seq;btn.onclick=()=>{stop();jump(t.index);};
      }
      h.title="最近记录高度";
    }
    rawState.textContent=JSON.stringify(Object.fromEntries(Object.entries(state).filter(([,v])=>v.value!==undefined).map(([k,v])=>[k,{value:v.value,seq:v.seq??"initial_state"}])),null,2);
  }
  window.updateSuiteCursor=updateState;
  const log=suiteNode("details",null,section);suiteNode("summary","故障、职责切换与终态记录",log);
  const list=suiteNode("ol",null,log);list.className="event-log";
  for(const m of markers.filter(m=>["故障真值","职责切换","终态"].includes(m.lane)).slice(0,150)){
    const item=suiteNode("li",null,list),b=suiteNode("button",seconds(m.tick),item);
    b.onclick=()=>{stop();inspect(model.rows[m.index].file);};b.dataset.seq=m.seq;suiteNode("span",m.label,item);
  }
  const links=suiteNode("div",null,section);links.className="controls";
  const evidence=model.resume&&updateResume?"resume-panel":"observations-heading";
  for(const [label,id] of [["原始事件表","trace-section"],["治理与链证据",evidence],["独立判定","judgments"]]){
    const a=suiteNode("a",label,links);a.href="#"+id;
  }
  const requested=new URLSearchParams(location.search).get("seq");
  if(!s.localInput && seqIndex.has(requested))queueMicrotask(()=>model.resume?goTo(requested):inspect(model.rows[atSeq(requested)].file));
}

function pairView(data) {
  const {pair,gate,gatePin}=data;
  for(const section of document.querySelectorAll("main > section"))section.hidden=section.id!=="pair-view";
  byId("axes").hidden=false;
  byId("run").textContent="K2 基线 ↔ K2 暂停 · "+pair.projection_policy_version;
  byId("result-label").textContent="FS04 配对 gate";
  byId("verdict").textContent=gate.bounded_verdict;
  byId("verdict").dataset.verdict=gate.bounded_verdict;
  for(const [k,v] of Object.entries({"Whole F1 suite":gate.whole_f1_verdict,"Pair report":pair.verdict,"首次差异":pair.first_difference===null?"无":JSON.stringify(pair.first_difference)})){
    const c=suiteNode("div",null,byId("axes"));suiteNode("span",k,c);suiteNode("strong",v,c).dataset.verdict=v;
  }
  const pane=byId("pair-view");pane.hidden=false;
  suiteNode("h2","K2 暂停对照",pane);
  const grant=pair.first_controlled_grant, boundary=pair.pause_source.await_boundary;
  suiteNode("p","配置墙钟暂停 "+boundary.duration_us+" µs · "+boundary.grant_boundary+
      "。实际暂停时长未单独测量。相同虚拟 Grant 在 "+seconds(grant.virtual_tick_us)+" 交付。",pane);
  const compare=suiteNode("table",null,pane);
  const head=suiteNode("tr",null,compare);for(const h of ["归档","运行身份","Bundle SHA-256","定位"])suiteNode("th",h,head);
  for(const [role,c] of [["baseline","K2"],["pause","K2-pause"]]){
    const p=pair.inputs[role==="pause"?"paused":role],tr=suiteNode("tr",null,compare);
    suiteNode("td",c,tr);suiteNode("td",p.attempt_root.split("/").pop()+" · "+p.run_id,tr);
    suiteNode("td",p.seal.bundle.sha256,tr);
    const a=suiteNode("a","定位 Grant #"+grant.controlled_seq,suiteNode("td",null,tr));a.href="?case="+c+"&seq="+grant.controlled_seq;
  }
  suiteNode("h3","已比较原件",pane);
  const dl=suiteNode("dl",null,pane);
  for(const [k,v] of Object.entries(pair.comparison_counts)){
    suiteNode("dt",k,dl);suiteNode("dd",String(v),dl);
  }
  suiteNode("p","虚拟终点 #"+pair.virtual_endpoint.seq+" · "+seconds(pair.virtual_endpoint.tick_us),pane);
  const details=suiteNode("details",null,pane);suiteNode("summary","配对绑定、原件位置与策略",details);
  suiteNode("pre",JSON.stringify({gate:gatePin,report:gate.report,comparison_policy:gate.projection_policy,first_grant:grant,baseline:pair.inputs.baseline,pause:pair.inputs.paused},null,2),details);
  const links=suiteNode("div",null,pane);links.className="controls";
  for(const [label,src] of [["配对 gate",gatePin],["配对报告",gate.report],["投影策略",gate.projection_policy]]){
    const a=suiteNode("a",label,links);a.href=new URL("file://"+src.path).href;
  }
}

const pristine=document.querySelector("main").innerHTML;
if(location.pathname.endsWith("/resume-replay.html") && byId("replay-home"))byId("replay-home").href="index.html";
let generation=0;
function resetView(){
  window.stopKeyPlay?.();window.stopKeyPlay=null;
  window.stopReplay?.();window.stopReplay=null;window.updateSuiteCursor=null;
  document.querySelector("main").innerHTML=pristine;document.querySelector("main").hidden=false;
}
byId("open-trace").addEventListener("change",async ev=>{
  const file=ev.target.files[0];if(!file)return;
  const token=++generation, status=byId("import-status");
  status.textContent="正在读取 "+file.name;
  try{
    const model=await TraceInput.load(file);if(token!==generation)return;
    resetView();document.querySelectorAll("#suite-nav [aria-current]").forEach(n=>n.removeAttribute("aria-current"));
    mountReplay(model);status.textContent="本地 trace · "+file.name+" · "+model.rows.length+" 条";
  }catch(error){if(token===generation)status.textContent="导入失败 · "+error.message;}
  ev.target.value="";
});
function decodeBase64(encoded) {
  const binary=atob(encoded), result=new Uint8Array(binary.length);
  for(let i=0;i<binary.length;i++)result[i]=binary.charCodeAt(i);
  return result;
}
async function openSuite() {
  const token=++generation;
  const activeCase=new URLSearchParams(location.search).get("case") || document.querySelector("#suite-nav a[data-case]")?.dataset.case;
  const navLink=[...document.querySelectorAll("#suite-nav a[data-case]")].find(a=>a.dataset.case===activeCase);
  if(!activeCase){document.querySelector("main").hidden=true;byId("import-status").textContent="选择 JSONL trace 或 fs06-replay-v1 文件开始回放。";return;}
  if(!navLink)throw new Error("未知案例 "+activeCase);
  resetView();
  byId("import-status").textContent="";
  byId("run").textContent="正在读取 "+activeCase+"…";
  document.querySelectorAll("#suite-nav [aria-current]").forEach(el=>el.removeAttribute("aria-current"));
  navLink.setAttribute("aria-current","page");
  const blob=byId("data-"+activeCase), encoded=blob.textContent;
  performance.mark("suite-decode-start");
  const raw=Uint8Array.fromBase64 ? Uint8Array.fromBase64(encoded) : decodeBase64(encoded);
  if(blob.dataset.sha256){
    const actual=Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",raw)),v=>v.toString(16).padStart(2,"0")).join("");
    if(actual!==blob.dataset.sha256)throw new Error("导出包 SHA-256 不符");
    if(token!==generation)return;
  }
  performance.mark("suite-inflate-start");
  // Feed the inflater from small in-memory views. Large browser Blobs may
  // spill to a backing file, delaying offline navigation under memory pressure.
  let cursor=0;
  const input=new ReadableStream({
    pull(controller){
      if(cursor===raw.length){controller.close();return;}
      const chunk=raw.subarray(cursor,cursor+65536);
      cursor+=chunk.length;
      controller.enqueue(chunk);
    }
  });
  const obj=await new Response(input.pipeThrough(new DecompressionStream("gzip"))).json();
  performance.mark("suite-inflated");
  if(token!==generation)return;
  if(obj.pair){pairView(obj);return;}
  if(obj.version==="resume-replay-v1"){
    const pair=JSON.parse(byId("resume-pair-data").textContent);
    performance.mark("suite-mount-start");mountReplay(ResumeReplay.build(obj,pair));performance.mark("suite-mounted");
    return;
  }
  let offset=0;
  obj.rows=obj.tape.map(([line,lineSha256])=>{
    // Archived controlled JSONL is ASCII in the sealed suite. Offsets include LF.
    const r=JSON.parse(line),start=offset;offset+=line.length+1;
    return {seq:String(r.seq),event_id:String(r.event_id),source:r.source,source_seq:String(r.source_seq),produced_us:String(r.produced_us),delivered_us:String(r.delivered_us),recipient:r.recipient,kind:r.kind,outcome:r.outcome,
      raw:line,lineSha256,rawRef:r.raw_ref,filterIds:{...(/^worker-([0-9]+)$/.test(r.recipient)?{pid:r.recipient.slice(7)}:{}),...obj.suite.tags[r.seq]},fixtureIds:{},file:{artifact:obj.suite.trace,sha256:obj.suite.digest,locator:"bytes:"+start+":"+offset}};
  });
  delete obj.tape;performance.mark("suite-mount-start");mountReplay(obj);performance.mark("suite-mounted");
  // Put key recorded evidence before the full trace; the trace and inspector
  // keep their existing controls and native sequence order.
}
function selectCase() {
  openSuite().catch(error=>{byId("run").textContent="无法打开回放："+error.message;byId("verdict").textContent="导入失败";});
}
document.addEventListener("click",event=>{
  const link=event.target.closest("a[href^='?case=']");
  if(!link || event.button!==0 || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey)return;
  // Navigate within this document so switching runs releases the old cursor and
  // its handlers without reloading every compressed run from disk.
  event.preventDefault();
  const url=new URL(link.href);
  history.pushState(null,"",url);
  selectCase();
  window.scrollTo(0,0);
});
window.addEventListener("popstate",selectCase);
selectCase();
