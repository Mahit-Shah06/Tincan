import { sewAll } from "./sew.ts"

if (innerWidth <= 900) document.querySelector(".side details")?.removeAttribute("open")
sewAll()

const links = new Map([...document.querySelectorAll<HTMLAnchorElement>(".on-page a")].map((link) => [link.hash.slice(1), link]))
const headings = [...links.keys()].flatMap((id) => document.getElementById(id) ?? [])

function mark() {
  const current = headings.findLast((heading) => heading.getBoundingClientRect().top < innerHeight / 3)
  for (const [id, link] of links) {
    if (id === current?.id) link.setAttribute("aria-current", "true")
    else link.removeAttribute("aria-current")
  }
}

addEventListener("scroll", mark, { passive: true })
mark()
