import { cp, mkdir, readdir, rm } from "node:fs/promises"
import { crc32, deflateSync } from "node:zlib"
import { blocks } from "./blocks.ts"
import { type Linen, span, weave } from "./stitch.ts"

const HERE = import.meta.dir
const ROOT = `${HERE}/..`
const OUT = `${HERE}/dist`
const HOME = "https://tincan.spreadsheets600.workers.dev"
const CODE = "https://github.com/SpreadSheets600/Tincan"
const CHIDI = "04000106" + "0".repeat(56)

const PARTS: [string, string[]][] = [
  ["Start here", ["README", "architecture"]],
  ["The line", ["connecting", "server", "wire"]],
  ["What goes over it", ["messages", "files", "voice", "screens"]],
  ["What you see", ["window"]],
  ["Staying safe", ["trust", "security", "updates"]],
  ["The workshop", ["crates", "building"]],
]
const SCREENS = ["home", "files", "call"]
const SYSTEMS = ["windows", "linux", "macos", "android"]
const FONTS = ["Gabarito-ExtraBold.ttf", "InstrumentSans-Regular.ttf", "InstrumentSans-SemiBold.ttf"]

const read = (path: string) => Bun.file(path).text()
const words = (html: string) => html.replace(/<[^>]+>/g, "")
const place = (name: string) => (name === "README" ? "/guide/" : `/guide/${name}`)

interface Chapter {
  name: string
  title: string
  about: string
  body: string
  headings: { id: string; text: string }[]
  key: string
}

async function chapter(name: string): Promise<Chapter> {
  const source = await read(name === "security" ? `${ROOT}/docs/security.md` : `${ROOT}/docs/guide/${name}.md`)
  const [first = "", ...rest] = source.split("\n")
  if (!first.startsWith("# ")) throw new Error(`${name}.md has no title`)
  const html = Bun.markdown.html(blocks(rest.join("\n")), { headings: { ids: true } })
  const body = (await drawn(html))
    .replace(/href="([^"]+)"/g, (_, href: string) => `href="${follow(href, name)}"`)
    .replaceAll("<table>", '<div class="ledger" tabindex="0" role="region" aria-label="Table"><table>')
    .replaceAll("</table>", "</table></div>")
    .replace(/<h([23]) id="([^"]+)">(.*?)<\/h\1>/g, '<h$1 id="$2"><a href="#$2">$3</a></h$1>')
  const headings = [...body.matchAll(/<h2 id="([^"]+)">(.*?)<\/h2>/g)].map(([, id, text]) => ({
    id: id!,
    text: words(text!),
  }))
  const about = words(body.match(/<p>([\s\S]*?)<\/p>/)?.[1] ?? "").replaceAll("\n", " ")
  const key = new Bun.CryptoHasher("sha256").update(`tincan ${name}`).digest("hex")
  return { name, title: first.slice(2).trim(), about, body, headings, key }
}

async function drawn(html: string) {
  const drawings = new Map<string, string>()
  for (const [, path] of html.matchAll(/<img src="(drawings\/[\w-]+\.excalidraw\.svg)"/g)) {
    const svg = await read(`${ROOT}/docs/guide/${path}`)
    drawings.set(path!, svg.replace(/<metadata>[\s\S]*?<\/metadata>|<style[\s\S]*?<\/style>/g, ""))
  }
  return html.replace(/<p><img src="(drawings\/[^"]+)" alt="([^"]*)"[^>]*><\/p>/g, (_, path: string, alt: string) => {
    const svg = drawings.get(path)!
    const wide = svg.match(/viewBox="0 0 ([\d.]+)/)![1]
    const role = svg.includes("<a ") ? "group" : "img"
    return `<div class="drawing" tabindex="0" role="region" aria-label="Drawing" style="--wide:${wide}px">${svg.replace("<svg", `<svg role="${role}" aria-label="${alt}"`)}</div>`
  })
}

function follow(href: string, from: string) {
  if (/^(https?:|#)/.test(href)) return href
  const at = new URL(href, `file:///docs/${from === "security" ? "" : "guide/"}`)
  const name = at.pathname.match(/^\/docs\/(?:guide\/)?([\w-]+)\.md$/)?.[1]
  if (name && PARTS.some(([, names]) => names.includes(name))) return place(name) + at.hash
  return `${CODE}/blob/main${at.pathname}${at.hash}`
}

const stitched = (text: string, slowly = false) =>
  text
    .split(" ")
    .map(
      (word) =>
        `<span class="word" data-word="${word}"${slowly ? " data-slowly" : ""} style="--n:${span(word)}"><span>${word}</span></span>`,
    )
    .join(" ")

const HEAD = `<link rel="icon" href="/icon.svg" type="image/svg+xml" />
    <link rel="apple-touch-icon" href="/icon.png" />
    <link rel="stylesheet" href="/style.css" />
    <link rel="preload" href="/fonts/Gabarito-ExtraBold.ttf" as="font" type="font/ttf" crossorigin />
    <meta name="theme-color" content="#1D3F94" media="(prefers-color-scheme: light)" />
    <meta name="theme-color" content="#0E1535" media="(prefers-color-scheme: dark)" />
    <meta property="og:type" content="website" />
    <meta property="og:image" content="${HOME}/preview.png" />
    <meta property="og:image:width" content="1200" />
    <meta property="og:image:height" content="630" />
    <meta name="twitter:card" content="summary_large_image" />`

function bar(here: string) {
  const link = (href: string, text: string, kind = "") =>
    `<a href="${href}"${kind && ` class="${kind}"`}${href === here ? ' aria-current="page"' : ""}>${text}</a>`
  return `<a class="skip" href="#main">Skip to the text</a>
    <header class="bar">
      <a class="home" href="/"><img src="/icon.svg" alt="" width="30" height="30" />Tincan</a>
      <nav aria-label="Site">
        ${link("/guide/", "How it works")}
        ${link("/guide/security", "Security", "far")}
        ${link(CODE, "GitHub", "far")}
        ${link("/#download", "Download")}
      </nav>
    </header>`
}

const FOOT = `<footer class="foot">
      <p>Tincan is free software, GPL-3.0-or-later.</p>
      <nav aria-label="More">
        <a href="/guide/">Guide</a>
        <a href="/guide/crates">What it is made of</a>
        <a href="${CODE}">Code</a>
        <a href="${CODE}/releases">What changed</a>
        <a href="${CODE}/issues">Report a problem</a>
      </nav>
    </footer>`

async function fill(page: string, here: string, values: Record<string, string> = {}) {
  const all: Record<string, string> = { chidi: CHIDI, release: `${CODE}/releases/latest/download`, code: CODE, ...values }
  const icons = new Map<string, string>()
  for (const [, name] of page.matchAll(/\{icon:([\w-]+)\}/g)) {
    const drawing = await read(`${ROOT}/app/assets/icons/${name}.svg`)
    icons.set(name!, drawing.replace(/class="[^"]*"/, 'class="icon" aria-hidden="true"').replace(/\s+/g, " ").trim())
  }
  return page
    .replace("<!--head-->", () => HEAD)
    .replace("<!--bar-->", () => bar(here))
    .replace("<!--foot-->", () => FOOT)
    .replace(/\{icon:([\w-]+)\}/g, (_, name: string) => icons.get(name)!)
    .replace(/\{(\w+)\}/g, (whole, name: string) => all[name] ?? whole)
    .replace(/<(h[12])([^>]*?) data-sew( data-slowly)?>(.*?)<\/\1>/g, (_, tag, rest, slowly, text) => {
      return `<${tag}${rest}>${stitched(text, Boolean(slowly))}</${tag}>`
    })
}

function side(chapters: Chapter[], here: Chapter) {
  const row = (name: string) => {
    const { title, key } = chapters.find((chapter) => chapter.name === name)!
    const current = name === here.name ? ' aria-current="page"' : ""
    return `<li><a href="${place(name)}"${current}><canvas class="patch" data-key="${key}" aria-hidden="true"></canvas>${title}</a></li>`
  }
  return PARTS.map(([part, names]) => `<p>${part}</p><ul>${names.map(row).join("")}</ul>`).join("")
}

function around(chapters: Chapter[], here: Chapter) {
  const at = chapters.indexOf(here)
  const link = (chapter: Chapter | undefined, kind: string, words: string) =>
    chapter ? `<a class="${kind}" href="${place(chapter.name)}"><small>${words}</small><b>${chapter.title}</b></a>` : ""
  return link(chapters[at - 1], "before", "Before this") + link(chapters[at + 1], "after", "Next")
}

function png(linen: Linen) {
  const { width, height } = linen
  const pixels = linen.bytes()
  const chunk = (kind: string, data: Uint8Array) => {
    const body = Buffer.concat([Buffer.from(kind), data])
    const [size, check] = [Buffer.alloc(4), Buffer.alloc(4)]
    size.writeUInt32BE(data.length)
    check.writeUInt32BE(crc32(body))
    return Buffer.concat([size, body, check])
  }
  const header = Buffer.alloc(13)
  header.writeUInt32BE(width)
  header.writeUInt32BE(height, 4)
  header.set([8, 6], 8)
  const rows = Buffer.alloc(height * (width * 4 + 1))
  for (let y = 0; y < height; y++) rows.set(pixels.subarray(y * width * 4, (y + 1) * width * 4), y * (width * 4 + 1) + 1)
  const start = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
  return Buffer.concat([start, chunk("IHDR", header), chunk("IDAT", deflateSync(rows, { level: 9 })), chunk("IEND", Buffer.alloc(0))])
}

function check(pages: Map<string, string>, files: Set<string>) {
  const wrong: string[] = []
  for (const [from, page] of pages) {
    for (const [, target] of page.matchAll(/(?:href|src)="([^"]+)"/g)) {
      if (/^https?:/.test(target!)) continue
      const { pathname, hash } = new URL(target!, `http://tincan${from}`)
      const found = pages.get(pathname)
      const missing = found === undefined ? !files.has(pathname) : hash && !found.includes(`id="${hash.slice(1)}"`)
      if (missing) wrong.push(`${from} links to ${target}, which is not there`)
    }
  }
  if (wrong.length) throw new Error(wrong.join("\n"))
}

await mkdir(OUT, { recursive: true })
await Promise.all((await readdir(OUT)).map((name) => rm(`${OUT}/${name}`, { recursive: true })))
const built = await Bun.build({
  entrypoints: [`${HERE}/landing.ts`, `${HERE}/guide.ts`],
  outdir: OUT,
  target: "browser",
  minify: true,
  splitting: true,
})
if (!built.success) throw new AggregateError(built.logs)

const chapters = await Promise.all(PARTS.flatMap(([, names]) => names).map(chapter))
const shell = await read(`${HERE}/guide.html`)
const pages = new Map<string, string>([
  ["/", await fill(await read(`${HERE}/index.html`), "/")],
  ["/404", await fill(await read(`${HERE}/404.html`), "/404")],
])
for (const here of chapters) {
  const source = here.name === "security" ? "docs/security.md" : `docs/guide/${here.name}.md`
  const headings = here.headings.map(({ id, text }) => `<li><a href="#${id}">${text}</a></li>`).join("")
  const values = { title: here.title, about: here.about, side: side(chapters, here), headings, source, around: around(chapters, here) }
  const page = await fill(shell, place(here.name), values)
  pages.set(place(here.name), page.replace("<!--body-->", () => here.body))
}

const copies: [string, string][] = [
  ...FONTS.concat("OFL-Gabarito.txt", "OFL-InstrumentSans.txt").map((name): [string, string] => [`app/assets/fonts/${name}`, `fonts/${name}`]),
  ...SCREENS.map((name): [string, string] => [`assets/readme/${name}.webp`, `${name}.webp`]),
  ...SYSTEMS.map((name): [string, string] => [`assets/readme/${name}.svg`, `${name}.svg`]),
  ["site/Excalifont.woff2", "fonts/Excalifont.woff2"],
  ["site/OFL-Excalifont.txt", "fonts/OFL-Excalifont.txt"],
  ["assets/icon.svg", "icon.svg"],
  ["assets/icon.png", "icon.png"],
  ["site/preview.png", "preview.png"],
  ["site/style.css", "style.css"],
  ["site/_headers", "_headers"],
]
await Promise.all([
  Bun.write(`${OUT}/weave.png`, png(weave(192, 10))),
  ...copies.map(([from, to]) => cp(`${ROOT}/${from}`, `${OUT}/${to}`)),
  ...[...pages].map(([path, page]) => Bun.write(`${OUT}${path.endsWith("/") ? `${path}index` : path}.html`, page)),
])
check(pages, new Set((await readdir(OUT, { recursive: true })).map((name) => `/${name}`)))
console.log(`${pages.size} pages in site/dist`)
