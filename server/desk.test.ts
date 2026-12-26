import { expect, test } from "bun:test"

const HOME = process.env.TINCAN_SERVER ?? "http://127.0.0.1:8787"
const hex = (bytes: ArrayBuffer) => Buffer.from(bytes).toString("hex")

class Person {
  notes: any[] = []
  waiting: ((note: any) => void)[] = []
  closed = false
  constructor(readonly key: string, readonly socket: WebSocket) {
    socket.onmessage = ({ data }) => {
      const note = data === "pong" ? { t: "pong" } : JSON.parse(data as string)
      const next = this.waiting.shift()
      next ? next(note) : this.notes.push(note)
    }
    socket.onclose = () => (this.closed = true)
  }

  static async arrive({ skew = 0, host = new URL(HOME).host, pair = null as CryptoKeyPair | null } = {}) {
    pair ??= (await crypto.subtle.generateKey("Ed25519", true, ["sign", "verify"])) as CryptoKeyPair
    const key = hex(await crypto.subtle.exportKey("raw", pair.publicKey))
    const at = Date.now() + skew
    const said = new TextEncoder().encode(`tincan-desk/1 ${host} ${key} ${at}`)
    const signature = hex(await crypto.subtle.sign("Ed25519", pair.privateKey, said))
    const socket = new WebSocket(`${HOME.replace("http", "ws")}/desk`, {
      headers: { Authorization: `Tincan ${key} ${at} ${signature}` },
    } as any)
    return new Person(key, socket)
  }

  next(): Promise<any> {
    const note = this.notes.shift()
    if (note) return Promise.resolve(note)
    return new Promise((done, failed) => {
      this.waiting.push(done)
      setTimeout(() => failed(new Error("nothing came")), 8000)
    })
  }

  say(value: object | string) {
    this.socket.send(typeof value === "string" ? value : JSON.stringify(value))
  }
}

const proof = () => hex(crypto.getRandomValues(new Uint8Array(32)).buffer)
const some = () => `test_${Math.random().toString(36).slice(2, 12)}`

test("a username belongs to one account", async () => {
  const [asha, ben] = [await Person.arrive(), await Person.arrive()]
  expect(await asha.next()).toEqual({ t: "in", name: null, relays: expect.any(Array) })
  expect(await ben.next()).toEqual({ t: "in", name: null, relays: expect.any(Array) })
  const name = some()
  asha.say({ t: "join", name, proof: proof() })
  expect(await asha.next()).toEqual({ t: "welcome", name })
  for (const bad of [name, "tincan", "Ab", "1abc", "a b c", "x".repeat(21), "a'; DROP TABLE accounts;"]) {
    ben.say({ t: "join", name: bad, proof: proof() })
    expect(await ben.next()).toEqual({ t: "taken", name: bad })
  }
})

test("a password opens an account on another device, until it is changed", async () => {
  const [phone, computer, ben] = [await Person.arrive(), await Person.arrive(), await Person.arrive()]
  await Promise.all([phone.next(), computer.next(), ben.next()])
  const [name, right] = [some(), proof()]
  phone.say({ t: "join", name, proof: right })
  await phone.next()
  computer.say({ t: "enter", name, proof: proof() })
  expect(await computer.next()).toEqual({ t: "wrong", name })
  computer.say({ t: "enter", name: some(), proof: right })
  expect((await computer.next()).t).toBe("wrong")
  computer.say({ t: "enter", name, proof: right })
  expect(await computer.next()).toEqual({ t: "welcome", name })

  ben.say({ t: "knock", to: name })
  expect(await ben.next()).toEqual({ t: "knocked", to: name })
  expect(await phone.next()).toEqual({ t: "knock", key: ben.key, name: null, look: false })
  expect(await computer.next()).toEqual({ t: "knock", key: ben.key, name: null, look: false })
  phone.say({ t: "answer", to: ben.key, relay: "https://relay.example/", settles: true })
  expect((await ben.next()).t).toBe("answered")
  expect(await computer.next()).toEqual({ t: "settled", key: ben.key })

  const fresh = proof()
  phone.say({ t: "renew", proof: fresh })
  expect(await phone.next()).toEqual({ t: "renewed" })
  expect(await computer.next()).toEqual({ t: "in", name: null })
  computer.say({ t: "renew", proof: proof() })
  expect(await computer.next()).toEqual({ t: "in", name: null })
  computer.say({ t: "enter", name, proof: right })
  expect(await computer.next()).toEqual({ t: "wrong", name })
  computer.say({ t: "enter", name, proof: fresh })
  expect(await computer.next()).toEqual({ t: "welcome", name })
  computer.say({ t: "leave" })
  expect(await computer.next()).toEqual({ t: "in", name: null })
})

test("guessing a password stops after ten tries", async () => {
  const [asha, thief] = [await Person.arrive(), await Person.arrive()]
  await Promise.all([asha.next(), thief.next()])
  const [name, right] = [some(), proof()]
  asha.say({ t: "join", name, proof: right })
  await asha.next()
  for (let n = 0; n < 10; n++) {
    thief.say({ t: "enter", name, proof: proof() })
    expect((await thief.next()).t).toBe("wrong")
  }
  thief.say({ t: "enter", name, proof: right })
  expect(await thief.next()).toEqual({ t: "locked", name })
})

test("knocking shows who knocks and answering shows who answers", async () => {
  const [asha, ben] = [await Person.arrive(), await Person.arrive()]
  await Promise.all([asha.next(), ben.next()])
  const [hers, theirs] = [some(), some()]
  asha.say({ t: "join", name: hers, proof: proof() })
  ben.say({ t: "join", name: theirs, proof: proof() })
  await Promise.all([asha.next(), ben.next()])
  asha.say({ t: "knock", to: theirs, key: "f".repeat(64), name: "someone_else" })
  expect(await asha.next()).toEqual({ t: "knocked", to: theirs })
  expect(await ben.next()).toEqual({ t: "knock", key: asha.key, name: hers, look: false })
  ben.say({ t: "answer", to: asha.key, relay: "https://relay.example/" })
  expect(await asha.next()).toEqual({ t: "answered", key: ben.key, name: theirs, relay: "https://relay.example/" })
  ben.say({ t: "answer", to: asha.key, relay: "https://relay.example/", home: "https://home.example/" })
  expect(await asha.next()).toMatchObject({ relay: "https://relay.example/", home: "https://home.example/" })
  asha.say({ t: "knock", to: some() })
  expect((await asha.next()).t).toBe("nobody")
  asha.say("ping")
  expect(await asha.next()).toEqual({ t: "pong" })
})

test("a profile is shown to who knows the username, and to the other devices", async () => {
  const [phone, computer, ben] = [await Person.arrive(), await Person.arrive(), await Person.arrive()]
  await Promise.all([phone.next(), computer.next(), ben.next()])
  const [name, right] = [some(), proof()]
  phone.say({ t: "profile", title: "Asha", line: "", photo: "" })
  expect(await phone.next()).toEqual({ t: "in", name: null })
  phone.say({ t: "join", name, proof: right })
  await phone.next()
  computer.say({ t: "enter", name, proof: right })
  await computer.next()
  ben.say({ t: "who", name })
  expect(await ben.next()).toEqual({ t: "who", name, title: null, line: "", photo: "" })
  const shown = { title: "Asha", line: "Mostly in the garden", photo: `/9j/${"A".repeat(40_000)}` }
  phone.say({ t: "profile", ...shown })
  expect(await phone.next()).toEqual({ t: "published" })
  expect(await computer.next()).toEqual({ t: "who", name, ...shown })
  ben.say({ t: "who", name })
  expect(await ben.next()).toEqual({ t: "who", name, ...shown })
  ben.say({ t: "who", name: some() })
  expect((await ben.next()).t).toBe("nobody")
  phone.say({ t: "profile", ...shown, photo: "<svg>" })
  await Bun.sleep(1000)
  expect(phone.closed).toBe(true)
})

test("who was told that someone is there hears when they go", async () => {
  const [asha, ben, chidi] = [await Person.arrive(), await Person.arrive(), await Person.arrive()]
  await Promise.all([asha.next(), ben.next(), chidi.next()])
  asha.say({ t: "knock", to: ben.key, look: true })
  await asha.next()
  expect(await ben.next()).toEqual({ t: "knock", key: asha.key, name: null, look: true })
  ben.say({ t: "answer", to: asha.key, relay: "https://relay.example/" })
  expect((await asha.next()).t).toBe("answered")
  ben.socket.close()
  expect(await asha.next()).toEqual({ t: "gone", key: ben.key })
  asha.socket.close()
  expect(chidi.notes).toEqual([])
})

test("nobody sees whether a stranger is there", async () => {
  const [asha, ben] = [await Person.arrive(), await Person.arrive()]
  await Promise.all([asha.next(), ben.next()])
  const name = some()
  ben.say({ t: "join", name, proof: proof() })
  await ben.next()
  ben.socket.close()
  await Bun.sleep(500)
  asha.say({ t: "knock", to: name })
  expect(await asha.next()).toEqual({ t: "knocked", to: name })
})

test("a proof for another server or by another key opens nothing", async () => {
  const wrong = await Person.arrive({ host: "elsewhere.example" })
  await Bun.sleep(1500)
  expect(wrong.closed).toBe(true)
  expect(wrong.notes).toEqual([])
  const late = await Person.arrive({ skew: -3_600_000 })
  expect((await late.next()).t).toBe("now")
})

test("what is not understood ends the connection", async () => {
  const asha = await Person.arrive()
  await asha.next()
  asha.say("{")
  await Bun.sleep(1000)
  expect(asha.closed).toBe(true)
})
