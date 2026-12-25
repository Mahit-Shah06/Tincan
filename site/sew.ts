import { Linen, crosses, medal, patch, rgb, span } from "./stitch.ts"

const night = matchMedia("(prefers-color-scheme: dark)")
const calm = matchMedia("(prefers-reduced-motion: reduce)")
const density = () => Math.min(devicePixelRatio, 2)

export const bytes = (hex: string) => Uint8Array.from(hex.match(/../g) ?? [], (pair) => parseInt(pair, 16))

export function put(canvas: HTMLCanvasElement, linen: Linen) {
  if (!linen.width || !linen.height) return
  canvas.width = linen.width
  canvas.height = linen.height
  canvas.getContext("2d")!.putImageData(new ImageData(linen.bytes(), linen.width, linen.height), 0, 0)
}

export function sewPatch(canvas: HTMLCanvasElement, key: Uint8Array) {
  put(canvas, patch(key, Math.round(canvas.clientWidth * density())))
}

function colorOf(element: HTMLElement) {
  const found = getComputedStyle(element).getPropertyValue("--stitch").trim()
  return rgb(parseInt(found.slice(1), 16))
}

function sewWord(word: HTMLElement, slowly: boolean) {
  const text = word.dataset.word!
  const canvas = word.querySelector("canvas") ?? word.appendChild(document.createElement("canvas"))
  const cell = (word.clientWidth / span(text)) * density()
  const linen = new Linen(Math.round((span(text) + 1) * cell), Math.round(9 * cell))
  const color = colorOf(word)
  const all = crosses(text)
  const draw = (upTo: number, from: number) => {
    for (const [x, y] of all.slice(from, upTo)) linen.cross((x + 0.5) * cell, (y + 0.5) * cell, cell, 0.27, color)
    put(canvas, linen)
  }
  word.classList.add("sewn")
  if (!slowly || calm.matches) return draw(all.length, 0)
  const began = performance.now()
  let done = 0
  const step = (now: number) => {
    const next = Math.min(all.length, Math.max(done, Math.ceil(((now - began) / 1100) * all.length)))
    if (next > done) draw(next, done)
    done = next
    if (done < all.length) requestAnimationFrame(step)
  }
  requestAnimationFrame(step)
}

export function sewAll() {
  const words = [...document.querySelectorAll<HTMLElement>("[data-word]")]
  const patches = [...document.querySelectorAll<HTMLCanvasElement>("canvas[data-key]")]
  const medals = [...document.querySelectorAll<HTMLCanvasElement>("canvas[data-medal]")]
  const sew = (element: HTMLElement, first: boolean) => {
    if (element.dataset.word) return sewWord(element, first && element.dataset.slowly !== undefined)
    const canvas = element as HTMLCanvasElement
    if (canvas.dataset.key) return sewPatch(canvas, bytes(canvas.dataset.key))
    put(canvas, medal(Number(canvas.dataset.medal), Math.round(canvas.clientWidth * density())))
  }
  const sizes = new Map<Element, number>()
  const near = new IntersectionObserver(
    (entries) => {
      for (const { target, isIntersecting } of entries) {
        if (!isIntersecting) continue
        near.unobserve(target)
        sizes.set(target, target.clientWidth)
        sew(target as HTMLElement, true)
        sized.observe(target)
      }
    },
    { rootMargin: "600px" },
  )
  const sized = new ResizeObserver((entries) => {
    for (const { target } of entries) {
      if (!target.clientWidth || sizes.get(target) === target.clientWidth) continue
      sizes.set(target, target.clientWidth)
      sew(target as HTMLElement, false)
    }
  })
  for (const element of [...words, ...patches, ...medals]) near.observe(element)
  night.addEventListener("change", () => {
    for (const word of words) if (sizes.has(word)) sew(word, false)
  })
}
