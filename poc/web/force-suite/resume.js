// Archived RESUME facts use the shared replay rows, seek controls and inspector.
const ResumeReplay = (() => {
  const tracks = {gfr_a:"G-A",gfr_b:"G-B",d_a:"D-A",d_b:"D-B"};
  const factNames = {
    fault:"实际故障", halt:"公共 HALT", duty:"当前职责", reset:"G 分支更换", activate:"公共激活",
    "cut-d_a":"D-A 历史切面","cut-d_b":"D-B 历史切面","apply-gfr_a":"G-A 应用切面",
    "apply-gfr_b":"G-B 应用切面", broadcast:"控制广播","transaction_observed":"控制日志位置",
    inclusion:"控制收录",finality:"控制最终确定", service:"交付服务",
    "first-physical":"恢复首个实体","first-padding":"恢复首个补位","regular-first":"下一 regular 首块",
    regional:"最近区域结果",proof:"最近证明观察",complete:"最近公开完整证据",endpoint:"封存恢复终点",
    "l1-L1Included":"最近 L1 收录块","l1-L1Finalized":"最近 L1 最终确定块",
    "inbox-d_a":"D-A Inbox 收据","inbox-d_b":"D-B Inbox 收据",
    "wait-d_a":"D-A 等待","wait-d_b":"D-B 等待","g-hub":"Hub 最近 G 接纳",
    "d-raw-d_a":"Runtime D-A 头","d-raw-d_b":"Runtime D-B 头", wall:"墙钟暂停",
    "boundary-hit":"批次路由命中","boundary-release":"暂扣原件放行",
    "transaction-batch":"最近 L1 批次交易",
  };
  const fmt = value => value==null ? "未记录" : typeof value==="object" ? JSON.stringify(value) : String(value);

  function l1(position) {
    if(Array.isArray(position)&&position.length===3)return "b"+position[0]+"/tx"+position[1]+"/log"+position[2];
    if(position?.block!=null&&position?.tx!=null&&position?.log!=null)
      return "b"+position.block+"/tx"+position.tx+"/log"+position.log;
    return fmt(position);
  }

  function archiveRow(pin, start, end, seq, tick, kind, id, fields) {
    return {seq:String(seq),delivered_us:String(tick),kind,event_id:String(id??"—"),
      source:"runtime",source_seq:String(seq),recipient:"—",produced_us:"—",outcome:"—",
      filterIds:{},fixtureIds:{},file:{artifact:pin.path,sha256:pin.sha256,bytes:pin.bytes,locator:"bytes:"+start+":"+end},
      rawRef:null,...fields};
  }

  function positionProjection(kind, source) {
    const fact=source.fact??source.name??kind;
    const lane=source.chain?.reader?.startsWith("gfr_")?"G 接纳":source.chain?"D 执行":
      /cut/.test(kind)?"位置切面":/Wait|wait/.test(kind)?"交付等待":
      /Governance|control|governance|reconcile/.test(kind)?"治理签署与控制":"L1 与交付";
    let label=kind+(source.name?" · "+source.name:"");
    if(source.chain)label+=" · "+tracks[source.chain.reader]+" h"+source.chain.rows.at(-1)?.height;
    if(source.first!=null)label+=" · h"+source.first+"–h"+source.last;
    if(source.signer!=null)label+=" · S"+source.signer;
    return {lane,key:fact,value:source,label};
  }

  function build(data, pair) {
    if(data.version!=="resume-replay-v1")throw Error("未知 RESUME 导出版本");
    const p=data.provenance;
    const model=TraceInput.localModel(p.id,{
      "Attempt ID":p.attempt_id,"Run ID":p.run_id,"归档案例":p.case_id,
      "生产版本":p.candidate,"Manifest SHA-256":p.manifest.sha256,"投影版本":data.version,
    });
    model.binding["Archive backend"]="封存原件";
    Object.assign(model,{
      provenance:"归档源文件按 SHA-256 绑定",
      verdict:data.verdict, reportBinding:JSON.stringify({manifest:p.manifest,reports:p.reports},null,2),
      archive:JSON.stringify({trace:p.trace,positioned:p.events,indexed_payload_bytes:p.indexed_payload_bytes},null,2),
      wallPause:data.pause?JSON.stringify(data.pause,null,2):"此归档未记录墙钟暂停",
      gaps:p.missing,
      summary:p.stop_reason+" · 虚拟终点 "+seconds(p.endpoint_us),
      assertions:data.assertions.map((a,i)=>({id:a.check_id,verdict:a.status,refs:[],raw:JSON.stringify(a,null,2),
        sourceURL:p.reports[0].url,sourcePointer:"/coverage/"+i})),
    });
    Object.assign(model.actualCompanion,{evidenceIntegrity:"源文件已校验",runtime:{"虚拟终点":seconds(p.endpoint_us),
      "Runtime 行":String(p.trace_rows),"已投影位置行":String(p.positioned_rows),
      "原位置行":String(p.source_positioned_rows)}});
    Object.assign(model.suite,{localInput:false,reportVerdict:data.verdict,local:data.verdict,archiveURL:p.archiveURL});
    model.resume={updates:[],provenance:p,pair:p.paired?pair:null};
    const timeline=[];
    const positionedD=new Map(data.positioned.flatMap(row=>{
      const detail=row[12];
      return detail.chain?.reader?.startsWith("d_")&&detail.evidence
        ? [[detail.evidence.sha256,detail.chain]] : [];
    }));
    for(const [seq,tick,kind,id,pid,start,end,preview,detail] of data.runtime){
      const trace=archiveRow(p.trace,start,end,seq,tick,kind,id,{
        recipient:pid==null?"—":"worker-"+pid,filterIds:pid==null?{}:{pid:String(pid)},
        raw:preview??"本地归档已保留完整字节。此行在 HTML 中只保存坐标。",
        rawRef:detail?.raw_ref??null,stream:"runtime",originalSeq:seq,
        externalRefs:detail?[detail.operations_source,detail.change_source,detail.wall_source].filter(Boolean):[],
      });
      const projected=TraceInput.resumeFact({kind,pid,detail});
      const directD=positionedD.get(detail?.d?.prefix_ref?.sha256);
      if(projected&&directD)
        projected.value.chain=directD;
      if(detail?.height!=null)trace.filterIds.height=String(detail.height);
      timeline.push({row:trace,projected,tick});
    }
    for(const [seq,tick,kind,id,source,reader,produced,outcome,start,end,preview,positions,detail,pairRef] of data.positioned){
      const positioned=archiveRow(p.events,start,end,"e"+seq,tick,kind,id,{source,source_seq:String(seq),recipient:reader,
        produced_us:String(produced),outcome,raw:preview,stream:"positioned",originalSeq:seq,positions,
        rawRef:null,externalRefs:[detail.evidence,detail.range_source,detail.rpc,pairRef].filter(Boolean)});
      const projected=positionProjection(kind,detail);
      timeline.push({row:positioned,projected,tick});
    }
    for(const [i,[tick,id,start,end,preview,detail]] of (data.boundary??[]).entries()){
      const seq="b"+(i+1);
      const row=archiveRow(p.boundary,start,end,seq,tick,"boundary_receipt",id,{source:"boundary",
        source_seq:"未记录",raw:preview,stream:"boundary",outcome:detail.status});
      const projected={lane:"批次路由",key:"boundary-"+detail.status,value:detail,label:"boundary_receipt · "+detail.reason};
      timeline.push({row,projected,tick});
    }
    // Stable display order at one tick. The source offsets remain independent
    // and preserve each log's native order.
    const sourceOrder={runtime:0,positioned:1,boundary:2};
    timeline.sort((a,b)=>a.tick-b.tick || sourceOrder[a.row.stream]-sourceOrder[b.row.stream] ||
      (a.row.originalSeq??0)-(b.row.originalSeq??0));
    for(const {row,projected} of timeline){
      model.rows.push(row);
      if(projected){
        const {lane,label}=projected;
        model.resume.updates.push({seq:row.seq,...projected});
        model.suite.markers.push({seq:row.seq,tick:row.delivered_us,lane,label});
      }
    }
    return model;
  }

  function summarize(key, value) {
    if(key==="fault")return (value.operations?value.operations.map(v=>fmt(v)).join(" · "):"已提交故障批次")
      +" · 批次 "+fmt(value.batch_id);
    if(key==="duty")return value.cause==="HALT"?"HALT · 冻结 h"+fmt(value.height):
      (value.cause==="Handoff"?"Regular":value.cause)+" · R"+fmt(value.region)+" · 锚 h"+fmt(value.anchor);
    if(key==="halt")return "冻结 h"+fmt(value.height)+" · 公共键 "+fmt(value.position?.key_us)+" µs";
    if(key==="broadcast")return value.rpc_result?"eth_sendRawTransaction · "+value.rpc_result:"L1 驱动已收到 · RPC 结果未记录";
    if(key==="inclusion"||key==="finality"){
      return value.blockNumber!=null?"b"+Number(value.blockNumber)+"/tx"+Number(value.transactionIndex)
        +" · status "+fmt(value.status):fmt(value);
    }
    if(key.startsWith("cut-")||key.startsWith("apply-")||key==="activate"||key==="reset")
      return [value.reader??(tracks[key.replace(/^(cut|apply)-/,"")]??""),"h"+fmt(value.target_height??value.height),
        l1(value.resume_position??value.position),value.cursor_set_position||value.set_position
          ?"Set "+l1(value.cursor_set_position??value.set_position):null,
        value.position?.key_us!=null?"公共键 "+value.position.key_us+" µs":null].filter(Boolean).join(" · ");
    if(key==="transaction_observed")return l1(value.position);
    if(key.startsWith("signer-"))return [value.wait??value.reason??value.phase,value.target_height!=null?"目标 h"+value.target_height:null,
      value.public_key_us!=null?"公共键 "+value.public_key_us+" µs":null].filter(Boolean).join(" · ");
    if(key.startsWith("signature-"))return "S"+value.signer+" · 目标 h"+fmt(value.request?.target_height);
    if(key.startsWith("enter-"))return "pid"+value.pid+" · 本地钟 "+fmt(value.local_time_us)+" µs";
    if(key.startsWith("inbox-")||key==="transaction-batch")
      return "h"+fmt(value.first)+"–h"+fmt(value.last)+" · "+l1(value.position);
    if(key==="wall")return "实测 "+value.wall_pause.elapsed_us+" µs · "+value.wall_pause.grant_boundary;
    if(key.startsWith("boundary-"))return value.reason+(value.first!=null?" · h"+value.first+"–h"+value.last:"")+
      (value.actual_next_block!=null?" · 下一 L1 块 b"+value.actual_next_block:"");
    if(value.height!=null)return "h"+value.height+(value.kind?" · "+value.kind:"");
    return fmt(value.missing??value.stage??value);
  }

  function readPrefix(updates, cursorOrder) {
    const facts=new Map(),chains=new Map(Object.keys(tracks).map(key=>[key,new Map()]));
    let firstPhysical=null,firstPadding=null,regularFirst=null;
    for(const event of updates){
      if(event.order>cursorOrder)break;
      const {key,value}=event;
      if(key!=="heads")facts.set(key,event);
      const chain=value.chain;
      if(chain){
        const current=chains.get(chain.reader);
        if(chain.clear_after!=null)for(const h of current.keys())if(h>chain.clear_after)current.delete(h);
        for(const block of chain.rows){
          const existing=current.get(block.height);
          if(block.kind==="派生头" && existing?.hash===block.hash && existing.root===block.root)continue;
          current.set(block.height,{...block,seq:event.seq});
        }
      }
      if(key==="activate"){firstPhysical=null;firstPadding=null;regularFirst=null;}
      if(key==="halt"){
        facts.set("duty",{...event,value:{cause:"HALT",height:value.height}});
      }
      if(key==="g-hub"){
        const duty=facts.get("duty")?.value;
        const active=facts.get("activate");
        const sameSession=!duty?.cid || !value.cid || duty.cid===value.cid;
        if(active&&sameSession&&duty?.cause==="Resume"){
          if(value.kind==="实体"&&!firstPhysical)firstPhysical=event;
          if(value.kind==="补位"&&!firstPadding)firstPadding=event;
        }else if(active&&sameSession&&(duty?.cause==="Handoff"||duty?.cause==="Regular")&&value.kind==="实体"&&!regularFirst){
          regularFirst=event;
        }
      }
    }
    if(firstPhysical)facts.set("first-physical",firstPhysical);
    if(firstPadding)facts.set("first-padding",firstPadding);
    if(regularFirst)facts.set("regular-first",regularFirst);
    return {facts,chains};
  }

  function pairSection(pair, parent) {
    if(!pair)return;
    const details=suiteNode("details",null,parent);details.id="resume-pair";
    suiteNode("summary","E2 墙钟配对 · "+pair.status,details);
    const witness=pair.pause.value;
    suiteNode("p","墙钟实测 "+witness.elapsed_us+" µs · "+witness.grant_boundary+
      " · Grant 虚拟时刻 "+seconds(witness.tick_us),details);
    suiteNode("p","两臂位置事件各 "+pair.baseline_event_count+" 条。归一化流比较以配对报告为准，runtime trace 各自保留摘要。",details);
    const table=suiteNode("table",null,details);
    for(const [lane,v] of Object.entries(pair.streams)){
      const tr=suiteNode("tr",null,table);
      suiteNode("th",lane,tr);suiteNode("td",v.status,tr);
      suiteNode("td",v.baseline.sha256,tr);
    }
    for(const [label,src] of [["六流报告",pair.source],["配对运行器报告",pair.runner]]){
      const link=suiteNode("a",label,details);link.href=src.url;
    }
  }

  function mount(model, inspect, goTo) {
    const panel=byId("resume-panel");
    if(!panel)return null;
    panel.hidden=false;
    const p=model.resume.provenance, updates=model.resume.updates;
    const indices=new Map(model.rows.map((row,i)=>[row.seq,i]));
    const events=updates.map(event=>({...event,order:indices.get(event.seq)}));
    const certifiedZero=model.assertions.find(a=>a.id==="case/zero-controls"&&a.verdict==="PASS");
    suiteNode("h2","RESUME 恢复状态",panel);
    suiteNode("p",p?"位置日志序号加 e。b 表示无原序号的路由回执行。跨日志同刻度按来源顺序展示；因果关系须核对原件。":
      "当前文件为 runtime trace。位置事件、独立判定或其他原件需由归档提供。",panel).className="resume-note";
    const factsNode=suiteNode("div",null,panel);factsNode.id="resume-facts";factsNode.className="state-cards";
    const clocks=suiteNode("p","",panel);clocks.id="resume-clocks";
    suiteNode("h3","G 与 D 的读者前缀",panel);
    const chainsNode=suiteNode("div",null,panel);chainsNode.id="resume-chains";chainsNode.className="state-cards";
    const tools=suiteNode("div",null,panel);tools.className="controls";
    const label=suiteNode("label","对照高度 ",tools);
    const height=suiteNode("input",null,label);height.type="number";height.id="resume-height";height.min="0";
    height.placeholder="最近共同高度";height.setAttribute("aria-label","对照高度");
    suiteNode("p","相同高度逐读者对照哈希和执行后根。各读者的可见时间和位置见证据。",panel).className="resume-note";
    const comparison=suiteNode("div",null,panel);comparison.id="resume-comparison";comparison.className="table-container";
    const reportNode=suiteNode("details",null,panel);reportNode.id="resume-streams";
    suiteNode("summary","本运行的报告与原件",reportNode);
    if(p){
      const table=suiteNode("table",null,reportNode);
      for(const src of [{...p.manifest,kind:"封存 manifest"},...p.reports,
          {...p.trace,kind:"Runtime trace"},{...p.events,kind:"位置事件"},
          ...(p.boundary?[{...p.boundary,kind:"路由回执"}]:[]),...Object.entries(p.streams).map(([kind,pin])=>({...pin,kind}))]){
        const row=suiteNode("tr",null,table);
        suiteNode("th",src.kind,row);
        const link=suiteNode("a",src.path,suiteNode("td",null,row));
        link.href=src.url??p.archiveURL+src.path.split("/").map(encodeURIComponent).join("/");
        link.target="_blank";link.rel="noopener";
        suiteNode("td",src.status??"—",row);suiteNode("td",src.bytes+" bytes",row);
        suiteNode("td",src.sha256,row);
        for(const [pointer,fact] of Object.entries(src.binding_facts??{})){
          const detail=suiteNode("tr",null,table);
          suiteNode("th",pointer,detail);const cell=suiteNode("td",JSON.stringify(fact),detail);cell.colSpan=4;
        }
      }
      const sourceIndex=suiteNode("a","完整投影来源及缺项",reportNode);
      sourceIndex.href=location.pathname.endsWith("/resume-replay.html")?"resume-replay-provenance.json":"provenance.json";
    }else suiteNode("p","未提供归档来源。",reportNode);
    pairSection(model.resume.pair,panel);

    let current;
    const seek=(seq,parent)=>{
      const btn=suiteNode("button","#"+seq,parent);
      btn.type="button";btn.dataset.seq=seq;btn.onclick=()=>goTo(seq);return btn;
    };
    const fileButton=(ref,record,parent)=>{
      if(!ref)return;
      const btn=suiteNode("button","原件",parent);
      btn.title=ref.artifact+" "+(ref.locator??"");
      btn.onclick=()=>inspect({...ref,trace_seq:record?.seq});
    };

    function compare(chains){
      comparison.replaceChildren();
      const available=[...chains.values()].filter(reader=>reader.size);
      const overlap=available.length>1?[...available[0].keys()].filter(h=>available.every(reader=>reader.has(h))):[];
      const selected=height.value===""?(overlap.length?Math.max(...overlap):null):Number(height.value);
      if(selected==null){suiteNode("p","当前游标尚无共同高度记录。可输入已观测的高度。",comparison);return;}
      const picked=[...chains.entries()].map(([reader,blocks])=>[reader,blocks.get(selected)]);
      const table=suiteNode("table",null,comparison);
      const thead=suiteNode("thead",null,table), header=suiteNode("tr",null,thead);
      for(const name of ["h"+selected,"原生哈希","执行后状态根","块类 / 原点 / 位置","证据"])suiteNode("th",name,header);
      const body=suiteNode("tbody",null,table);
      for(const [reader,item] of picked){
        const row=suiteNode("tr",null,body);row.dataset.reader=reader;
        suiteNode("th",tracks[reader],row);suiteNode("td",fmt(item?.hash),row);
        suiteNode("td",fmt(item?.root),row);suiteNode("td",item?[item.kind,item.origin==null?"":"origin b"+item.origin,
          typeof item.position==="string"?item.position:l1(item.position)].filter(Boolean).join(" · "):"未记录",row);
        const linked=suiteNode("td",null,row);
        if(item){seek(item.seq,linked);fileButton(item.source,item,linked);}
      }
      const byValue=new Map();
      for(const [key,item] of picked)if(item?.hash&&item?.root){
        const k=item.hash+"/"+item.root;
        if(!byValue.has(k))byValue.set(k,[]);
        byValue.get(k).push(tracks[key]);
      }
      const compared=[...byValue.values()].flat();
      if(compared.length>1)suiteNode("p",byValue.size===1?"已记录值相同 · "+compared.join(" / "):
        "同高度已记录值不同 · "+[...byValue.values()].map(g=>g.join(" / ")).join("；"),comparison).className="resume-note";
    }
    height.oninput=()=>{if(current)compare(current.chains);};

    return row=>{
      factsNode.replaceChildren();chainsNode.replaceChildren();comparison.replaceChildren();
      if(!row){current=null;clocks.textContent="";return;}
      current=readPrefix(events,indices.get(row.seq));
      const {facts,chains}=current;
      const cards=["fault","halt","duty","cut-d_a","cut-d_b","apply-gfr_a","apply-gfr_b","activate",
        "broadcast","transaction_observed","inclusion","finality","first-physical","first-padding","regular-first",
        ...["signer","signature"].flatMap(k=>[0,1,2].map(i=>k+"-"+i)),
        ...[...facts.keys()].filter(k=>k.startsWith("enter-")),
        "transaction-batch","inbox-d_a","inbox-d_b","wait-d_a","wait-d_b","proof","regional","complete","g-hub","endpoint","wall","service",
        "boundary-hit","boundary-release"];
      for(const key of cards){
        const event=facts.get(key);
        if(!event && !["fault","halt","duty","cut-d_a","cut-d_b","activate","broadcast","first-physical","regular-first"].includes(key))continue;
        const card=suiteNode("div",null,factsNode);card.className="state-card";card.dataset.fact=key;
        const title=factNames[key]??key.replace(/^signer-(\d+)$/,"S$1 当前观察").replace(/^signature-(\d+)$/,"S$1 已签署");
        suiteNode("small",title,card);
        if(event){
          suiteNode("strong",summarize(key,event.value),card);
          seek(event.seq,card);
          fileButton(event.value.evidence??event.value.operations_source??event.value.wall_source,event,card);
          const detail=suiteNode("details",null,card);suiteNode("summary",event.label,detail);
          const {chain,...values}=event.value;
          suiteNode("pre",JSON.stringify(values,null,2),detail);
        }else if(key==="broadcast"&&certifiedZero&&indices.get(row.seq)===model.rows.length-1){
          const a=suiteNode("a","独立报告记录零控制",card);a.href=certifiedZero.sourceURL;
        }else suiteNode("strong","当前前缀未记录",card);
      }
      const localClock=row.positions?.local_clock;
      const projectedCurrent=events.find(event=>event.seq===row.seq);
      clocks.textContent="虚拟时间 "+seconds(row.delivered_us)+" · 公共键 "+
        fmt(row.positions?.public_key_us??projectedCurrent?.value?.position?.key_us??projectedCurrent?.value?.theta_us)+
        " µs · 本地钟 "+fmt(localClock??projectedCurrent?.value?.local_time_us)+" · 墙钟 "+
        (facts.get("wall")?.value.wall_pause.elapsed_us??"未记录")+" µs";
      for(const [reader,blocks] of chains){
        const card=suiteNode("div",null,chainsNode);card.className="state-card";card.dataset.reader=reader;
        suiteNode("small",tracks[reader],card);
        const head=blocks.size?blocks.get(Math.max(...blocks.keys())):null;
        suiteNode("strong",head?"h"+head.height:"当前前缀未记录",card);
        if(head){
          seek(head.seq,card);
          fileButton(head.source,head,card);
        }
      }
      compare(chains);
    };
  }

  return {build,mount,readPrefix};
})();
