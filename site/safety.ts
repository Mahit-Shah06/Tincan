const ROUNDS = 10_000

const join = (...parts: Uint8Array[]) => new Uint8Array(parts.flatMap((part) => [...part]))
const hash = async (bytes: Uint8Array<ArrayBuffer>) => new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))

export async function safety(one: Uint8Array, other: Uint8Array) {
  const differs = one.findIndex((byte, n) => byte !== other[n])
  const [first, second] = one[differs]! < other[differs]! ? [one, other] : [other, one]
  let code = await hash(join(new TextEncoder().encode("tincan safety 1"), first, second))
  const said = join(code, first, second)
  for (let round = 0; round < ROUNDS; round++) {
    said.set(code)
    code = await hash(said)
  }
  return code
}

export function numbers(code: Uint8Array) {
  return Array.from({ length: 6 }, (_, n) => {
    const number = code.slice(n * 5, n * 5 + 5).reduce((number, byte) => number * 256 + byte, 0)
    return String(number % 100_000).padStart(5, "0")
  })
}

export async function newKey() {
  const made = crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]) as Promise<CryptoKeyPair>
  const raw = await made.then((pair) => crypto.subtle.exportKey("raw", pair.publicKey)).catch(() => null)
  return raw ? new Uint8Array(raw) : crypto.getRandomValues(new Uint8Array(32))
}
