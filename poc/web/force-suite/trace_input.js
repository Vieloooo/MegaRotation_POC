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
  const hex = value => Array.isArray(value)
    ? value.map(n=>Number(n).toString(16).padStart(2,"0")).join("") : value ?? null;
  const resumeTracks = ["gfr_a","gfr_b","d_a","d_b"];
  function resumeFact(e) {
    const d=e.detail??{}, kind=e.kind, pid=e.pid;
    const fact=(lane,key,value,label=kind)=>({lane,key,value,label});
    if(d.wall_pause)return fact("墙钟暂停","wall",d,"Grant · 墙钟暂停边界");
    switch(kind) {
      case "ResumeFaultCommitted":
        return fact("故障真值","fault",d.operations ? d : d.receipt??d);
      case "ResumePublicHalt":
        return fact("职责切换","halt",d);
      case "ResumeHistoricalCut":
        return fact("位置切面","cut-"+d.reader,d);
      case "ResumeActivated":
        return fact("职责切换","activate",{
          ...d,height:d.height??d.target?.anchor?.block?.height,
          target:undefined,cut_digest:hex(d.cut_digest),
        });
      case "SessionAssigned":
      case "Create": {
        const p=d.descriptor?.plan;
        if(!p?.cause || (kind==="Create" && p.cause!=="Genesis"))return null;
        return fact("职责切换","duty",{region:p.region,session:p.session,window:p.window,cause:p.cause,
          anchor:d.descriptor.anchor?.block?.height,cid:hex(d.descriptor.cid),position:d.position},
          kind+" · "+p.cause);
      }
      case "Enter":
        return fact("节点进入","enter-"+pid,{pid,cid:hex(d.cid),local_time_us:d.local_time_us,
          join_not_before_us:d.join_not_before_us},kind+" · pid"+pid);
      case "LocalStopped":
        return fact("节点进入","local-stop",{
          pid,local_time_us:d.local_time_us,local_stop_us:d.local_stop_us,
        });
      case "GAccepted":
      case "GPadding":
      case "GDerived":
        return fact("G 接纳",kind==="GDerived"?"derived":"g-hub",{height:d.height,native_hash:hex(d.native_hash),
          post_state_root:hex(d.state_root),position:d.position,resume_position:d.resume_position,
          kind:kind==="GAccepted"?"实体":kind==="GPadding"?"补位":"切面前缀"},kind+" · h"+d.height);
      case "ProofObserved":
      case "RegionalDelivered":
        return fact("区域结果",kind==="ProofObserved"?"proof":"regional",{pid,...d},
          kind+(d.height!=null?" · h"+d.height:""));
      case "ResumePublicComplete":
        return fact("公开次序","complete",d,kind+" · q"+d.q);
      case "ResumeEspressoFinalized":
        return fact("公开次序","espresso",d,kind+" · q"+d.q);
      case "ResumeDerivationView": {
        if(!resumeTracks.slice(2).includes(d.reader))return null;
        const v=d.d, value={reader:d.reader,height:v?.height,origin:v?.origin,missing:d.missing};
        if (v) {
          value.native_hash=hex(v.native_hash);value.post_state_root=hex(v.post_state_root);
          value.chain={reader:d.reader,rows:[{height:v.height,hash:value.native_hash,root:value.post_state_root,
            origin:v.origin?.height,kind:"派生头",source:v.prefix_ref&&{artifact:v.prefix_ref.path,sha256:v.prefix_ref.sha256}}]};
        }
        return fact("D 执行","d-raw-"+d.reader,value,kind+" · "+d.reader);
      }
      case "ResumeDeliveryWait":
        return fact("交付等待","wait-"+d.reader,d,kind+" · "+d.reader);
      case "ResumePublisherProgress":
      case "ResumePublisherPath":
      case "ResumeBatcherOpened":
        return fact("交付服务","service",d,kind+(d.stage?" · "+d.stage:""));
      case "L1Included":
      case "L1Finalized":
      case "L1ReaderVisible":
        return fact("L1","l1-"+kind,{height:d.height,reader:d.reader},kind+" · b"+d.height);
      case "GReset":
        return fact("职责切换","reset",{
          old_height:d.old_height,common_height:d.common_height,target_height:d.target_height,
          resume_position:d.resume_position,
        });
      case "ResumeRecoveryEndpoint":
        return fact("终态","endpoint",{height:d.height,target_height:d.target_height,
          branch:d.branch,position:d.position,resume_position:d.resume_position},
          kind+" · h"+d.height);
      default:
        return null;
    }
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
    if(model.resume){
      const projected=resumeFact(e);
      if (projected) {
        if(projected.key==="halt")set("duty",{cause:"HALT"});
        if(projected.key==="duty")set("duty",projected.value);
        set(projected.key,projected.value);
        model.resume.updates.push({seq, ...projected});
        lane=projected.lane; label=projected.label;
      } else if(!e.lane) return;
    }
    if(!lane && /Force|Governance|Signer/.test(e.kind))lane="治理";
    if(!lane && /Stop|Halt/.test(e.kind))lane="终态";
    // Even an unrecognised record is navigable. Equally timed records retain sequence order.
    s.markers.push({seq,tick:time,lane:String(lane??"事件"),label:String(label)});
  }

  function localModel(title, details, initialState={}) {
    return {
      case:title,sample:{sample:false},provenance:"本地文件",verdict:"未提供独立判定",
      binding:{...details,"Archive backend":"本地导入"},
      reportBinding:"未绑定正式报告",archive:"",limits:"—",wallPause:"—",
      assertions:[],refs:[],streams:[],artifacts:{},gaps:["已导入原始事件；无独立 gate / CheckReport。"],firstDifference:[],firstDifferenceValue:"—",missingIntervals:[],
      summary:"本地回放",rows:[],actualCompanion:{suiteVerdict:"未判定",evidenceIntegrity:"本地文件摘要",runtime:{},controls:null,producerObservations:{},boundedFacts:[],codeAttribution:"无",reportFiles:{}},
      suite:{localInput:true,reportVerdict:"未提供",local:"未判定",markers:[],changes:[],initialState}
    };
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
    const model=localModel(String(envelope.title??file.name),
      {"原始文件":file.name,"文件 SHA-256":hash,"Attempt ID":String(envelope.attempt_id??"未知")},
      envelope.initial_state??{});
    model.archive=JSON.stringify({file:file.name,bytes:bytes.length,sha256:hash,original_trace:envelope.original_trace??null});
    if(entries.some(([e])=>typeof e?.kind==="string" && e.kind.startsWith("Resume")))model.resume={updates:[]};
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
      const ref=e.raw_ref??(model.resume?e.detail?.raw_ref:null);
      if(ref)r.rawRef={path:String(ref.path??"—"),sha256:String(ref.sha256??"—")};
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
  return {load,localModel,resumeFact};
})();
