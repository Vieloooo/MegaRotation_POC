import {installArchiveLinks} from "./archive-links.js";

const assetRoot = new URL("./", import.meta.url);
const previous = document.getElementById("hosting-payload");
const payload = JSON.parse(previous.textContent);
const status = document.getElementById("hosting-status");

async function verify(bytes, pin) {
  if(bytes.byteLength!==pin.bytes)throw Error("文件长度不符");
  const hash=await crypto.subtle.digest("SHA-256",bytes);
  const actual=Array.from(new Uint8Array(hash),byte=>byte.toString(16).padStart(2,"0")).join("");
  if(actual!==pin.sha256)throw Error("文件 SHA-256 不符");
}

async function fetchChunk(chunk) {
  const response=await fetch(new URL(chunk.path,assetRoot));
  if(!response.ok)throw Error("无法读取分块 · "+response.status);
  const bytes=new Uint8Array(await response.arrayBuffer());
  if(bytes.byteLength!==chunk.bytes)throw Error("分块长度不符");
  return bytes;
}

async function restore(asset) {
  const parts=await Promise.all(asset.chunks.map(fetchChunk));
  const compressed=new Uint8Array(asset.compressed.bytes);
  let cursor=0;
  for(const bytes of parts){
    compressed.set(bytes,cursor);
    cursor+=bytes.byteLength;
  }
  if(cursor!==compressed.byteLength)throw Error("压缩文件长度不符");
  await verify(compressed,asset.compressed);
  const stream=new Blob([compressed]).stream().pipeThrough(new DecompressionStream("gzip"));
  const original=await new Response(stream).arrayBuffer();
  await verify(original,asset.original);
  return {compressed,original};
}

async function openReplay() {
  const {original}=await restore(payload.asset);
  const html=new TextDecoder("utf-8",{fatal:true,ignoreBOM:true}).decode(original);
  const initialHash=location.hash;
  document.open();
  document.write(html);
  document.close();
  installArchiveLinks(assetRoot);
  if(initialHash) {
    // A fragment can be visited before the delayed replay DOM exists.
    let target;
    try { target=document.getElementById(decodeURIComponent(initialHash.slice(1))); } catch {}
    target?.scrollIntoView();
  }
}

function startDownload() {
  const button=document.getElementById("download-provenance");
  button.addEventListener("click",async()=>{
    button.disabled=true;
    status.textContent="正在读取并验证完整来源清单";
    let url;
    try{
      const {compressed}=await restore(payload.asset);
      url=URL.createObjectURL(new Blob([compressed],{type:"application/gzip"}));
      const link=document.createElement("a");
      link.href=url;
      link.download="resume-replay-provenance.json.gz";
      document.body.append(link);
      link.click();
      link.remove();
      status.textContent="已验证并生成完整清单下载";
    }catch(error){
      status.textContent="无法下载来源清单 · "+error.message;
    }finally{
      if(url)setTimeout(()=>URL.revokeObjectURL(url),10000);
      button.disabled=false;
    }
  });
}

if(payload.mode==="download")startDownload();
else openReplay().catch(error=>{
  status.textContent="无法打开回放 · "+error.message;
});
