// The tab in ReelNotes talks to the recorder over HTTP on this computer only (127.0.0.1),
// with a key that only this Windows user can read (instance.json).
import http from 'node:http'
import crypto from 'node:crypto'

const same = (a, b) => {
  const [x, y] = [a, b].map((s) => crypto.createHash('sha256').update(String(s ?? '')).digest())
  return crypto.timingSafeEqual(x, y)
}

async function body(req) {
  let text = ''
  for await (const c of req) {
    text += c
    if (text.length > 100_000) throw new Error('too large')
  }
  return text ? JSON.parse(text) : {}
}

export class Server {
  // app: { get: { name: () => value }, post: { name: async (json) => result } }
  constructor(app) {
    this.app = app
    this.key = crypto.randomBytes(32).toString('hex')
    this.http = http.createServer((req, res) =>
      this.handle(req, res).catch((e) => this.send(res, e instanceof SyntaxError ? 400 : 500, { error: e.message })),
    )
  }

  listen() {
    return new Promise((resolve, reject) => {
      this.http.once('error', reject)
      this.http.listen(0, '127.0.0.1', () => resolve((this.port = this.http.address().port)))
    })
  }

  send(res, status, value) {
    if (!res.headersSent) res.writeHead(status, { 'Content-Type': 'application/json' })
    res.end(JSON.stringify(value))
  }

  async handle(req, res) {
    // a web page can neither know the key nor send this header without being refused
    if (req.headers.host !== `127.0.0.1:${this.port}` || req.headers.origin || !same(req.headers['x-ring-key'], this.key)) return this.send(res, 403, { error: 'forbidden' })
    const set = req.method === 'GET' ? this.app.get : req.method === 'POST' ? this.app.post : {}
    const name = req.url.replace(/^\/api\//, '')
    if (!Object.hasOwn(set, name)) return this.send(res, 404, { error: 'unknown' })
    const result = await (req.method === 'POST' ? set[name](await body(req)) : set[name]())
    this.send(res, 200, result ?? {})
  }

  close() {
    this.http.close()
    this.http.closeAllConnections()
  }
}
