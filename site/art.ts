import { readFileSync } from "node:fs"

export interface Art {
  letters: number[][]
  creatures: string[][]
  threads: number[][]
  felts: [number, number][]
  medals: [string[], number, [number, number]][]
}

export function art(): Art {
  const source = readFileSync(`${import.meta.dir}/../app/src/stitch.rs`, "utf8")
  const table = (name: string) => {
    const found = source.match(new RegExp(`const ${name}: .*? = (\\[\\n[\\s\\S]*?\\n\\]);`))?.[1]
    if (!found) throw new Error(`${name} is not in stitch.rs any more`)
    return Bun.JSON5.parse(found.replaceAll("(", "[").replaceAll(")", "]")) as any
  }
  const [letters, creatures, threads] = [table("LETTERS"), table("CREATURES"), table("THREADS")]
  return { letters, creatures, threads, felts: table("FELTS"), medals: table("MEDALS") }
}
