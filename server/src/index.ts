import { DurableObject } from "cloudflare:workers"

const KEY = /^[0-9a-f]{64}$/
const SIGNATURE = /^[0-9a-f]{128}$/
const NAME = /^[a-z][a-z0-9_]{2,19}$/
const RESERVED = new Set(["admin", "administrator", "help", "official", "root", "security", "support", "system", "tincan"])
const FRESH = 60_000
const LONGEST = 1024
const MINUTE = 60_000
const MOST_ASKED = 60
const MOST_KNOCKS = 60
const HOUR = 60 * MINUTE
const MOST_TRIES = 100
const MOST_TRIES_FROM_ONE = 10
const MOST_DEVICES = 8

interface Person {
  key: string
  name: string | null
}

interface Seat extends Person {
  address: string
  asked: number
  since: number
}

interface Tries {
  since: number
  all: number
  by: Record<string, number>
}

type Ask =
  | { t: "join"; name: string; proof: string }
  | { t: "enter"; name: string; proof: string }
  | { t: "renew"; proof: string }
  | { t: "leave" }
  | { t: "knock"; to: string }
  | { t: "answer"; to: string; relay: string }

export default {
  async fetch(request, env) {
    const { host, pathname } = new URL(request.url)
    if (pathname !== "/desk") return new Response("Tincan", { status: 404 })
    if (request.headers.get("Upgrade") !== "websocket") return new Response(null, { status: 426 })

    const address = household(request.headers.get("CF-Connecting-IP") ?? "")
    const { success } = await env.DOOR.limit({ key: address })
    if (!success) return new Response(null, { status: 429 })

    const [scheme, key = "", at = "", signature = ""] = (request.headers.get("Authorization") ?? "").split(" ")
    if (scheme !== "Tincan" || !KEY.test(key) || !SIGNATURE.test(signature) || !/^\d{1,15}$/.test(at)) {
      return new Response(null, { status: 401 })
    }
    if (Math.abs(Date.now() - Number(at)) > FRESH) return tellTime()
    if (!(await signed(`tincan-desk/1 ${host} ${key} ${at}`, key, signature))) return new Response(null, { status: 401 })
    return env.DESK.getByName(key).fetch(new Request(request, {
      headers: { Upgrade: "websocket", "Tincan-Key": key, "Tincan-Address": address },
    }))
  },
} satisfies ExportedHandler<Env>

function household(address: string): string {
  if (!address.includes(":")) return address
  const [left = [], right = []] = address.split("::").map((half) => half.split(":"))
  const gap = Array(Math.max(0, 8 - left.length - right.length)).fill("0")
  return [...left, ...gap, ...right].slice(0, 4).join(":")
}

function tellTime(): Response {
  const { 0: client, 1: server } = new WebSocketPair()
  server.accept()
  server.send(JSON.stringify({ t: "now", at: Date.now() }))
  server.close(4002, "your clock is off")
  return new Response(null, { status: 101, webSocket: client })
}

async function signed(text: string, key: string, signature: string): Promise<boolean> {
  try {
    const verifier = await crypto.subtle.importKey("raw", bytes(key), "Ed25519", false, ["verify"])
    return await crypto.subtle.verify("Ed25519", verifier, bytes(signature), new TextEncoder().encode(text))
  } catch {
    return false
  }
}

function bytes(hex: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from({ length: hex.length / 2 }, (_, n) => parseInt(hex.slice(n * 2, n * 2 + 2), 16))
}

function hex(bytes: ArrayBuffer | Uint8Array): string {
  return Array.from(new Uint8Array(bytes), (byte) => byte.toString(16).padStart(2, "0")).join("")
}

async function locked(salt: string, proof: string): Promise<string> {
  return hex(await crypto.subtle.digest("SHA-256", bytes(salt + proof)))
}

async function newLock(proof: string): Promise<{ salt: string; lock: string }> {
  const salt = hex(crypto.getRandomValues(new Uint8Array(16)))
  return { salt, lock: await locked(salt, proof) }
}

function understand(text: string | ArrayBuffer): Ask | null {
  if (typeof text !== "string" || text.length > LONGEST) return null
  let ask: Partial<Record<string, unknown>> | null
  try {
    ask = JSON.parse(text)
  } catch {
    return null
  }
  const { t, name, proof, to, relay } = ask ?? {}
  if (t === "leave") return { t }
  if (typeof proof === "string" && KEY.test(proof)) {
    if (t === "renew") return { t, proof }
    if ((t === "join" || t === "enter") && typeof name === "string") return { t, name, proof }
  }
  if (t === "knock" && typeof to === "string" && (KEY.test(to) || NAME.test(to))) return { t, to }
  if (t === "answer" && typeof to === "string" && KEY.test(to) && typeof relay === "string") return { t, to, relay }
  return null
}

export class Desk extends DurableObject<Env> {
  private knocks = 0
  private since = 0

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env)
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"))
  }

  async fetch(request: Request): Promise<Response> {
    const key = request.headers.get("Tincan-Key") ?? ""
    const address = request.headers.get("Tincan-Address") ?? ""
    const row = await this.env.DB.prepare("SELECT name FROM devices WHERE key = ?").bind(key).first<{ name: string }>()
    const { 0: client, 1: server } = new WebSocketPair()
    for (const old of this.ctx.getWebSockets()) old.close(4000, "opened again")
    this.ctx.acceptWebSocket(server)
    const seat: Seat = { key, name: row?.name ?? null, address, asked: 0, since: Date.now() }
    server.serializeAttachment(seat)
    server.send(JSON.stringify({ t: "in", name: seat.name }))
    return new Response(null, { status: 101, webSocket: client })
  }

  async webSocketMessage(socket: WebSocket, text: string | ArrayBuffer): Promise<void> {
    const ask = understand(text)
    if (!ask) return socket.close(4001, "not understood")
    const seat = socket.deserializeAttachment() as Seat
    if (Date.now() - seat.since > MINUTE) Object.assign(seat, { asked: 0, since: Date.now() })
    seat.asked += 1
    socket.serializeAttachment(seat)
    const reply = (value: object) => socket.send(JSON.stringify(value))
    if (seat.asked > MOST_ASKED) return reply({ t: "slower" })

    const from: Person = { key: seat.key, name: seat.name }
    switch (ask.t) {
      case "join":
      case "enter": {
        const refusal = ask.t === "join" ? await this.join(ask, seat) : await this.enter(ask, seat)
        if (refusal) return reply({ t: refusal, name: ask.name })
        socket.serializeAttachment({ ...seat, name: ask.name })
        return reply({ t: "welcome", name: ask.name })
      }
      case "renew":
        if (!seat.name) return reply({ t: "in", name: null })
        await this.renew(seat.name, ask.proof, seat.key)
        return reply({ t: "renewed" })
      case "leave":
        await this.env.DB.prepare("DELETE FROM devices WHERE key = ?").bind(seat.key).run()
        return this.dismiss()
      case "answer":
        return this.env.DESK.getByName(ask.to).pass({ t: "answered", ...from, relay: ask.relay })
      case "knock": {
        const keys = KEY.test(ask.to) ? [ask.to] : await this.devices(ask.to)
        if (!keys.length) return reply({ t: "nobody", to: ask.to })
        const others = keys.filter((key) => key !== seat.key)
        await Promise.all(others.map((key) => this.env.DESK.getByName(key).knock(from)))
        return reply({ t: "knocked", to: ask.to })
      }
    }
  }

  webSocketClose(socket: WebSocket): void {
    socket.close()
  }

  knock(from: Person): void {
    if (Date.now() - this.since > MINUTE) [this.knocks, this.since] = [0, Date.now()]
    this.knocks += 1
    if (this.knocks <= MOST_KNOCKS) this.pass({ t: "knock", ...from })
  }

  pass(note: object): void {
    for (const socket of this.ctx.getWebSockets()) {
      if (socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify(note))
    }
  }

  dismiss(): void {
    for (const socket of this.ctx.getWebSockets()) {
      socket.serializeAttachment({ ...(socket.deserializeAttachment() as Seat), name: null })
    }
    this.pass({ t: "in", name: null })
  }

  async mayTry(address: string): Promise<boolean> {
    let tries = await this.ctx.storage.get<Tries>("tries")
    if (!tries || Date.now() - tries.since > HOUR) tries = { since: Date.now(), all: 0, by: {} }
    const before = tries.by[address] ?? 0
    if (tries.all >= MOST_TRIES || before >= MOST_TRIES_FROM_ONE) return false
    await this.ctx.storage.setAlarm(tries.since + HOUR)
    await this.ctx.storage.put<Tries>("tries", {
      ...tries,
      all: tries.all + 1,
      by: { ...tries.by, [address]: before + 1 },
    })
    return true
  }

  async alarm(): Promise<void> {
    await this.ctx.storage.deleteAll()
  }

  private async devices(name: string): Promise<string[]> {
    const rows = this.env.DB.prepare("SELECT key FROM devices WHERE name = ?").bind(name)
    return (await rows.all<{ key: string }>()).results.map((row) => row.key)
  }

  private seat(name: string, key: string): D1PreparedStatement {
    return this.env.DB.prepare(
      "INSERT INTO devices (key, name, added) VALUES (?, ?, ?) ON CONFLICT (key) DO UPDATE SET name = excluded.name, added = excluded.added",
    ).bind(key, name, Date.now())
  }

  private async join({ name, proof }: { name: string; proof: string }, { key }: Seat): Promise<"taken" | null> {
    if (!NAME.test(name) || RESERVED.has(name)) return "taken"
    const { salt, lock } = await newLock(proof)
    const account = this.env.DB.prepare("INSERT INTO accounts (name, salt, lock, created) VALUES (?, ?, ?, ?)")
    try {
      await this.env.DB.batch([account.bind(name, salt, lock, Date.now()), this.seat(name, key)])
      return null
    } catch (error) {
      if (String(error).includes("UNIQUE constraint failed: accounts.name")) return "taken"
      throw error
    }
  }

  private async enter(
    { name, proof }: { name: string; proof: string },
    { key, address }: Seat,
  ): Promise<"wrong" | "locked" | null> {
    const row = await this.env.DB.prepare("SELECT salt, lock FROM accounts WHERE name = ?")
      .bind(name)
      .first<{ salt: string; lock: string }>()
    if (!row) return "wrong"
    if (!(await this.env.DESK.getByName(name).mayTry(address))) return "locked"
    if ((await locked(row.salt, proof)) !== row.lock) return "wrong"
    await this.seat(name, key).run()
    await this.forget("SELECT key FROM devices WHERE name = ? ORDER BY added DESC LIMIT -1 OFFSET ?", name, MOST_DEVICES)
    return null
  }

  private async renew(name: string, proof: string, key: string): Promise<void> {
    const { salt, lock } = await newLock(proof)
    await this.env.DB.prepare("UPDATE accounts SET salt = ?, lock = ? WHERE name = ?").bind(salt, lock, name).run()
    await this.forget("SELECT key FROM devices WHERE name = ? AND key <> ?", name, key)
  }

  private async forget(which: string, ...values: (string | number)[]): Promise<void> {
    const gone = await this.env.DB.prepare(`DELETE FROM devices WHERE key IN (${which}) RETURNING key`)
      .bind(...values)
      .all<{ key: string }>()
    await Promise.all(gone.results.map(({ key }) => this.env.DESK.getByName(key).dismiss()))
  }
}
