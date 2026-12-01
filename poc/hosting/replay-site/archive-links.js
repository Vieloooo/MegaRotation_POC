const noticeText="完整原件留在归档服务器。本 HTTPS 回放提供已封存的投影、原件路径及摘要。";

export function installArchiveLinks(assetRoot) {
  const sourceIndex=new URL("../sources.html",assetRoot);
  const home=new URL("../index.html",assetRoot);
  const archiveRequired=link=>{
    if(link.dataset.archiveOriginal)return true;
    const href=link.getAttribute("href");
    if(!href)return false;
    try{
      const url=new URL(href,document.baseURI);
      return url.protocol==="file:" || (url.origin===home.origin && url.pathname.split("/").includes(".build"));
    }catch{ return false; }
  };

  function adapt(link) {
    if(link.dataset.archiveOriginal)return;
    if(link.id==="replay-home"){
      if(link.href!==home.href)link.href=home.href;
      return;
    }
    const href=link.getAttribute("href")??"";
    if(/^(?:\.\/)?(?:resume-replay-)?provenance\.json$/.test(href)){
      link.href=sourceIndex.href;
      link.removeAttribute("download");
      return;
    }
    if(archiveRequired(link)){
      link.dataset.archiveOriginal=href;
      link.href="#";
      link.removeAttribute("target");
      link.removeAttribute("download");
      link.title="完整原件留在归档服务器";
    }
  }

  function visit(node) {
    if(node.nodeType!==Node.ELEMENT_NODE)return;
    if(node.matches("a[href]"))adapt(node);
    for(const link of node.querySelectorAll("a[href]"))adapt(link);
  }

  function block(event) {
    const link=event.target.closest?.("a");
    if(!link || !archiveRequired(link))return;
    event.preventDefault();
    event.stopImmediatePropagation();
    let notice=document.getElementById("archive-original-unavailable");
    if(!notice){
      notice=document.createElement("p");
      notice.id="archive-original-unavailable";
      notice.setAttribute("role","status");
    }
    notice.textContent=noticeText;
    link.after(notice);
  }

  document.addEventListener("click",block,true);
  document.addEventListener("auxclick",block,true);
  visit(document.documentElement);
  const observer=new MutationObserver(records=>{
    for(const record of records){
      if(record.type==="attributes")visit(record.target);
      for(const node of record.addedNodes)visit(node);
    }
  });
  observer.observe(document.documentElement,{subtree:true,childList:true,attributes:true,attributeFilter:["href"]});
}
