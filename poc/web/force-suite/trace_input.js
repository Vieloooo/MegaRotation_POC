// Saved events can add lanes and state without adding a case or renderer.
// Projection is declarative. Input strings are always displayed as text.
const TraceInput = (() => {
  const utf8 = new TextEncoder();
  const own = (v,k) => Object.prototype.hasOwnProperty.call(v,k);
  const dict = v => v !== null && typeof v === "object" && !Array.isArray(v);
  const requireValue = (v,reason) => { if (!v) throw Error(reason); };
  const digits = (v,name) => {
    requireValue((typeof v==="string" || Number.isSafeInteger(v)) && /^(0|[1-9]\d*)$/.test(String(v)),name+" 必须为非负整数");
    return String(v);
  };
  function parse(text) {
    // JSON's unquoted integer tokens can exceed IEEE754's exact range.
    // Preserve those tokens as decimal strings before the native parser sees them.
    return JSON.parse(text.replace(/"(?:\\[\s\S]|[^"\\])*"|-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/g, token =>
      token[0]!=='"' && (!/^-?\d+$/.test(token) || !Number.isSafeInteger(Number(token))) ? '"'+token+'"' : token));
  }
  function projectEvent(e, seq, time, model) {
    const s = model.suite, payload=e.payload ?? e.detail ?? e, d=payload.detail ?? payload;
    const set=(k,v)=>s.changes.push([seq,k,v]);
    let lane=e.lane, label=e.label ?? e.kind;
    const height=d.height ?? d.last;
    if (e.kind==="GAccepted" || e.kind==="GPadding") {
      lane??="G 接纳";
      if(height!=null)set("G-record",{height,kind:e.kind});
    } else if (e.kind==="DeliveryEvent") {
      const v=e.payload ?? e.detail ?? e;
      if(v.stage==="D_EXECUTED" && v.reader!=null && v.last!=null){set(String(v.reader),v.last);lane??="D 执行";}
      if(v.stage==="INCLUDED" && v.last!=null){set("Inbox",v.last);lane??="Inbox";}
    } else if(e.kind==="GfrReplayRecord" || e.kind==="ForceResolution" || e.kind==="Create") {
      const descs=(d.events??[]).map(x=>x.body?.SessionAssigned?.descriptor).filter(Boolean);
      if(e.kind==="Create" && d.descriptor?.plan?.cause==="Genesis")descs.push(d.descriptor);
      for(const desc of descs)if(desc.plan){
        const p=desc.plan;
        set("duty",{region:p.region,source_region:p.source_region,session:p.session,window:p.window,cause:p.cause,anchor:desc.anchor?.block?.height});
        lane??="职责切换";label=e.label??(p.cause+" · R"+p.region);
      }
      if(e.kind==="GfrReplayRecord")for(const a of d.append??[])set("G",{first:a.first,last:a.last});
    } else if(e.kind==="PublicHalt") {set("duty",{cause:"HALT"});lane??="终态";}
    else if(e.kind==="FaultBatchCommitted" || e.kind==="FaultBatch"){lane??="故障真值";if(d.after)set("fault",{...d.after,ops:d.batch?.operations});}
    else if(e.kind==="ProbeRoundDelivered" && Array.isArray(d.replies)){
      set((e.recipient??"reader")+"/R"+d.region,{round:d.round,pids:d.replies.map(x=>x.pid)});
      lane??="治理";
    }
    if(e.kind==="ForceRuntimeStopped"){
      if(d.height!=null)set("终点 G 高度",d.height);
      if(d.inbox_height!=null)set("终点 Inbox 高度",d.inbox_height);
    }
    if(e.kind==="GovernanceActionReleased" && d.tx) {
      set("最近治理动作",{action:d.tx.action_id,nonce:d.tx.nonce,status:d.receipt?.status});
    }
    if(e.kind==="SignerObservation" && e.recipient){
      set("最近治理观察",{reader:e.recipient,missing:d.missing,tail:d.tail});
    }
    if(e.state != null){
      requireValue(dict(e.state),"state 须为键值对象");
      for(const [k,v] of Object.entries(e.state))set(k,v);
    }
    if(!lane && /Force|Governance|Signer/.test(e.kind))lane="治理";
    if(!lane && /Stop|Halt/.test(e.kind))lane="终态";
    // Even an unrecognised record is navigable. Equally timed records retain sequence order.
    s.markers.push({seq,tick:time,lane:String(lane??"事件"),label:String(label)});
  }

  async function load(file) {
    const bytes=new Uint8Array(await file.arrayBuffer());
    const text=new TextDecoder("utf-8",{fatal:true,ignoreBOM:true}).decode(bytes);
    const noBOM=text.replace(/^\uFEFF/,"");
    const hash=Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",bytes)),v=>v.toString(16).padStart(2,"0")).join("");
    let entries=[], envelope={};
    const lines=/\.(jsonl|ndjson)$/i.test(file.name) || (!noBOM.trimStart().startsWith("[") && /}\s*\n\s*{/.test(noBOM));
    if(lines){
      let start=0;
      for(const line of text.split(/(?<=\n)/)){
        const size=utf8.encode(line).length, content=line.replace(/^\uFEFF/,"").replace(/\r?\n$/,"");
        if(content.trim())entries.push([parse(content),content,"bytes:"+start+":"+(start+size)]);
        start+=size;
      }
    }else{
      const value=parse(noBOM);
      if(Array.isArray(value))entries=value.map((e,i)=>[e,JSON.stringify(e,null,2),"/"+i]);
      else if(dict(value) && Array.isArray(value.events)){
        requireValue(value.version==="fs06-replay-v1","未知回放接口版本");
        envelope=value;
        entries=value.events.map((e,i)=>[e,JSON.stringify(e,null,2),"/events/"+i]);
      }else if(dict(value) && value.kind)entries=[[value,noBOM,"bytes:0:"+bytes.length]];
      else throw Error("请选择 JSONL trace、事件数组或 fs06-replay-v1 文件");
    }
    requireValue(entries.length>0,"轨迹没有事件");
    const model={
      case:String(envelope.title??file.name),sample:{sample:false},provenance:"本地文件",verdict:"未提供独立判定",
      binding:{"原始文件":file.name,"文件 SHA-256":hash,"Archive backend":"本地导入","Attempt ID":String(envelope.attempt_id??"未知")},
      reportBinding:"未绑定正式报告",archive:JSON.stringify({file:file.name,bytes:bytes.length,sha256:hash,original_trace:envelope.original_trace??null}),limits:"—",wallPause:"—",
      assertions:[],refs:[],streams:[],artifacts:{},gaps:["已导入原始事件；无独立 gate / CheckReport。"],firstDifference:[],firstDifferenceValue:"—",missingIntervals:[],
      summary:"本地回放",rows:[],actualCompanion:{suiteVerdict:"未判定",evidenceIntegrity:"本地文件摘要",runtime:{},controls:null,producerObservations:{},boundedFacts:[],codeAttribution:"无",reportFiles:{}},
      suite:{localInput:true,reportVerdict:"未提供",local:"未判定",markers:[],changes:[],initialState:envelope.initial_state??{}}
    };
    requireValue(dict(model.suite.initialState),"initial_state 须为键值对象");
    let lastSeq=-1n,lastTime=-1n,run=envelope.run_id;
    for(const [i,[e,raw,locator]] of entries.entries()){
      requireValue(dict(e) && typeof e.kind==="string" && e.kind,"事件 "+(i+1)+" 缺少 kind");
      const seq=digits(e.seq??(i+1),"seq"),time=digits(e.delivered_us??e.tick_us,"虚拟时间");
      requireValue(BigInt(seq)>lastSeq && BigInt(time)>=lastTime,"事件 "+(i+1)+" 序号或时间逆序");
      lastSeq=BigInt(seq);lastTime=BigInt(time);
      if(e.run_id!==undefined){requireValue(run===undefined || e.run_id===run,"文件包含多个 run_id");run=e.run_id;}
      const r={seq,kind:e.kind,source:String(e.source??"—"),source_seq:String(e.source_seq??"—"),produced_us:String(e.produced_us??"—"),
        delivered_us:time,recipient:String(e.recipient??"—"),outcome:String(e.outcome??"—"),event_id:String(e.event_id??"—"),raw,
        file:{artifact:file.name,sha256:hash,locator},rawRef:null,filterIds:{},fixtureIds:{}};
      if(e.raw_ref)r.rawRef={path:String(e.raw_ref.path??"—"),sha256:String(e.raw_ref.sha256??"—")};
      for(const k of ["region","pid","cid","request_id","height"])if(own(e,k) && e[k]!=null)r.filterIds[k]=String(e[k]);
      if (locator.startsWith("bytes:")) {
        const [,start,end]=locator.split(":");
        r.originalFile=file;r.byteStart=Number(start);r.byteEnd=Number(end);
      }
      model.rows.push(r);
      projectEvent(e,seq,time,model);
    }
    model.binding["Run ID"]=String(run??"未记录");model.actualCompanion.runtime["已载入事件"]=String(model.rows.length);
    return model;
  }
  return {load};
})();
