import { Cords, calm } from "./cord.ts"
import { newKey, numbers, safety } from "./safety.ts"
import { bytes, put, sewAll, sewPatch } from "./sew.ts"
import { Linen, rgb, sampler } from "./stitch.ts"

const get = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T
const one = <T extends HTMLElement = HTMLElement>(within: ParentNode, what: string) => within.querySelector<T>(what)!
const cordsIn = (box: HTMLElement) => new Cords(box, one<HTMLCanvasElement>(box, ".cords"))
const chidi = bytes(get("hero-them").dataset.key!)
const night = matchMedia("(prefers-color-scheme: dark)")

function whenNear(element: Element, start: () => void) {
  const seen = new IntersectionObserver(([entry]) => {
    if (!entry!.isIntersecting) return
    seen.disconnect()
    start()
  }, { rootMargin: "300px" })
  seen.observe(element)
}

function hero() {
  const box = get("hero")
  const cords = cordsIn(box)
  const [you, them] = [get("hero-you"), get("hero-them")]
  const hang = () => {
    const slack = innerWidth > 700 ? you.clientWidth * 0.44 : 26
    cords.show("string", { from: you, to: them, slack, thick: innerWidth > 700 ? 6 : 4 })
  }
  hang()
  addEventListener("resize", hang)
  setTimeout(() => cords.pluck("string", 420), 900)
  let mine = true
  setInterval(() => {
    if (document.hidden) return
    cords.pulse("string", mine)
    mine = !mine
  }, 4200)
}

function demo() {
  const box = get("demo")
  const cords = cordsIn(box)
  const [mine, theirs] = [get("mine"), get("theirs")]
  const [cut, ring, sendFile] = [get<HTMLButtonElement>("cut"), get("ring"), get<HTMLButtonElement>("send-file")]
  const answers = [
    "That came straight from your window.",
    "Nobody else has read this, you know.",
    "Try cutting the string while a file is on its way.",
    "I only know a few sentences, sorry.",
  ]
  const whole = { bytes: 1240, seconds: 9 }
  let connected = true
  let called: number | null = null
  let file: { done: number; rows: HTMLElement[] } | null = null
  let waiting: { text: string; own: boolean; row: HTMLElement }[] = []
  let answered = 0

  const hang = () => {
    const beads = file && connected ? [{ at: file.done, mine: true }] : []
    cords.show("string", { from: mine, to: theirs, whole: connected, beads })
  }
  const add = (window: HTMLElement, text: string, kind = "") => {
    const lines = one(window, ".lines")
    const row = document.createElement("li")
    row.textContent = text
    row.className = kind
    lines.append(row)
    lines.scrollTop = lines.scrollHeight
    return row
  }
  const state = () => {
    box.classList.toggle("is-cut", !connected)
    const passed = called === null ? 0 : Math.floor((performance.now() - called) / 1000)
    const time = `${Math.floor(passed / 60)}:${String(passed % 60).padStart(2, "0")}`
    const calling = connected ? `In a call, ${time}` : "The call waits for the string"
    const text = called === null ? (connected ? "Connected" : "The string is cut") : calling
    for (const line of box.querySelectorAll(".state")) if (line.textContent !== text) line.textContent = text
  }
  const deliver = (text: string, own: boolean, row: HTMLElement) => {
    cords.pulse("string", own)
    setTimeout(() => {
      row.classList.remove("waits")
      row.querySelector("small")?.remove()
      add(own ? theirs : mine, text)
      if (own) setTimeout(() => say(answers[answered++ % answers.length]!, false), 1100)
    }, calm.matches ? 0 : 700)
  }
  const say = (text: string, own: boolean) => {
    const row = add(own ? mine : theirs, text, "own")
    if (connected) return deliver(text, own, row)
    row.classList.add("waits")
    row.append(Object.assign(document.createElement("small"), { textContent: "Waits here until the string is whole" }))
    row.parentElement!.scrollTop = row.parentElement!.scrollHeight
    waiting.push({ text, own, row })
  }
  const showFile = () => {
    if (!file) return
    const { done, rows } = file
    const words = (["Sending", "Arriving"] as const).map((doing) => {
      if (done >= 1) return doing === "Sending" ? "Sent, 1.2 GB" : "Saved, 1.2 GB"
      const passed = `${Math.round(done * whole.bytes)} MB of 1.2 GB`
      return connected ? `${doing}, ${passed}` : `Waiting at ${passed}`
    })
    rows.forEach((row, n) => {
      one(row, "small").textContent = words[n]!
      one(row, ".sewing i").style.setProperty("--done", String(done))
    })
  }
  const startFile = () => {
    const rows = [mine, theirs].map((window, n) => {
      const row = add(window, "Summer at the lake.mp4", n ? "file" : "own file")
      const sewing = document.createElement("span")
      sewing.className = "sewing"
      sewing.append(document.createElement("i"))
      row.append(sewing, document.createElement("small"))
      return row
    })
    for (const row of rows) row.parentElement!.scrollTop = row.parentElement!.scrollHeight
    file = { done: 0, rows }
    sendFile.disabled = true
    hang()
    showFile()
  }

  let last = performance.now()
  setInterval(() => {
    const now = performance.now()
    const passed = Math.min((now - last) / 1000, 0.5)
    last = now
    if (called !== null) state()
    if (called !== null && connected) cords.hum("string", 0.1 + 0.12 * Math.abs(Math.sin(now / 310) * Math.sin(now / 97)))
    if (!file || !connected) return
    file.done = Math.min(1, file.done + passed / whole.seconds)
    showFile()
    if (file.done >= 1) {
      file = null
      sendFile.disabled = false
    }
    hang()
  }, 80)

  one(mine, "form").addEventListener("submit", (event) => {
    event.preventDefault()
    const field = get<HTMLInputElement>("words")
    const text = field.value.trim()
    field.value = ""
    if (text) say(text, true)
  })
  sendFile.addEventListener("click", startFile)
  ring.addEventListener("click", () => {
    called = called === null ? performance.now() : null
    ring.setAttribute("aria-pressed", String(called !== null))
    one(ring, "span").textContent = called === null ? "Call" : "Hang up"
    state()
  })
  cut.addEventListener("click", () => {
    connected = !connected
    one(cut, "span").textContent = connected ? "Cut the string" : "Tie it again"
    hang()
    if (connected) cords.pluck("string", 420)
    state()
    showFile()
    if (!connected) return
    waiting.forEach(({ text, own, row }, n) => setTimeout(() => deliver(text, own, row), 500 + n * 350))
    waiting = []
  })

  add(mine, "Is the road up to the lake open again?", "own")
  add(theirs, "Is the road up to the lake open again?")
  add(theirs, "It is. I have the pictures.", "own")
  add(mine, "It is. I have the pictures.")
  hang()
}

function route() {
  const box = get("route")
  const cords = cordsIn(box)
  const icon = (id: string) => one(get(id), "i")
  const [you, them, relay, desk] = [get("route-you"), get("route-them"), icon("stop-relay"), icon("stop-desk")]
  const [mine, theirs] = [icon("router-you"), icon("router-them")]
  const ways: Record<string, HTMLElement[]> = {
    near: [you, them],
    direct: [you, mine, theirs, them],
    relay: [you, mine, relay, theirs, them],
  }
  const lay = (way: string) => {
    const stops = ways[way]!
    for (let n = 0; n < 4; n++) {
      const [from, to] = [stops[n], stops[n + 1]]
      cords.show(`leg ${n}`, null)
      if (from && to) cords.show(`leg ${n}`, { from, to, slack: way === "near" ? 0 : 10 })
    }
    cords.show("ask", way === "near" ? null : { from: mine, to: desk, faint: true, slack: 0 })
    cords.show("tell", way === "near" ? null : { from: theirs, to: desk, faint: true, slack: 0 })
    cords.show("knock", way === "direct" ? { from: mine, to: relay, faint: true, slack: 0 } : null)
    cords.show("knocks", way === "direct" ? { from: theirs, to: relay, faint: true, slack: 0 } : null)
    for (const stop of box.querySelectorAll(".stop")) {
      const used = stops.some((element) => stop.contains(element))
      stop.classList.toggle("off", !used && (way === "near" || !stop.matches(".relay, .desk")))
    }
    for (const text of get("route-words").children) {
      ;(text as HTMLElement).hidden = (text as HTMLElement).dataset.way !== way
    }
  }
  get("ways").addEventListener("change", (event) => lay((event.target as HTMLInputElement).value))
  setInterval(() => {
    if (document.hidden) return
    for (let n = 0; n < 4; n++) setTimeout(() => cords.pulse(`leg ${n}`, true), n * 420)
  }, 3600)
  lay(one<HTMLInputElement>(get("ways"), "input:checked").value)
}

function voice() {
  const LOUD = [
    0, 1, 3, 5, 6, 5, 4, 5, 6, 4, 2, 1, 0, 0, 2, 4, 5, 4, 3, 4, 5, 6, 6, 5, 3, 2, 1, 0, 1, 3, 4, 3, 2, 3, 5, 6, 5, 4, 2,
    1, 0, 0, 1, 2, 4, 5, 4, 3, 1, 0,
  ]
  const LUCK = LOUD.map((_, n) => (n * 0.6180339887 * 7 + ((n * n) % 11) / 23) % 1)
  const [canvas, loss] = [get<HTMLCanvasElement>("wave"), get<HTMLInputElement>("loss")]
  const draw = () => {
    const share = Number(loss.value) / 100
    const lost = LUCK.map((luck) => luck < share)
    const fate = lost.map((gone, n) => (gone ? (lost[n + 1] ? "guessed" : "mended") : "arrived"))
    const cell = (canvas.clientWidth * Math.min(devicePixelRatio, 2)) / LOUD.length
    const linen = new Linen(Math.round(cell * LOUD.length), Math.round(cell * 13))
    fate.forEach((fate, n) => {
      const tall = fate === "guessed" ? Math.floor(LOUD[n]! / 2) : LOUD[n]!
      for (let row = 6 - tall; row <= 6 + tall; row++) {
        const [left, top] = [n * cell, row * cell]
        if (fate === "arrived") linen.cross(left, top, cell, 0.25, rgb(0xfff1be))
        else if (fate === "mended") {
          linen.thread([left + cell * 0.15, top + cell * 0.88], [left + cell * 0.85, top + cell * 0.12], cell * 0.2, rgb(0xf4c531))
        } else linen.thread([left + cell * 0.2, top + cell / 2], [left + cell * 0.8, top + cell / 2], cell * 0.18, rgb(0xff5a50))
      }
    })
    put(canvas, linen)
    get("loss-share").textContent = `${loss.value} %`
    for (const kind of ["arrived", "mended", "guessed"]) {
      get(`count-${kind}`).textContent = String(fate.filter((fate) => fate === kind).length)
    }
  }
  loss.addEventListener("input", draw)
  let width = 0
  new ResizeObserver(() => {
    if (canvas.clientWidth === width) return
    width = canvas.clientWidth
    draw()
  }).observe(canvas)
}

async function proof(you: Uint8Array) {
  const box = get("proof")
  const button = get<HTMLButtonElement>("mallory")
  const [left, right] = [await newKey(), await newKey()]
  const honest = await safety(you, chidi)
  const between = [await safety(you, left), await safety(right, chidi)]
  let tricked = false
  const show = () => {
    const colors = night.matches ? [0, 0xf2483f, 0xffe59a, 0x7fb4f5] : [0, 0xd42a2e, 0x1d3f94, 0x1e6b4c]
    box.querySelectorAll("figure").forEach((figure, n) => {
      const code = tricked ? between[n]! : honest
      const canvas = one<HTMLCanvasElement>(figure, "canvas")
      put(canvas, sampler(code, Math.round(canvas.clientWidth * Math.min(devicePixelRatio, 2)), colors))
      one(figure, ".digits").replaceChildren(
        ...numbers(code).map((part) => Object.assign(document.createElement("span"), { textContent: part })),
      )
    })
    box.classList.toggle("is-between", tricked)
    button.textContent = tricked ? "Send them away" : "Put somebody in the middle"
    one(box, ".verdict").textContent = tricked
      ? "They differ. Somebody answers both of you with keys of their own."
      : "The same on both sides. Nobody is between you."
  }
  button.addEventListener("click", () => {
    tricked = !tricked
    show()
  })
  night.addEventListener("change", show)
  addEventListener("resize", show)
  show()
}

function trail() {
  const main = get("main")
  const [yarn, needle] = [main.querySelector<SVGPathElement>(".trail-yarn")!, main.querySelector<SVGGElement>(".trail-needle")!]
  const [on, off] = [20, 13]
  let marks: { y: number; length: number }[] = []
  let shown = 0
  let frame = 0

  const lay = () => {
    const box = main.getBoundingClientRect()
    const top = (id: string) => get(id).closest("section")!.getBoundingClientRect().top - box.top
    const gutter = Math.max((box.width - 1160) / 4, 24)
    const [left, right] = [gutter, box.width - gutter]
    const lid = one(main, ".lid").getBoundingClientRect()
    const end = { x: lid.left - box.left + lid.width / 2, y: lid.top - box.top + 12 }
    const stops = [
      { x: right, y: top("try") - 60 },
      { x: right, y: top("between") - 40 },
      { x: left, y: top("send") - 20 },
      { x: left, y: top("call") - 90 },
      { x: right, y: top("call") + 60 },
      { x: right, y: top("second") },
      { x: left, y: top("who") },
      { x: left, y: top("knows") - 70 },
      { x: right, y: top("knows") + 50 },
      { x: right, y: top("inside") - 40 },
      end,
    ]
    const path = stops.slice(1).reduce((path, stop, n) => {
      const before = stops[n]!
      const middle = (before.y + stop.y) / 2
      return `${path}C${before.x} ${middle} ${stop.x} ${middle} ${stop.x} ${stop.y}`
    }, `M${stops[0]!.x} ${stops[0]!.y}`)
    yarn.setAttribute("d", path)
    const whole = yarn.getTotalLength()
    marks = Array.from({ length: Math.ceil(whole / 24) + 1 }, (_, n) => {
      const length = Math.min(n * 24, whole)
      return { length, y: yarn.getPointAtLength(length).y }
    })
    wake()
  }
  const sew = () => {
    frame = 0
    const target = scrollY + innerHeight * 0.66 - main.offsetTop
    const wanted = Math.max(marks.findLast(({ y }) => y <= target)?.length ?? 0, shown)
    shown = calm.matches ? marks.at(-1)!.length : shown + (wanted - shown) * 0.14
    const stitches = Math.floor(shown / (on + off))
    const rest = Math.min(shown - stitches * (on + off), on)
    yarn.setAttribute("stroke-dasharray", `${`${on} ${off} `.repeat(stitches)}${rest} 99999`)
    const [here, before] = [yarn.getPointAtLength(shown), yarn.getPointAtLength(Math.max(shown - 6, 0))]
    const turn = (Math.atan2(here.y - before.y, here.x - before.x) * 180) / Math.PI
    needle.setAttribute("transform", `translate(${here.x} ${here.y}) rotate(${shown > 6 ? turn : 90})`)
    if (!calm.matches && Math.abs(wanted - shown) > 1) wake()
  }
  const wake = () => {
    if (!frame && marks.length && innerWidth >= 1320) frame = requestAnimationFrame(sew)
  }
  new ResizeObserver(lay).observe(main)
  addEventListener("scroll", wake, { passive: true })
}

sewAll()
hero()
demo()
route()
voice()
trail()
const you = await newKey()
for (const id of ["hero-you", "demo-you", "route-you"]) sewPatch(get<HTMLCanvasElement>(id), you)
whenNear(get("proof"), () => proof(you))
