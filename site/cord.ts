export interface Bead {
  at: number
  mine: boolean
  draw?: (pen: CanvasRenderingContext2D, x: number, y: number) => void
}

export interface Line {
  from: HTMLElement
  to: HTMLElement
  slack?: number
  thick?: number
  whole?: boolean
  faint?: boolean
  beads?: Bead[]
}

interface Place {
  x: number
  y: number
}

const MODES = 5
const STEPS = 48
const PULSE = 0.75

export const calm = matchMedia("(prefers-reduced-motion: reduce)")
const night = matchMedia("(prefers-color-scheme: dark)")

class Strand {
  modes = Array.from({ length: MODES }, () => ({ position: 0, velocity: 0 }))
  pulses: { since: number; mine: boolean }[] = []
  shown: number[] = []
  grown = 0
  hum = 0
  shape: Place[] = []

  constructor(public line: Line) {}

  pluck(strength: number, at = 0.3) {
    this.modes.forEach((mode, n) => (mode.velocity += (strength * Math.sin(at * (n + 1) * Math.PI)) / (n + 1)))
  }

  step(passed: number, now: number) {
    this.modes.forEach((mode, n) => {
      const pitch = 9 * (n + 1)
      if (this.hum > 0.01) mode.velocity += (Math.sin(now * (17 + 7 * n)) * this.hum * 5200 * passed) / (n + 1)
      mode.velocity += (-pitch * pitch * mode.position - (2.6 + 1.4 * n) * mode.velocity) * passed
      mode.position += mode.velocity * passed
    })
    this.grown += (1 - this.grown) * (1 - Math.exp(-passed * 5))
    this.hum *= Math.exp(-passed * 9)
    const beads = this.line.beads ?? []
    this.shown = beads.map((bead, n) => {
      const shown = this.shown[n] ?? bead.at
      return shown + (bead.at - shown) * (1 - Math.exp(-passed * 8))
    })
    this.pulses = this.pulses.filter(({ since }) => now - since < PULSE)
    const late = beads.some((bead, n) => Math.abs(bead.at - this.shown[n]!) > 0.001)
    const swings = this.modes.some((mode) => Math.abs(mode.position) > 0.1 || Math.abs(mode.velocity) > 1)
    return late || swings || this.pulses.length > 0 || this.hum > 0.01 || this.grown < 0.999
  }

  away(x: number, now: number) {
    const waves = this.modes.reduce((sum, mode, n) => sum + mode.position * Math.sin((n + 1) * Math.PI * x), 0)
    const bumps = this.pulses.reduce((sum, { since, mine }) => {
      const passed = (now - since) / PULSE
      const along = mine ? passed : 1 - passed
      return sum - 20 * Math.exp(-(((x - along) / 0.045) ** 2)) * Math.sqrt(Math.max(Math.sin(x * Math.PI), 0))
    }, 0)
    return waves + bumps
  }
}

export class Cords {
  private readonly pen: CanvasRenderingContext2D
  private readonly strands = new Map<string, Strand>()
  private frame = 0
  private stepped = 0
  private seen = true
  private last: Place | null = null

  constructor(private readonly box: HTMLElement, private readonly canvas: HTMLCanvasElement) {
    this.pen = canvas.getContext("2d")!
    new ResizeObserver(() => this.wake()).observe(box)
    new IntersectionObserver(([entry]) => {
      this.seen = entry!.isIntersecting
      this.wake()
    }).observe(box)
    for (const media of [calm, night]) media.addEventListener("change", () => this.wake())
    box.addEventListener("pointermove", (event) => this.touch(event))
    box.addEventListener("pointerleave", () => (this.last = null))
  }

  show(name: string, line: Line | null) {
    const strand = this.strands.get(name)
    if (!line) this.strands.delete(name)
    else if (strand) strand.line = line
    else this.strands.set(name, new Strand(line))
    this.wake()
  }

  pulse(name: string, mine: boolean) {
    const strand = this.strands.get(name)
    if (!strand || calm.matches) return
    strand.pulses.push({ since: performance.now() / 1000, mine })
    strand.pluck(mine ? -90 : 90)
    this.wake()
  }

  pluck(name: string, strength: number) {
    this.strands.get(name)?.pluck(strength)
    this.wake()
  }

  hum(name: string, level: number) {
    const strand = this.strands.get(name)
    if (!strand || calm.matches) return
    strand.hum = level
    this.wake()
  }

  private touch(event: PointerEvent) {
    const box = this.canvas.getBoundingClientRect()
    const here = { x: event.clientX - box.left, y: event.clientY - box.top }
    const before = this.last
    this.last = here
    if (!before || calm.matches) return
    for (const strand of this.strands.values()) {
      if (strand.line.faint) continue
      const at = strand.shape.findIndex((place, n) => {
        const next = strand.shape[n + 1]
        return next !== undefined && crossing(before, here, place, next)
      })
      if (at < 0) continue
      const speed = Math.max(-1, Math.min(1, (here.y - before.y) / 24)) || 0.4
      strand.pluck(speed * 460, (at + 0.5) / STEPS)
      this.wake()
    }
  }

  private wake() {
    if (this.seen && !this.frame) this.frame = requestAnimationFrame((now) => this.draw(now / 1000))
  }

  private draw(now: number) {
    this.frame = 0
    const { width, height } = this.canvas.getBoundingClientRect()
    const scale = Math.min(devicePixelRatio, 2)
    const [across, down] = [Math.round(width * scale), Math.round(height * scale)]
    if (this.canvas.width !== across || this.canvas.height !== down) {
      this.canvas.width = across
      this.canvas.height = down
    }
    this.pen.setTransform(scale, 0, 0, scale, 0, 0)
    this.pen.clearRect(0, 0, width, height)
    const passed = Math.min(now - this.stepped, 0.05)
    this.stepped = now
    let moving = false
    for (const strand of this.strands.values()) {
      for (let part = 0; part < 4; part++) moving = strand.step(passed / 4, now) || moving
      this.lay(strand, now)
    }
    if (moving && !calm.matches) this.wake()
  }

  private lay(strand: Strand, now: number) {
    const { line } = strand
    const colors = getComputedStyle(this.box)
    const [thread, fibre] = [colors.getPropertyValue("--cord"), colors.getPropertyValue("--fibre")]
    const [from, to] = this.ends(line.from, line.to)
    const span = { x: to.x - from.x, y: to.y - from.y }
    const length = Math.max(Math.hypot(span.x, span.y), 1)
    const slack = line.slack ?? Math.max(8, Math.min(38, length * 0.17))
    const steep = Math.abs(span.y) > Math.abs(span.x) * 2
    const reach = calm.matches || line.whole === false ? 1 : Math.max(strand.grown, 0.05)
    strand.shape = Array.from({ length: STEPS + 1 }, (_, step) => {
      const x = step / STEPS
      const away = calm.matches ? 0 : strand.away(x, now)
      const sag = slack * 4 * x * (1 - x)
      return {
        x: from.x + span.x * x * reach - (span.y / length) * away + (steep ? sag : 0),
        y: from.y + span.y * x * reach + (span.x / length) * away + (steep ? 0 : sag),
      }
    })
    if (line.faint) return this.stroke(strand.shape, 1.5, colors.getPropertyValue("--faint"), [2, 6])
    const cut = STEPS / 2
    const thick = line.thick ?? 3.5
    const parts = line.whole === false ? this.ragged(strand.shape, cut) : [strand.shape]
    for (const part of parts) {
      this.stroke(part, thick, thread)
      this.stroke(part, thick * 0.36, fibre, [thick * 0.86, thick * 1.15])
    }
    for (const end of [strand.shape[0]!, strand.shape[STEPS]!]) this.dot(end, thick * 1.4, thread)
    line.beads?.forEach((bead, n) => {
      const shown = strand.shown[n] ?? bead.at
      const step = Math.round((bead.mine ? shown : 1 - shown) * STEPS)
      const place = strand.shape[Math.max(0, Math.min(STEPS, step))]!
      if (bead.draw) return bead.draw(this.pen, place.x, place.y)
      this.stroke(bead.mine ? strand.shape.slice(0, step + 1) : strand.shape.slice(step), 7, thread)
      this.button(place, colors.getPropertyValue("--bead"))
    })
  }

  private ragged(shape: Place[], cut: number) {
    const hang = (part: Place[]) =>
      part.map((place, n) => ({ x: place.x, y: place.y + 46 * (n / part.length) ** 2 }))
    return [hang(shape.slice(0, cut - 5)), hang(shape.slice(cut + 6).reverse())]
  }

  private ends(one: HTMLElement, other: HTMLElement): [Place, Place] {
    const box = this.canvas.getBoundingClientRect()
    const [a, b] = [one.getBoundingClientRect(), other.getBoundingClientRect()]
    const middle = (rect: DOMRect) => ({
      x: rect.left - box.left + rect.width / 2,
      y: rect.top - box.top + rect.height / 2,
    })
    const [from, to] = [middle(a), middle(b)]
    const length = Math.max(Math.hypot(to.x - from.x, to.y - from.y), 1)
    const [x, y] = [(to.x - from.x) / length, (to.y - from.y) / length]
    const edge = (element: HTMLElement, rect: DOMRect) => {
      if (element.dataset.round !== undefined) return rect.width * 0.48
      return Math.min(rect.width / 2 / Math.abs(x || 1e-6), rect.height / 2 / Math.abs(y || 1e-6))
    }
    const [near, far] = [edge(one, a), edge(other, b)]
    return [
      { x: from.x + x * near, y: from.y + y * near },
      { x: to.x - x * far, y: to.y - y * far },
    ]
  }

  private stroke(shape: Place[], thick: number, color: string, dash: number[] = []) {
    const [first, last] = [shape[0], shape[shape.length - 1]]
    if (!first || !last || shape.length < 2) return
    this.pen.beginPath()
    this.pen.moveTo(first.x, first.y)
    for (let n = 1; n < shape.length; n++) {
      const [before, here] = [shape[n - 1]!, shape[n]!]
      this.pen.quadraticCurveTo(before.x, before.y, (before.x + here.x) / 2, (before.y + here.y) / 2)
    }
    this.pen.lineTo(last.x, last.y)
    this.pen.setLineDash(dash)
    this.pen.lineWidth = thick
    this.pen.lineCap = dash.length ? "butt" : "round"
    this.pen.strokeStyle = color
    this.pen.stroke()
    this.pen.setLineDash([])
  }

  private dot(at: Place, radius: number, color: string) {
    this.pen.beginPath()
    this.pen.arc(at.x, at.y, radius, 0, Math.PI * 2)
    this.pen.fillStyle = color
    this.pen.fill()
  }

  private button(at: Place, color: string) {
    this.dot({ x: at.x, y: at.y + 1.5 }, 13, "rgb(20 10 40 / 0.3)")
    this.dot(at, 13, color)
    this.dot(at, 10, "rgb(0 0 0 / 0.16)")
    this.dot(at, 9, color)
    for (const [x, y] of [[-3, -3], [3, -3], [-3, 3], [3, 3]] as const) {
      this.dot({ x: at.x + x, y: at.y + y }, 1.7, "rgb(20 10 40 / 0.65)")
    }
  }
}

function crossing(a: Place, b: Place, c: Place, d: Place) {
  const side = (p: Place, q: Place, r: Place) => (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x)
  return side(a, b, c) * side(a, b, d) < 0 && side(c, d, a) * side(c, d, b) < 0
}
