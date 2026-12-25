import { art } from "./art.ts" with { type: "macro" }

type Color = readonly [number, number, number]
type Point = readonly [number, number]

const { letters: LETTERS, creatures: CREATURES, threads: THREADS, felts: FELTS, medals: MEDALS } = art()
const DARK = 0x1b1730
const TAU = Math.PI * 2
const SIDE = 13

export const rgb = (hex: number): Color => [(hex >> 16) / 255, ((hex >> 8) & 255) / 255, (hex & 255) / 255]
export const css = (hex: number) => `#${hex.toString(16).padStart(6, "0")}`
export const felt = (key: Uint8Array) => FELTS[key[0]! % FELTS.length]!

const clamp = (value: number, low = 0, high = 1) => Math.min(high, Math.max(low, value))

function noise(x: number, y: number) {
  let n = Math.imul(x, 0x9e3779b1) ^ Math.imul(y, 0x85ebca77)
  n = Math.imul(n ^ (n >>> 15), 0x2c1b3c6d)
  return ((n ^ (n >>> 13)) & 0xffff) / 65535
}

export class Linen {
  readonly pixels: Float32Array

  constructor(readonly width: number, readonly height: number) {
    this.pixels = new Float32Array(width * height * 4)
  }

  lay(x: number, y: number, [r, g, b]: Color, cover: number) {
    const at = (y * this.width + x) * 4
    const under = 1 - cover
    this.pixels[at] = this.pixels[at]! * under + r * cover
    this.pixels[at + 1] = this.pixels[at + 1]! * under + g * cover
    this.pixels[at + 2] = this.pixels[at + 2]! * under + b * cover
    this.pixels[at + 3] = this.pixels[at + 3]! * under + cover
  }

  private near(from: Point, to: Point, reach: number, visit: (x: number, y: number) => void) {
    const low = (n: 0 | 1) => Math.max(0, Math.floor(Math.min(from[n], to[n]) - reach))
    const high = (n: 0 | 1, most: number) => Math.min(most, Math.ceil(Math.max(from[n], to[n]) + reach))
    const [right, bottom] = [high(0, this.width), high(1, this.height)]
    for (let y = low(1); y < bottom; y++) for (let x = low(0); x < right; x++) visit(x, y)
  }

  thread(from: Point, to: Point, radius: number, color: Color) {
    const [dx, dy] = [to[0] - from[0], to[1] - from[1]]
    const length = Math.max(Math.hypot(dx, dy), 0.01)
    const along = (x: number, y: number) => ((x - from[0]) * dx + (y - from[1]) * dy) / length
    const cover = (x: number, y: number) => {
      const at = clamp(along(x, y), 0, length)
      const slim = radius * (0.72 + 0.28 * Math.sin((at / length) * Math.PI))
      return clamp(slim - Math.hypot(x - from[0] - (dx * at) / length, y - from[1] - (dy * at) / length) + 0.5)
    }
    this.near(from, to, radius * 2 + 1, (x, y) => {
      const shade = cover(x + 0.5 - radius * 0.35, y + 0.5 - radius * 0.6)
      if (shade > 0) this.lay(x, y, [0.04, 0.03, 0.1], shade * 0.32)
    })
    this.near(from, to, radius + 1, (x, y) => {
      const [u, v] = [x + 0.5, y + 0.5]
      const covered = cover(u, v)
      if (covered <= 0) return
      const side = clamp(((u - from[0]) * dy - (v - from[1]) * dx) / length / radius, -1, 1)
      const round = 1 - side * side
      const twist = radius > 1.2 ? 0.09 * Math.sin((along(u, v) / radius) * 2.3 + side * 1.9) : 0
      const light = 0.74 + 0.27 * round + twist
      const lit = (part: number) => Math.min(part * light + 0.05 * round, 1)
      this.lay(x, y, [lit(color[0]), lit(color[1]), lit(color[2])], covered)
    })
  }

  cross(left: number, top: number, cell: number, thick: number, color: Color) {
    if (cell < 3) {
      this.near([left, top], [left + cell, top + cell], 0, (x, y) => {
        const part = (at: number, from: number) => clamp(Math.min(at + 1, from + cell) - Math.max(at, from))
        this.lay(x, y, color, part(x, left) * part(y, top))
      })
      return
    }
    const [inset, radius] = [cell * 0.12, cell * thick]
    const [right, bottom] = [left + cell - inset, top + cell - inset]
    const under: Color = [color[0] * 0.9, color[1] * 0.9, color[2] * 0.9]
    this.thread([left + inset, top + inset], [right, bottom], radius, under)
    this.thread([left + inset, bottom], [right, top + inset], radius, color)
  }

  bytes() {
    const bytes = new Uint8ClampedArray(new ArrayBuffer(this.pixels.length))
    for (let at = 0; at < bytes.length; at += 4) {
      const alpha = this.pixels[at + 3]!
      for (let n = 0; n < 3; n++) bytes[at + n] = (this.pixels[at + n]! / Math.max(alpha, 0.001)) * 255
      bytes[at + 3] = alpha * 255
    }
    return bytes
  }
}

function outline(kind: number, angle: number) {
  if (kind % 4 === 0) return 1
  if (kind % 4 === 1) return (Math.cos(angle) ** 4 + Math.sin(angle) ** 4) ** -0.25 * 0.93
  if (kind % 4 === 2) return 0.95 + 0.05 * Math.cos(angle * 8)
  const third = Math.PI / 3
  return (Math.cos(Math.PI / 6) / Math.cos((((angle % third) + third) % third) - Math.PI / 6)) * 0.35 + 0.67
}

function blank(size: number, kind: number, [ground, trim]: readonly [number, number]) {
  const linen = new Linen(size, size)
  const middle = size / 2
  const reach = middle * 0.95
  const [red, green, blue] = rgb(ground)
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const [u, v] = [x + 0.5 - middle, y + 0.5 - middle]
      const inside = clamp(reach * outline(kind, Math.atan2(v, u)) * 0.95 - Math.hypot(u, v) + 0.5)
      if (inside <= 0) continue
      const light = 0.93 + 0.1 * noise(x, y) + 0.05 * noise(Math.floor(x / 3), y >> 1) - 0.09 * (v / middle)
      linen.lay(x, y, [Math.min(red * light, 1), Math.min(green * light, 1), Math.min(blue * light, 1)], inside)
    }
  }
  const thick = Math.max(size * 0.021, 0.8)
  const stitches = Math.round((TAU * reach) / (thick * 1.75))
  const at = (angle: number, part: number): Point => {
    const far = reach * outline(kind, angle) * part
    return [middle + Math.cos(angle) * far, middle + Math.sin(angle) * far]
  }
  for (let n = 0; n < stitches; n++) {
    const angle = (n / stitches) * TAU
    linen.thread(at(angle, 0.86), at(angle + 0.05, 0.985), thick, rgb(trim))
  }
  return linen
}

export function medal(which: number, size: number) {
  const [art, kind, felts] = MEDALS[which]!
  const colors: Record<string, number> = {
    r: 0xd42a2e, o: 0xf08a24, y: 0xf4c531, b: 0x62b6cf, w: 0xffffff, k: DARK,
  }
  const linen = blank(size, kind, felts)
  const cell = (size * 0.62) / 11
  const edge = (size - cell * 11) / 2
  for (const [row, line] of art.entries()) {
    for (const [column, mark] of [...line].entries()) {
      const color = colors[mark]
      if (color !== undefined) linen.cross(edge + column * cell, edge + row * cell, cell, 0.25, rgb(color))
    }
  }
  return linen
}

function threadsFor(key: Uint8Array) {
  const ground = rgb(felt(key)[0])
  let next = key[3]!
  const threads = () => THREADS[next % THREADS.length]!
  const apart = (color: Color) => color.reduce((sum, part, n) => sum + Math.abs(part - ground[n]!), 0)
  while (apart(rgb(threads()[0]!)) < 0.95) next++
  return threads()
}

export function patch(key: Uint8Array, size: number) {
  const linen = blank(size, key[1]!, felt(key))
  const [a, b, c, l] = threadsFor(key)
  const colors: Record<string, number | undefined> = { a, b, c, l, k: DARK }
  const cell = (size * 0.6) / SIDE
  const [left, top] = [size / 2 - cell * 6.5, size / 2 - cell * 6.2]
  for (const [row, line] of CREATURES[key[2]! % CREATURES.length]!.entries()) {
    for (let column = 0; column < SIDE; column++) {
      const color = colors[line[line.length - 1 - Math.abs(column - 6)] ?? "."]
      if (color !== undefined) linen.cross(left + column * cell, top + row * cell, cell, 0.25, rgb(color))
    }
  }
  return linen
}

export function columns(text: string) {
  return [...text].flatMap((letter) => {
    if (letter === " ") return [0, 0, 0]
    const columns = LETTERS[letter.charCodeAt(0) - 32]
    if (!columns) throw new Error(`"${letter}" cannot be stitched`)
    const first = Math.max(columns.findIndex((column) => column !== 0), 0)
    const last = Math.max(columns.findLastIndex((column) => column !== 0), 0)
    return [...columns.slice(first, last + 1), 0]
  })
}

export const span = (text: string) => Math.max(columns(text).length - 1, 1)

export function crosses(text: string) {
  return columns(text).flatMap((column, x) =>
    Array.from({ length: 8 }, (_, y) => [x, y] as const).filter(([, y]) => (column >> y) & 1),
  )
}

export function weave(size: number, about: number) {
  const linen = new Linen(size, size)
  const cell = size / Math.max(Math.round(size / about), 1)
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const [u, v] = [(x + 0.5) / cell, (y + 0.5) / cell]
      const [a, b] = [(u % 1) - 0.5, (v % 1) - 0.5]
      const over = (Math.floor(u) + Math.floor(v)) % 2 === 0
      const round = 1 - 4 * (over ? a * a : b * b)
      const hole = (Math.max(Math.abs(a), Math.abs(b)) * 2) ** 6
      const light = 0.05 * round - 0.075 * hole * Math.min(round, 1) - 0.03 + 0.025 * (noise(x, y) - 0.5)
      linen.lay(x, y, light > 0 ? [1, 1, 1] : [0.05, 0.03, 0.15], Math.abs(light) * 1.6)
    }
  }
  return linen
}

export function sampler(code: Uint8Array, size: number, colors: readonly number[]) {
  const linen = new Linen(size, size)
  const cell = size / SIDE
  for (let row = 0; row < SIDE; row++) {
    for (let column = 0; column < SIDE; column++) {
      const n = Math.min(row, SIDE - 1 - row) * 7 + Math.min(column, SIDE - 1 - column)
      const part = ((code[(n >> 2) % 32]! >> ((n % 4) * 2)) ^ code[(n * 7 + 5) % 32]!) & 3
      if (part > 0) linen.cross(column * cell, row * cell, cell, 0.24, rgb(colors[part]!))
    }
  }
  return linen
}
