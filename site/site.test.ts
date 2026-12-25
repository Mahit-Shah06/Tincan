import { expect, test } from "bun:test"
import { art } from "./art.ts"
import { blocks } from "./blocks.ts"
import { numbers, safety } from "./safety.ts"

const key = (fill: number) => new Uint8Array(32).fill(fill)

test("the app's drawings are still found in its source", () => {
  const { letters, creatures, threads, felts, medals } = art()
  expect(letters.length).toBeGreaterThanOrEqual(52)
  expect(creatures.length).toBe(12)
  expect([threads.length, felts.length]).toEqual([8, 8])
  expect(medals.length).toBeGreaterThan(0)
})

test("both sides see the same number the app shows", async () => {
  const ours = numbers(await safety(key(1), key(2)))
  expect(ours).toEqual(numbers(await safety(key(2), key(1))))
  expect(ours).not.toEqual(numbers(await safety(key(1), key(3))))
  expect(ours.join(" ")).toBe("17065 53965 17091 35058 48103 48626")
})

test("a drawing keeps text as text and refuses a stranger", () => {
  expect(blocks("```thread\nYou, Chidi\nYou -> Chidi: <b> `Offer`\n```")).toContain("&lt;b&gt; <code>Offer</code>")
  expect(() => blocks("```thread\nYou, Chidi\nBen: Hi\n```")).toThrow("Ben")
})

test("every drawing can be opened again and has a color for the dark", async () => {
  const folder = `${import.meta.dir}/../docs/guide/drawings`
  const style = await Bun.file(`${import.meta.dir}/style.css`).text()
  for (const name of new Bun.Glob("*.svg").scanSync(folder)) {
    const svg = await Bun.file(`${folder}/${name}`).text()
    expect(svg, name).toContain("payload-type:application/vnd.excalidraw+json")
    for (const [paint] of svg.matchAll(/(fill|stroke)="#\w+"/g)) expect(style, name).toContain(`.drawing [${paint}]`)
  }
})
