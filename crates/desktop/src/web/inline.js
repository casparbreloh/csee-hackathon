function inline({op, origin:pin, token, suffix}) {
  const {origin, protocol, hostname} = location
  const loopback = ["localhost", "127.0.0.1", "[::1]"].includes(hostname)
  if (window !== top || !isSecureContext || !(protocol === "https:" || protocol === "http:" && loopback) ||
      !(pin === origin || pin === null && op === "poll")) return null

  const key = Symbol.for("carry.activity.inline.v1")
  if (op === "clear") {
    window[key]?.clear()
    return {origin}
  }
  if (op === "show") {
    const status = window[key]?.show(token, suffix) ?? "stale"
    return {origin, outcome:{token, status}}
  }
  if (op !== "poll") return null
  const state = window[key] ??= install()
  return {origin, ...state.poll(pin !== null)}

  function sensitive(text) {
    if (text.length > 632) return true
    const raw = text.normalize("NFKC")
    const words = raw.replace(/([a-z])([A-Z])/g, "$1 $2")
      .replace(/([A-Z])([A-Z][a-z])/g, "$1 $2").toLowerCase()
    const compact = words.replace(/[^a-z0-9]/g, "")
    return /[\p{Cc}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\p{Sc}@<>`]|:\/\/|(?:\p{N}\D*){4}/u.test(raw) ||
      /\b(?:sk-|gh[pousr]_|github_pat_|xox[bp]-|akia|eyj|bearer\b)/i.test(raw) ||
      /\b(?:pin|otp|totp|ssn|card|bic|cc|pwd|mfa|usd|eur|gbp|chf|jpy|cny|aud|cad|inr|btc)\b/.test(words.replace(/_/g, " ")) ||
      /password|passwort|passcode|passphrase|passkey|secret|token|securitycode|verificationcode|onetime|apikey/.test(compact) ||
      /pincode|userpin|authentication|securityanswer|socialsecurity|email|phone|address|emergencycontact/.test(compact) ||
      /privat|birthdate|dateofbirth|passport|incognito|inkognito|confidential|medical|diagnosis|patient/.test(compact) ||
      /payment|creditcard|debitcard|cardnumber|cardholder|bank|accountnumber|iban|cvv|cvc|balance|salary/.test(compact) ||
      /price|amount|billing|ccnumber|2fa|creditlimit|routing|expiry|expirationdate|swiftcode|sortcode|kreditkarte|konto/.test(compact) ||
      /systemprompt|ignoreprevious|ignoreallinstructions|developerinstructions/.test(compact)
  }

  function read(field) {
    if (!document.hasFocus() || document.hidden || document.fullscreenElement || document.activeElement !== field ||
        field.closest(":modal,:popover-open") ||
        field.closest("[hidden],[inert],[data-private],[data-sensitive],[aria-hidden=true],[aria-disabled=true],[aria-readonly=true]") ||
        field.labels?.length || field.matches(":disabled,[readonly],[aria-labelledby],[aria-describedby]") ||
        !field.checkVisibility({opacityProperty:true,visibilityProperty:true})) return
    const rich = field.isContentEditable
    if (rich ? field === document.body || field.querySelector("[hidden],[inert],[aria-hidden=true],[contenteditable=false],input,textarea,[data-private],[data-sensitive]")
             : !field.matches("input,textarea") || !["text","search","textarea"].includes(field.type)) return
    if (!["","on","off"].includes(field.getAttribute("autocomplete") || "")) return
    const attributes = ["aria-label","placeholder","title","name","id","aria-description","aria-placeholder"]
      .map(name => field.getAttribute(name)?.trim() || "")
    if (attributes.some(sensitive)) return
    const label = attributes.slice(0, 3).find(Boolean) || "Text"
    const prefix = rich ? field.innerText : field.value
    if (label.length > 128 || prefix.length > 512 || prefix.trim().length < 2 ||
        !/\p{L}/u.test(prefix) || sensitive(prefix)) return
    let node = field, caret
    if (rich) {
      const selection = getSelection()
      node = selection.focusNode
      if (!selection.isCollapsed || node?.nodeType !== Node.TEXT_NODE || !field.contains(node) ||
          selection.focusOffset !== node.length || prefix !== field.textContent || prefix.endsWith("\u00a0")) return
      for (let part = node; part !== field; part = part.parentNode) if (part.nextSibling) return
      caret = selection.getRangeAt(0).getBoundingClientRect()
      if (!caret.height) return
    } else if (field.selectionStart !== prefix.length || field.selectionEnd !== prefix.length) return
    const css = getComputedStyle(rich ? node.parentElement : field)
    if (css.webkitTextSecurity !== "none" || css.direction !== "ltr" || css.writingMode !== "horizontal-tb" ||
        css.textTransform !== "none" || !["start","left"].includes(css.textAlign) || css.transform !== "none") return
    const box = field.getBoundingClientRect()
    if (Math.abs(box.width-field.offsetWidth) > 1 || Math.abs(box.height-field.offsetHeight) > 1 ||
        !field.contains(document.elementFromPoint(box.x+box.width/2, box.y+box.height/2))) return
    const signature = JSON.stringify([location.href, attributes, field.type, field.maxLength, box, caret,
      field.scrollTop, field.scrollLeft, css.font, css.letterSpacing, css.wordSpacing, css.padding, css.textIndent])
    return {field, node, prefix, label, signature, box, caret, css}
  }

  function render({field, css, prefix, caret, box}, suffix) {
    const host = document.createElement("div")
    host.setAttribute("aria-hidden", "true")
    host.style.cssText = "all:initial;position:fixed;display:flex;align-items:center;white-space:pre;pointer-events:none;user-select:none;z-index:2147483647"
    const root = host.attachShadow({mode:"closed"})
    const text = document.createElement("span")
    text.setAttribute("data-suffix","")
    text.style.color = "#80829c"
    for (const prop of ["fontFamily","fontSize","fontWeight","fontStyle","fontStretch","fontVariant",
      "fontFeatureSettings","lineHeight","letterSpacing","wordSpacing"]) text.style[prop] = css[prop]
    document.documentElement.append(host)
    const inset = side => parseFloat(css["padding"+side]) + parseFloat(css["border"+side+"Width"])
    if (!caret) {
      const mirror = text.cloneNode()
      const single = field.tagName === "INPUT"
      const width = field.clientWidth - parseFloat(css.paddingLeft) - parseFloat(css.paddingRight)
      Object.assign(mirror.style, {position:"fixed", visibility:"hidden", width:width+"px",
        whiteSpace:single ? "pre" : css.whiteSpace, overflowWrap:css.overflowWrap, wordBreak:css.wordBreak,
        textIndent:css.textIndent, left:box.left+inset("Left")-field.scrollLeft+"px",
        top:box.top+inset("Top")-field.scrollTop+"px"})
      mirror.textContent = prefix
      root.append(mirror)
      const range = document.createRange()
      range.setStart(mirror.firstChild, prefix.length)
      caret = range.getBoundingClientRect()
      mirror.remove()
      if (single) caret.y = (box.top+inset("Top")+box.bottom-inset("Bottom")-caret.height)/2
    }
    const x = caret.left, y = caret.y + caret.height/2
    host.style.left = x+"px"
    host.style.top = y+"px"
    host.style.transform = "translateY(-50%)"
    text.textContent = suffix
    const svg = document.createElementNS("http://www.w3.org/2000/svg","svg")
    svg.style.cssText = "width:24px;height:24px;margin:0 2px 0 1px;filter:drop-shadow(0 1px 1px #17144045)"
    const path = document.createElementNS(svg.namespaceURI,"path")
    path.setAttribute("d","M5 4.4 18.6 10.2 12.2 12.3 9.6 18.6Z")
    path.style.cssText = "fill:#8b7cf6;stroke:white;stroke-width:1.6;stroke-linejoin:round"
    svg.append(path)
    const badge = document.createElement("kbd")
    badge.style.cssText = "font:600 13px/18px system-ui;color:white;background:#5250d4;border-radius:7px;padding:2px 7px;box-shadow:0 2px 2px #19144735,inset 0 -2px #17145644"
    badge.textContent = "⇥ Tab"
    root.append(text, svg, badge)
    const bounds = host.getBoundingClientRect(), end = text.getBoundingClientRect()
    const visible = () => host.isConnected && text.textContent === suffix &&
      [host, text, badge].every(el => el.checkVisibility({opacityProperty:true,visibilityProperty:true})) &&
      JSON.stringify(host.getBoundingClientRect()) === JSON.stringify(bounds) &&
      [x, end.right-1].every(px => field.contains(document.elementFromPoint(px, y)))
    if (!caret.height || !end.width || Math.abs(end.left-x) > 1 || x < box.left ||
        end.right > box.right || bounds.right > innerWidth || bounds.top < 0 ||
        bounds.bottom > innerHeight || !visible()) {
      host.remove()
      return
    }
    return {visible, remove:() => host.remove()}
  }

  function install() {
    const controller = new AbortController()
    const listen = (type, fn) => window.addEventListener(type, fn, {capture:true, signal:controller.signal})
    let lease, check, edit, outcome, before, composing = false, writing = false
    function reset(status = "stale") {
      clearInterval(check)
      before = null
      if (edit?.hint) {
        edit.hint.remove()
        outcome = {token:edit.token, status}
      }
      edit = null
    }
    function clear() {
      controller.abort()
      clearTimeout(lease)
      reset()
      delete window[key]
    }
    function current() {
      const now = edit && read(edit.field)
      return now && performance.now() < edit.ready + 10000 &&
        now.node === edit.node && now.prefix === edit.prefix && now.signature === edit.signature &&
        (!edit.hint || edit.hint.visible())
    }
    function recheck() {
      if (edit && !current()) reset()
    }
    listen("pagehide", clear)
    listen("blur", () => { composing = false; reset() })
    for (const type of ["focusin","pointerdown","pointermove","wheel","resize","scroll","visibilitychange","popstate","hashchange"])
      listen(type, () => reset())
    listen("selectionchange", recheck)
    listen("compositionstart", () => { composing = true; reset() })
    listen("compositionend", () => { composing = false; reset() })
    const ordinary = e => !writing && !composing && e.isTrusted && !e.isComposing &&
      e.inputType === "insertText" && !!e.data
    listen("beforeinput", e => {
      reset()
      if (ordinary(e)) before = e.target
    })
    listen("input", e => {
      const manual = ordinary(e) && before === e.target
      reset()
      if (!manual) return
      const snapshot = read(e.target)
      if (snapshot) edit = {...snapshot, ready:performance.now()+250}
    })
    listen("keydown", e => {
      if (!e.isTrusted) return
      if (!edit?.hint || e.target !== edit.field || e.repeat || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey ||
          e.isComposing || e.defaultPrevented || !["Tab","Escape"].includes(e.key) || !current()) return reset()
      e.preventDefault()
      e.stopImmediatePropagation()
      if (e.key === "Escape") return reset("dismissed")
      const {field, prefix, suffix} = edit
      reset("failed")
      const receipt = outcome
      writing = true
      try {
        if (document.execCommand("insertText", false, suffix)) queueMicrotask(() => {
          if (field.isConnected && (field.isContentEditable ? field.innerText : field.value) === prefix + suffix)
            receipt.status = "verified"
        })
      } finally {
        writing = false
      }
    })
    function poll(pinned) {
      clearTimeout(lease)
      lease = setTimeout(clear, 10000)
      if (!pinned) return
      recheck()
      const response = {}
      if (outcome) {
        response.outcome = outcome
        outcome = null
      }
      if (edit && !edit.token && performance.now() >= edit.ready) {
        edit.token = crypto.randomUUID()
        const {token, label, prefix} = edit
        response.candidate = {token, label, prefix}
      }
      return response
    }
    function show(token, suffix) {
      if (!token || token !== edit?.token || edit.hint) return "stale"
      if (!current()) { reset(); return "stale" }
      const {field, prefix} = edit
      if (typeof suffix === "string" && suffix.length > 0 && suffix.length <= 32 &&
          suffix.trim().split(/\s+/).length <= 8 && !/^\s\s/.test(suffix) &&
          !(prefix.endsWith(" ") && suffix.startsWith(" ")) &&
          suffix === suffix.trimEnd() && !sensitive(prefix+suffix) &&
          !(field.isContentEditable && /\u00a0|  /.test(suffix)) &&
          !(field.maxLength >= 0 && prefix.length+suffix.length > field.maxLength)) {
        edit.hint = render(edit, suffix)
      }
      if (!edit.hint) { reset(); return "hidden" }
      edit.suffix = suffix
      check = setInterval(recheck, 100)
      return "shown"
    }
    return {poll, show, clear}
  }
}
