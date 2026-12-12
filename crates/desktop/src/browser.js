(request => {
  if (window !== top || !isSecureContext || !/^https?:$/.test(location.protocol)) return null
  const {origin, href} = location
  const title = document.title.trim()
  const clean = text => text.length <= 240 && !/[\p{Cc}\p{Bidi_Control}]/u.test(text)
  if (!clean(title) || !clean(origin)) return null
  const registry = Symbol.for("carry.named-field.v1")
  if (request.action === "list") window[registry] ??= new WeakMap()
  const bindings = window[registry]
  if (!bindings) return null

  const name = field => (
    field.getAttribute("aria-label") ||
    field.getAttribute("aria-labelledby")?.split(/\s+/).map(id => document.getElementById(id)?.innerText).join(" ") ||
    field.labels?.[0]?.innerText ||
    field.placeholder || ""
  ).trim()
  const visible = field => {
    if (field.id && document.querySelectorAll("#" + CSS.escape(field.id)).length !== 1) return false
    if (field.type !== "text" && field.type !== "textarea") return false
    if (field.matches(":disabled, [readonly], [aria-disabled=true], [aria-readonly=true]") ||
        field.closest("[hidden], [inert], [aria-hidden=true]")) return false
    if (!["", "on", "off"].includes(field.autocomplete)) return false
    if (getComputedStyle(field).webkitTextSecurity !== "none") return false
    if (!field.checkVisibility({opacityProperty: true, visibilityProperty: true})) return false
    const box = field.getBoundingClientRect()
    return document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2) === field
  }

  const fields = document.querySelectorAll("input,textarea")
  if (fields.length > 256) return null
  const candidates = new Map()
  for (const field of fields) {
    const label = name(field)
    if (!label || !clean(label)) continue
    const key = label.normalize().toLowerCase().replace(/:$/, "").trim()
    candidates.set(key, candidates.has(key) ? null : { field, label })
  }

  const choices = []
  for (const entry of candidates.values()) {
    if (!entry || !visible(entry.field)) continue
    const {field, label} = entry
    const signature = JSON.stringify([href, title, label, field.type, field.id, field.name])
    if (request.action === "list") {
      if (field.value !== "") continue
      const key = crypto.randomUUID()
      bindings.set(field, { key, signature })
      choices.push({origin, title, key, label})
      continue
    }
    const record = bindings.get(field)
    if (record?.key !== request.key || record.signature !== signature) continue
    if (request.action === "read") return field.value.length <= 4096 ? field.value : null
    if (request.action !== "write" || record.used || field.value !== "") return false
    if (field.type === "text" && /[\r\n]/.test(request.text)) return false
    if (field.maxLength >= 0 && request.text.length > field.maxLength) return false
    record.used = true
    field.setRangeText(request.text, 0, 0, "end")
    field.dispatchEvent(new Event("input", { bubbles: true }))
    return true
  }
  return request.action === "list" ? choices : null
})
