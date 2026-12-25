type Draw = (lines: string[]) => string

const plain = (text: string) =>
  text
    .trim()
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replace(/`([^`]+)`/g, "<code>$1</code>")

const thread: Draw = ([first = "", ...steps]) => {
  const people = first.split(",").map((name) => name.trim())
  const column = (name: string) => {
    const at = people.indexOf(name.trim())
    if (at < 0) throw new Error(`"${name.trim()}" is not one of ${first}`)
    return at
  }
  const rows = steps.map((step) => {
    const [, from = "", to, text = ""] = step.match(/^(.+?)(?: -> (.+?))?: (.+)$/) ?? []
    const start = column(from)
    if (to === undefined) {
      const [low, high] = [Math.max(start * 2, 1), Math.min(start * 2 + 4, people.length * 2 + 1)]
      return `<li class="alone" style="grid-column:${low}/${high}"><b>${plain(from)}</b><span>${plain(text)}</span></li>`
    }
    const end = column(to)
    const [low, high] = [Math.min(start, end) * 2 + 2, Math.max(start, end) * 2 + 2]
    const way = end < start ? "back" : "forth"
    return `<li class="${way}" style="grid-column:${low}/${high}"><b>${plain(from)} to ${plain(to)}</b><span>${plain(text)}</span></li>`
  })
  const names = people.map((name) => `<span>${plain(name)}</span>`).join("")
  return `<div class="exchange" style="--people:${people.length}"><p aria-hidden="true">${names}</p><ol>${rows.join("")}</ol></div>`
}

const bytes: Draw = (lines) => {
  const cells = lines.map((line) => {
    const [size = "", name = "", about = ""] = line.split("|")
    return `<li><small>${plain(size)}</small><b>${plain(name)}</b><span>${plain(about)}</span></li>`
  })
  return `<ol class="bytes">${cells.join("")}</ol>`
}

const flow: Draw = (lines) => {
  const steps = lines.map((line) => {
    const cut = line.indexOf(": ")
    return `<li><b>${plain(line.slice(0, cut))}</b><span>${plain(line.slice(cut + 2))}</span></li>`
  })
  return `<ol class="flow">${steps.join("")}</ol>`
}

const DRAWN: Record<string, Draw> = { thread, bytes, flow }

export const blocks = (markdown: string) =>
  markdown.replace(/^```(thread|bytes|flow)\n([\s\S]*?)\n```$/gm, (_, kind: string, body: string) => {
    return DRAWN[kind]!(body.split("\n").filter(Boolean))
  })
