(function observe(request, suggest) {
  const {origin,href,protocol} = location
  if (window !== top || !isSecureContext || !/^https?:$/.test(protocol) ||
      (request.origin && request.origin !== origin) || document.hidden) return null
  const key = Symbol.for("carry.observed-fields.v2")
  if (!window[key]) {
    const bound = new WeakMap()
    const state = window[key] = {bound, id:crypto.randomUUID(), changed:false}
    const mark = () => { state.changed = true; state.wake?.() }
    for (const event of ["focusin","pagehide","visibilitychange"]) document.addEventListener(event,mark,true)
    document.addEventListener("change", e => {
      if (!e.isTrusted || !bound.get(e.target)?.manual || Date.now()>state.until) return
      const sample=observe({...state.config,capture:true})
      if(sample && sample.demonstrated.length &&
         Object.entries(sample.observation.fields).every(([k,v])=>!v || sample.demonstrated.includes(k))) {
        state.committed=sample.observation
        mark()
      }
    },true)
    document.addEventListener("input", e => {
      const field = bound.get(e.target)
      if (field && Date.now()<=state.until) {
        field.manual = e.isTrusted && !e.isComposing && ["text","textarea"].includes(e.target.type) ? e.target.value : null
        state.committed=null
        mark()
      }
    }, true)
  }
  const state = window[key]
  const {id,bound} = state
  if(!request.capture) {
    state.until=Date.now()+Math.max(5000,request.timeout||0)
    state.config={origin,item:request.item,facts:request.facts}
  }
  if (request.wait) {
    if(state.changed) return true
    return new Promise(resolve=>{
      const done = () => {
        clearTimeout(timer)
        changes.disconnect()
        state.wake = null
        resolve(true)
      }
      state.wake = done
      const timer = setTimeout(done,request.timeout)
      const changes = new MutationObserver(list=>{
        if(list.some(m=>m.target.parentElement?.closest("table,dl,form,title") ||
           m.target.closest?.("table,dl,form,title") ||
           [...m.addedNodes,...m.removedNodes].some(n=>n.matches?.("input,textarea,form,dl,table")))) done()
      })
      changes.observe(document,{subtree:true,characterData:true,childList:true})
    })
  }
  state.changed=false
  const clean = text => !!text && text.length <= 240 && !/[\p{Cc}\p{Bidi_Control}]/u.test(text)
  const unique = field => !field.id || document.querySelectorAll("#"+CSS.escape(field.id)).length === 1
  const eligible = el => !el.closest("[hidden],[inert],[aria-hidden=true]") &&
    el.checkVisibility({opacityProperty:true,visibilityProperty:true})
  const row = document.activeElement?.closest("tbody tr")
  const table = row?.closest("table")
  const header = table?.tHead?.rows[0]
  if(row && (!header || header.cells.length!==row.cells.length ||
    [...header.cells,...row.cells].some(c=>c.colSpan!==1 || c.rowSpan!==1))) return null
  const column = cell => header?.cells[cell?.cellIndex]?.innerText.trim()
  const name = field => (field.getAttribute("aria-label") ||
    field.getAttribute("aria-labelledby")?.split(/\s+/).map(key=>document.getElementById(key)?.innerText).join(" ") ||
    field.labels?.[0]?.innerText || column(field.closest("td")) || field.placeholder || "").trim()
  const normalize = s => s.normalize().toLowerCase().replace(/:\s*$/, "").trim()
  const sensitive = s => /pass(word|code)|secret|token|payment|credit card|security code|one.time|pin\b|cvv|ssn/i.test(s)
  const fields = (row || document).querySelectorAll("input,textarea")
  const terms = row ? [] : document.querySelectorAll("dl dt")
  if (fields.length > 128 || terms.length > 32) return null
  const facts = new Map(), candidates = new Map()
  const context = (label,value) => {
    if (!clean(label) || sensitive(label) || !clean(value)) return
    if (request.facts.length && request.item !== label && !request.facts.includes(label)) return
    facts.set(label,facts.has(label)?null:value)
  }
  if(row) for(const cell of row.cells) {
    if(!cell.querySelector("input,textarea") && eligible(cell))
      context(column(cell),cell.innerText.trim().replace(/\s+/g," "))
  }
  for(const term of terms) {
    const next = term.nextElementSibling
    if(next?.tagName === "DD" && eligible(term) && eligible(next)) context(term.innerText.trim(),next.innerText.trim())
  }
  for (const field of fields) {
    const label=name(field)
    if (!clean(label) || sensitive(label+" "+field.name+" "+field.id)) continue
    const key=normalize(label)
    candidates.set(key,candidates.has(key)?null:{label,field})
  }
  const slots = new Map(), demonstrated = [], signature = []
  for (const entry of candidates.values()) {
    if (!entry) continue
    const {field,label}=entry
    if(!["text","textarea"].includes(field.type) || !unique(field) || !eligible(field) ||
       !["","off","on"].includes(field.autocomplete) || getComputedStyle(field).webkitTextSecurity!=="none") continue
    if(field.readOnly || field.matches("[aria-readonly=true]")) {
      context(label,field.value.trim())
      continue
    }
    if(field.matches(":disabled,[aria-disabled=true]")) continue
    const box=field.getBoundingClientRect()
    if(document.elementFromPoint(box.x+box.width/2,box.y+box.height/2)!==field) continue
    if(!bound.has(field)){
      if(field.value!=="") continue
      bound.set(field,{key:crypto.randomUUID()})
    }
    const record = bound.get(field)
    if(field.value.length>4096) return null
    signature.push([record.key,label,field.type,field.id,field.name,field.maxLength])
    slots.set(label,field)
  }
  if(!slots.size || [...facts.values()].includes(null)) return null
  const possible = [...facts].filter(([,v])=>/\d/.test(v))
  const itemKey = request.item || (possible.length===1 ? possible[0][0] : null)
  const item=facts.get(itemKey)
  if (!item || request.facts.some(k=>!facts.has(k) || k===itemKey)) return null
  facts.delete(itemKey)
  if (!facts.size) return null
  const observation={
    scope: origin+" · "+(row?"table":"form")+" · "+itemKey,
    item,
    revision: JSON.stringify([id,href,document.title,signature]),
    facts:Object.fromEntries(facts),
    fields:Object.fromEntries([...slots].map(([label,field])=>[label,field.value]))
  }
  if(request.focus && document.activeElement!==slots.get(request.focus)) return null
  const owner=JSON.stringify([observation.scope,item,observation.facts])
  for(const [label,field] of slots){
    const record = bound.get(field)
    if(record.owner!==owner || record.manual!==field.value) record.manual=null
    record.owner=owner
    if(record.manual) demonstrated.push(label)
  }
  if(!request.before) {
    const committed=state.committed
    if(!request.capture) state.committed=null
    const focused=[...slots].find(([,field])=>field===document.activeElement)?.[0]
    return {origin,observation,demonstrated,committed,focused}
  }
  const expected=request.before
  const equal=(a,b)=>Object.keys(a).length===Object.keys(b).length &&
    Object.keys(a).every(k=>Object.hasOwn(b,k) && a[k]===b[k])
  if(!["scope","item","revision"].every(k=>expected[k]===observation[k]) ||
    !equal(expected.fields,observation.fields) || !equal(expected.facts,observation.facts)) return false
  const edits=request.suggest || [request.edit]
  for(const {field:label,value} of edits) {
    const field=slots.get(label)
    if(!field || field.value || (field.type==="text" && /[\r\n]/.test(value)) ||
       field.maxLength>=0 && value.length>field.maxLength) return false
  }
  if(request.check) return true
  if(request.suggest) return suggest(request,slots,()=>observe({...request,check:true})===true)
  const {field:label,value}=request.edit
  const field=slots.get(label)
  if (!Number.isFinite(request.expires) || Date.now() >= request.expires) return false
  field.setRangeText(value,0,0,"end")
  field.dispatchEvent(new Event("input",{bubbles:true}))
  return true
})
