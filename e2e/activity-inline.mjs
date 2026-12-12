import assert from "node:assert/strict"
import {readFileSync} from "node:fs"
import {createRequire} from "node:module"
import {after, before, test} from "node:test"

const require = createRequire(new URL("../crates/observation/inspector/package.json", import.meta.url))
const {chromium} = require("@playwright/test")
const script = new URL("../crates/desktop/src/web/inline.js", import.meta.url)
const origin = "http://127.0.0.1:8137"
const fixture = `<!doctype html><meta charset="utf-8">
<style>
body { margin: 60px }
input, textarea, [contenteditable] {
  display: block; width: 510px; padding: 8px; border: 1px solid #ccc;
  font: 18px/24px system-ui; margin-bottom: 20px; letter-spacing: 0.5px;
}
</style>
<form><input id="reply" aria-label="Reply">
<textarea id="notes" placeholder="Notes"></textarea>
<div id="draft" contenteditable aria-label="Draft"><strong>Hello</strong></div>
<button>Send</button></form>
<p>Fictional unrelated paragraph</p>
<script>
  window.submits = 0
  document.querySelector("form").onsubmit = e => { e.preventDefault(); submits++ }
  const attach = Element.prototype.attachShadow
  Element.prototype.attachShadow = function(options) {
    return window.overlay = attach.call(this, options)
  }
</script>`

let browser
before(async () => {
  browser = await chromium.launch({headless:true, args:[
    "--disable-background-networking", "--proxy-server=http://127.0.0.1:9"
  ]})
})
after(async () => browser?.close())

async function setup(t, url = origin) {
  const source = readFileSync(script, "utf8")
  const page = await browser.newPage({serviceWorkers:"block"})
  page.setDefaultTimeout(2000)
  const errors = []
  page.on("pageerror", e => errors.push(e.message))
  t.after(async () => { await page.close(); assert.deepEqual(errors, []) })
  await page.route("**/*", route => {
    if (route.request().url() === url + "/") return route.fulfill({contentType:"text/html", body:fixture})
    errors.push("unexpected request")
    return route.abort()
  })
  await page.clock.install({time:new Date(2026, 0, 1)})
  await page.clock.pauseAt(new Date(2026, 0, 1, 0, 0, 5))
  await page.goto(url)
  const run = (options = {}) => page.evaluate(`(${source})(${JSON.stringify({op:"poll", origin:url, ...options})})`)
  const install = () => run({origin:null})
  const type = text => page.keyboard.type(text)
  const press = key => page.keyboard.press(key)
  const settle = async () => { await page.clock.runFor(250); return run() }
  async function offer(suffix = " world") {
    const {candidate} = await settle()
    assert.ok(candidate?.token)
    const {token} = candidate
    assert.deepEqual(await run({op:"show", token, suffix}), {origin:url, outcome:{token, status:"shown"}})
    return token
  }
  return {page, run, install, type, press, settle, offer}
}

test("only an installed, origin-pinned, settled manual edit yields a single candidate", async t => {
  const {page, run, install, type, settle} = await setup(t)
  await page.focus("#reply")
  await type("He")
  assert.deepEqual(await install(), {origin})
  assert.deepEqual(await settle(), {origin})
  await page.evaluate(() => {
    reply.dispatchEvent(new InputEvent("input", {bubbles:true, data:"e", inputType:"insertText"}))
  })
  assert.deepEqual(await settle(), {origin})
  await page.evaluate(() => document.execCommand("insertText", false, "y"))
  assert.deepEqual(await settle(), {origin})
  await page.keyboard.press("Backspace")
  await type("l")
  await page.clock.runFor(200)
  await type("lo")
  await page.clock.runFor(249)
  assert.deepEqual(await run(), {origin})
  await page.clock.runFor(1)
  assert.equal(await run({origin:origin+"0"}), null)
  assert.deepEqual(await install(), {origin})
  const {candidate} = await run()
  assert.ok(candidate?.token)
  assert.deepEqual(candidate, {token:candidate.token, label:"Reply", prefix:"Hello"})
  assert.deepEqual(await settle(), {origin})
  assert.equal(await run({op:"show", token:candidate.token, suffix:" world", origin:null}), null)
})

test("the measured ghost has a 6px pointer gap, Tab accepts once and never submits", async t => {
  const {page, run, install, type, press, offer, settle} = await setup(t)
  await install()
  await page.focus("#reply")
  await type("Hello")
  const token = await offer(" café")
  const visual = await page.evaluate(() => {
    const suffix = overlay.querySelector("[data-suffix]")
    const pointer = overlay.querySelector("svg path").getBoundingClientRect()
    return {
      label:overlay.querySelector("kbd").textContent,
      size:getComputedStyle(suffix).fontSize,
      text:suffix.textContent,
      gap:pointer.left - suffix.getBoundingClientRect().right,
      passive:getComputedStyle(overlay.host).pointerEvents
    }
  })
  assert.ok(Math.abs(visual.gap - 6) < 0.1)
  assert.deepEqual({...visual, gap:6}, {label:"⇥ Tab", size:"18px", text:" café", gap:6, passive:"none"})
  await page.evaluate(() => reply.dispatchEvent(new KeyboardEvent("keydown", {key:"Tab", bubbles:true})))
  assert.equal(await page.inputValue("#reply"), "Hello")
  await press("Tab")
  assert.deepEqual(await page.evaluate(() => [reply.value, reply.selectionEnd, submits, overlay.host.isConnected]),
    ["Hello café", 10, 0, false])
  await press("Tab")
  assert.equal(await page.evaluate(() => document.activeElement.id), "notes")
  assert.deepEqual(await run(), {origin, outcome:{token, status:"verified"}})
  assert.deepEqual(await settle(), {origin})
  assert.equal((await run({op:"show", token, suffix:"!"})).outcome.status, "stale")
})

test("Escape dismisses without changes, modified Tab and navigation pass through", async t => {
  const {page, run, install, type, press, offer} = await setup(t)
  await install()
  await page.focus("#notes")
  await type("Hello")
  const token = await offer()
  await press("Escape")
  await page.focus("#reply")
  assert.deepEqual(await run(), {origin, outcome:{token, status:"dismissed"}})
  await page.focus("#notes")
  await press("End")
  await type("!")
  await offer()
  await press("Shift+Tab")
  assert.equal(await page.evaluate(() => document.activeElement.id), "reply")
  assert.equal(await page.inputValue("#notes"), "Hello!")
  await type("Hello")
  await offer()
  await press("ArrowLeft")
  assert.equal(await page.evaluate(() => reply.selectionStart), 4)
  assert.equal((await run()).outcome.status, "stale")
})

test("wrapped textarea and rich text preserve prefix, formatting and one native input", async t => {
  const {page, run, install, type, press, offer} = await setup(t)
  await install()
  await page.focus("#notes")
  const text = "The picnic is on Saturday by the quiet waterfall in the"
  await type(text)
  await offer(" hills")
  await press("Tab")
  assert.equal(await page.inputValue("#notes"), text+" hills")
  assert.equal((await run()).outcome.status, "verified")
  await page.focus("#draft")
  await press("End")
  await type(" and")
  await offer(" welcome")
  await page.evaluate(() => {
    window.edits = 0
    draft.oninput = () => edits++
  })
  await press("Tab")
  assert.deepEqual(await page.evaluate(() => [draft.querySelector("strong").textContent, edits, submits]),
    ["Hello and welcome", 1, 0])
  assert.equal((await run()).outcome.status, "verified")
})

test("pending and visible completions are bound to the exact field, page, caret and text", async t => {
  const {page, run, install, type, press, offer, settle} = await setup(t)
  await install()
  await page.focus("#reply")
  await type("Hello")
  const {candidate} = await settle()
  await page.evaluate(() => { reply.value = "Other" })
  assert.equal((await run({op:"show", token:candidate.token, suffix:" world"})).outcome.status, "stale")
  for (const change of [
    () => reply.setSelectionRange(1, 1),
    () => { reply.value = "Other" },
    () => { reply.style.marginLeft = "30px" },
    () => { overlay.querySelector("[data-suffix]").style.visibility = "hidden" },
    () => { reply.setAttribute("aria-label", "Other") },
    () => history.pushState({}, "", "/different"),
    () => { reply.replaceWith(reply.cloneNode(true)); reply.focus() },
  ]) {
    await page.evaluate(() => { reply.value = ""; reply.focus() })
    await type("Hello")
    await offer()
    await page.evaluate(change)
    await press("Tab")
    assert.equal((await run()).outcome.status, "stale")
    assert.ok(!(await page.inputValue("#reply")).includes("world"))
  }
})

test("private, masked, non-text and composing fields never leave the page", async t => {
  const {page, install, type, settle} = await setup(t)
  await install()
  for (const attrs of [
    {type:"password"}, {type:"email"}, {name:"apiKey"}, {autocomplete:"one-time-code"},
    {"aria-label":"Secret"}, {placeholder:"Enter your PIN"}, {"aria-describedby":"details"},
    {style:"-webkit-text-security:disc"}, {"data-private":""},
  ]) {
    await page.evaluate(attrs => {
      const field = document.createElement("input")
      for (const [name,value] of Object.entries(attrs)) field.setAttribute(name,value)
      reply.replaceWith(field)
      field.id = "reply"
      field.focus()
    }, attrs)
    await type("Hello")
    assert.deepEqual(await settle(), {origin}, JSON.stringify(attrs))
  }
  await page.focus("#notes")
  await type("example@fictional.test")
  assert.deepEqual(await settle(), {origin})
  await page.evaluate(() => {
    const label = document.createElement("label")
    label.htmlFor = "notes"
    label.textContent = "Security code"
    notes.before(label)
    notes.value = ""
  })
  await type("Hello")
  assert.deepEqual(await settle(), {origin})
  await page.evaluate(() => notes.labels[0].remove())
  await page.fill("#notes", "")
  const cdp = await page.context().newCDPSession(page)
  await cdp.send("Input.imeSetComposition", {text:"Hallo", selectionStart:5, selectionEnd:5})
  assert.deepEqual(await settle(), {origin})
})

test("unrenderable suffixes stay hidden and page corrections fail readback", async t => {
  const {page, run, install, type, press, offer, settle} = await setup(t)
  await install()
  await page.focus("#reply")
  for (const suffix of ["\nsubmit", "  ", "W".repeat(90), " sk-fictional", " line\u2028break", " extra "]) {
    await type("Hi")
    const {candidate} = await settle()
    assert.equal((await run({op:"show", suffix, token:candidate.token})).outcome.status, "hidden")
  }
  await type("Hi")
  await offer()
  await page.evaluate(() => { reply.oninput = () => { reply.value = "Host correction" } })
  await press("Tab")
  assert.equal((await run()).outcome.status, "failed")
  assert.equal(await page.inputValue("#reply"), "Host correction")
  await page.evaluate(() => { reply.oninput = null })
  await type("!")
  await offer()
  await page.evaluate(() => {
    reply.oninput = () => queueMicrotask(() => { reply.value = "Deferred correction" })
  })
  await press("Tab")
  assert.equal((await run()).outcome.status, "failed")
  assert.equal(await page.inputValue("#reply"), "Deferred correction")
})

test("pointer movement and an expired generation leave ordinary Tab alone", async t => {
  const {page, run, install, type, press, offer, settle} = await setup(t)
  await install()
  await page.focus("#reply")
  await type("Hello")
  await offer()
  await page.mouse.move(150, 100)
  await press("Tab")
  assert.equal((await run()).outcome.status, "stale")
  assert.equal(await page.inputValue("#reply"), "Hello")
  assert.equal(await page.evaluate(() => document.activeElement.id), "notes")
  await type("Hi")
  const {candidate} = await settle()
  await page.clock.runFor(6000)
  await run()
  await page.clock.runFor(5000)
  assert.equal((await run({op:"show", token:candidate.token, suffix:" there"})).outcome.status, "stale")
})

test("clear and lease expiry remove the hint and listeners", async t => {
  const {page, run, install, type, press, offer, settle} = await setup(t)
  for (const clear of [true, false]) {
    await install()
    await page.focus("#reply")
    await type("Hi")
    await offer()
    if (clear) assert.deepEqual(await run({op:"clear"}), {origin})
    else await page.clock.runFor(10500)
    assert.equal(await page.evaluate(() => overlay.host.isConnected), false)
    await press("Tab")
    assert.equal(await page.evaluate(() => document.activeElement.id), "notes")
    await type("Hello")
    assert.deepEqual(await settle(), {origin})
  }
})

test("an insecure non-loopback origin cannot install", async t => {
  const {install} = await setup(t, "http://fictional.invalid")
  assert.equal(await install(), null)
})

test("scaled fields and markup outside the visible editing area stay quiet", async t => {
  const {page, install, type, settle} = await setup(t)
  await install()
  await page.evaluate(() => { reply.form.style.transform = "scale(.8)" })
  await page.focus("#reply")
  await type("Hello")
  assert.deepEqual(await settle(), {origin})
  await page.evaluate(() => {
    reply.form.style.transform = ""
    const dialog = document.createElement("dialog")
    document.body.append(dialog)
    dialog.append(reply)
    dialog.showModal()
  })
  await type(" there")
  assert.deepEqual(await settle(), {origin})
})

test("rich text that the browser would normalize is left untouched", async t => {
  const {page, install, type, press, run, settle} = await setup(t)
  await install()
  await page.focus("#draft")
  await press("End")
  await type(" there ")
  assert.equal(await page.evaluate(() => draft.textContent), "Hello there\u00a0")
  assert.deepEqual(await settle(), {origin})
  await type("friend")
  const {candidate} = await settle()
  assert.equal((await run({op:"show", token:candidate.token, suffix:"  again"})).outcome.status, "hidden")
  assert.equal(await page.evaluate(() => draft.textContent), "Hello there friend")
})

test("the inline limit counts UTF-16 units and words without trimming an intentional space", async t => {
  const {page, install, type, run, settle, offer, press} = await setup(t)
  await install()
  await page.focus("#reply")
  for (const suffix of ["a".repeat(33), "🙂".repeat(17), " one two a b c d e f g", "  duplicate"]) {
    await type("Hi")
    const {candidate} = await settle()
    assert.equal((await run({op:"show", token:candidate.token, suffix})).outcome.status, "hidden")
  }
  await type("Hi ")
  const {candidate} = await settle()
  assert.equal((await run({op:"show", token:candidate.token, suffix:" there"})).outcome.status, "hidden")
  await type("friend")
  const suffix = " " + "x".repeat(31)
  await offer(suffix)
  await press("Tab")
  assert.equal(await page.inputValue("#reply"), "HiHiHiHiHi friend" + suffix)
  assert.equal((await run()).outcome.status, "verified")
})
