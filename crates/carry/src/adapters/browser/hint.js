function hint({suggest,timeout}, slots, current) {
  let index=0
  const active=document.activeElement
  if (active!==slots.get(suggest[0].field)) return "hidden"

  const host=document.createElement("div")
  host.setAttribute("data-carry-hint","")
  host.style.cssText="all:initial;position:fixed;inset:0;pointer-events:none;z-index:2147483647"
  const shadow=host.attachShadow({mode:"closed"})
  const style=document.createElement("style")
  style.textContent="[data-carry-blank]::placeholder{color:transparent!important;opacity:0!important}"
  const marker=document.createElement("div")
  marker.style.cssText="display:flex;align-items:center;gap:3px;position:fixed;color:#898fa7;font:600 12px/1 -apple-system,system-ui,sans-serif;filter:drop-shadow(0 1px 2px #12192c35)"
  marker.innerHTML='<svg width="20" height="22" viewBox="0 0 24 26"><path d="M2 4Q1 1 4 2L21 9Q24 10.5 21 12L14 14Q13 14 12 16L10 23Q8.5 26 7 22Z" fill="currentColor" stroke="white" stroke-width="1.6" stroke-linejoin="round"/></svg><span style="padding:4px 8px 5px;border:1px solid #18203c21;border-radius:20px;background:#ffffffed;white-space:nowrap">⇥ tab</span>'
  shadow.append(marker)
  const rows=suggest.map(({field,value})=>{
    const slot=slots.get(field)
    const css=getComputedStyle(slot)
    const box=slot.getBoundingClientRect()
    const ghost=document.createElement("div")
    ghost.style.cssText="position:fixed;box-sizing:border-box;overflow:hidden;color:#959db5;white-space:pre-wrap;overflow-wrap:anywhere;user-select:none"
    const x=box.x+parseFloat(css.borderLeftWidth)+parseFloat(css.paddingLeft)
    const line=parseFloat(css.lineHeight) || parseFloat(css.fontSize)*1.25
    const single=slot.tagName==="INPUT"
    const y=single?box.y+(box.height-line)/2:box.y+parseFloat(css.paddingTop)+parseFloat(css.borderTopWidth)
    Object.assign(ghost.style,{left:x+"px",top:y+"px",width:box.right-x-parseFloat(css.paddingRight)+"px",
      font:css.font,lineHeight:line+"px",letterSpacing:css.letterSpacing,whiteSpace:single?"pre":"pre-wrap"})
    const text=document.createElement("span")
    text.textContent=value
    ghost.append(text)
    shadow.append(ghost)
    return {box,slot,text,ghost}
  })
  document.documentElement.append(host)
  const clear=()=>{
    host.remove()
    style.remove()
    rows.forEach(({slot})=>slot.removeAttribute("data-carry-blank"))
  }
  for(const {box,slot,ghost} of rows){
    if(ghost.scrollWidth>ghost.clientWidth+1 || ghost.getBoundingClientRect().bottom>box.bottom+1){
      clear()
      return "hidden"
    }
    slot.setAttribute("data-carry-blank","")
  }
  document.head.append(style)
  const point=()=>{
    const {box,text,slot}=rows[index]
    const end=Array.from(text.getClientRects()).at(-1)
    if(!end) return false
    marker.style.left=Math.max(2,Math.min(innerWidth-marker.offsetWidth-5,end.right+3))+"px"
    marker.style.top=Math.min(innerHeight-marker.offsetHeight-3,
      slot.tagName==="TEXTAREA"?box.bottom-7:end.bottom-4)+"px"
    return true
  }
  if(!point()){clear();return "hidden"}

  return new Promise(resolve=>{
    const controller=new AbortController()
    const finish=key=>{
      controller.abort()
      observer.disconnect()
      clearTimeout(timer)
      clearInterval(check)
      clear()
      resolve(key)
    }
    const observer = new MutationObserver(() => {
      if(!current()) finish("moved")
    })
    for(const node of document.querySelectorAll("dl,table,form,title")){
      observer.observe(node,{subtree:true,childList:true,characterData:true,attributes:true})
    }
    const timer=setTimeout(()=>finish("expired"),timeout)
    const check=setInterval(()=>{
      if(!host.isConnected || rows.some(({slot,box})=>{
        const current=slot.getBoundingClientRect()
        return !slot.isConnected || slot.value || current.x!==box.x || current.y!==box.y ||
          current.width!==box.width || current.height!==box.height
      })) finish("moved")
    },90)
    const listen=(type,handle)=>window.addEventListener(type,handle,{capture:true,signal:controller.signal})
    for(const type of ["input","pointerdown","pagehide","scroll","resize","focusin","blur","compositionstart"])
      listen(type,()=>finish("moved"))
    listen("keydown",event=>{
      if(!event.isTrusted) return
      if(event.repeat || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ||
         event.isComposing || event.defaultPrevented || document.activeElement!==active ||
         !["Tab","Escape"].includes(event.key)) return finish("moved")
      if(!current()) return finish("moved")
      event.preventDefault()
      event.stopImmediatePropagation()
      if(event.key==="Escape") return finish("escape")
      if(++index===rows.length) return finish({tab:index})
      if(!point()) finish("moved")
    })
  })
}
