"""Render a self-contained, offline timing comparison from checked traces."""
import json
import evaluate

cases = evaluate.check(evaluate.HERE / "results")
data = {}
for name, result in cases.items():
    if not name.startswith("paced-"):
        continue
    points = []
    for row in result["rows"]:
        points.append([row["issue"] / 1e6] + [
            [t / 1e6 for t in row[field][:2]] for field in ("pc", "ac", "cover")])
    data[name.removeprefix("paced-")] = points

page = """<!doctype html>
<html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>OK-1 时间线 · 窗口与确认</title>
<style>
*{box-sizing:border-box}body{background:#f2f4f2;color:#132f3e;margin:auto;padding:3vw;max-width:1400px;font:16px/1.55 system-ui,sans-serif}
h1{font-size:clamp(24px,3vw,40px);letter-spacing:-.04em;line-height:1.2;margin:8px 0} header{font-weight:700;color:#417067;letter-spacing:.14em;font-size:13px}
nav,.legend{display:flex;gap:16px;flex-wrap:wrap;margin:20px 0}label{display:flex;align-items:center;gap:6px}select{font:inherit;color:inherit;padding:4px;border:1px solid #b1c0bb;border-radius:5px;background:white}
section{display:grid;grid-template-columns:1fr 1fr;gap:14px} article{background:white;border:1px solid #d1dfd9;border-radius:12px;padding:14px;min-width:0}
h2{margin:0;font-size:18px}small{color:#456075}svg{width:100%;display:block;margin-top:8px}text{font:12px system-ui,sans-serif;fill:#40576a}
.legend{font-size:14px}.legend span{font-weight:650}#summary{font-weight:650}footer{font-size:14px;color:#405865;margin-top:22px}
@media(max-width:910px){section{grid-template-columns:1fr}body{padding:16px}article{padding:10px}}
</style>
<header>OK-1　/　COMMONWARE　·　SEED 42</header>
<h1>下一块什么时候能发？</h1>
<p>同一份 10 ms 输入流，左图等待上一块 Complete，右图允许多个提议同时在途。每行是一块，横轴是从首块发送起的虚拟时间。两图使用同一刻度。</p>
<nav>
<label>位置<select id="region"><option value="r2">R2 双区域</option><option value="r1">R1 单区域</option></select></label>
<label>正文<select id="size"><option value="4096">4 KiB</option><option value="131072">128 KiB</option></select></label>
<label>分发<select id="mode"><option value="full">Full</option><option value="coded">Coded</option></select></label>
<label>右图<select id="win"><option value="4">W = 4</option><option value="2">W = 2</option></select></label>
<label>观测者<select id="observer"><option value="0">A · leader</option><option value="1">Replica 1</option></select></label></nav>
<div class="legend"><span style="color:#7b858e">┄ 输入等待</span><span>│ 发出提议</span><span style="color:#964aaa">◆ PC 位置承诺</span><span style="color:#b9510d">▲ AC 可取回</span><span style="color:#007760">● Regional decision</span></div>
<section><article id="left"></article><article id="right"></article></section>
<p id="summary" aria-live="polite"></p>
<footer>悬停查看单块时间。PC 和 AC 可以先后到达。PC 只在该租期达到该位置时约束内容，AC 不保证执行完成。Replica 1 在 R2 位于另一区域。这里用了 15 个投票者、1 Gbit/s、每块 0.25 ms 的模拟执行延迟。未计入实际密码学、磁盘与 CPU 耗时。<a href="REPORT_zh.md">阅读结果与限制</a></footer>
<script>
const runs=__DATA__, get=id=>document.getElementById(id), fmt=x=>x.toFixed(2);
function draw(){
 const key=[get("region").value,get("mode").value,get("size").value].join("-")+"-w";
 const o=Number(get("observer").value), w=Number(get("win").value);
 const sets=[1,w].map(n=>runs[key+n].map(([s,p,a,f])=>[s,p[o],a[o],f[o]]));
 const end=Math.ceil(Math.max(...sets.map(d=>d.at(-1)[3]))/40)*40, x=v=>36+v*518/end;
 function render(which,rows,n){
  const mean=f=>rows.reduce((a,row,i)=>a+f(row,i),0)/rows.length;
  const gap=rows.at(-1)[0]/15, latency=mean(r=>r[3]-r[0]), age=mean((r,i)=>r[3]-i*10);
  let s='<svg role="img" aria-label="W = '+n+' 实测时间线" viewBox="0 0 585 444">';
  for(let j=0;j<=8;j++){
    let t=end*j/8;
    s+='<path stroke="#e0ebe5" d="M'+x(t)+' 10v395"/><text text-anchor="middle" x="'+x(t)+'" y="427">'+t+'</text>';
  }
  s+='<text x="564" y="427">ms</text>';
  rows.forEach(([start,p,a,f],i)=>{
   let y=21+25*i;
   s+='<g transform="translate(0 '+y+')"><title>第 '+(i+1)+' 块　发出 '+fmt(start)+'　PC '+fmt(p)+'　AC '+fmt(a)+'　决定 '+fmt(f)+' ms</title>';
   s+='<rect width="580" height="23" y="-11" fill="transparent"/><text x="4" y="4">'+(i+1)+'</text>';
   s+='<path stroke="#9ba3a9" stroke-dasharray="3 3" stroke-width="2" d="M'+x(10*i)+' 0H'+x(start)+'"/>';
   s+='<path stroke="#93cdbc" stroke-width="4" d="M'+x(start)+' 0H'+x(f)+'"/><path stroke="#173548" stroke-width="2" d="M'+x(start)+' -5v10"/>';
   s+='<path fill="#964aaa" d="M'+x(p)+' -10l4 4 -4 4 -4 -4Z"/><path fill="#b9510d" d="M'+x(a)+' 2l4 7h-8Z"/>';
   s+='<circle r="3.6" fill="#007760" cx="'+x(f)+'" cy="0"/></g>';
  });
  get(which).innerHTML='<h2>W = '+n+'　平均发送间隔 '+fmt(gap)+' ms</h2><small>平均发出到决定 '+fmt(latency)+' ms　·　输入到决定 '+fmt(age)+' ms</small>'+s+'</svg>';
  return age;
 }
 const a=render("left",sets[0],1), b=render("right",sets[1],w);
 get("summary").textContent="16 块的平均输入到决定时间从 "+fmt(a)+" ms 变为 "+fmt(b)+" ms。";
}
document.querySelectorAll("select").forEach(s=>s.onchange=draw);draw();
</script></html>"""
(evaluate.HERE / "timeline.html").write_text(page.replace("__DATA__", json.dumps(data, separators=(",", ":"))))
