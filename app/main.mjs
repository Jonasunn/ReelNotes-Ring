// The recorder: runs in the background, started by the Ring tab in ReelNotes (or with Windows).
// It keeps recording after ReelNotes closes. The tab finds it through instance.json.
import fs from 'node:fs'
import path from 'node:path'
import { execFile } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { Store, listRecordings, removeOld } from './store.mjs'
import { Recorder } from './recorder.mjs'
import { Server } from './server.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const PLUGIN = path.dirname(HERE)
const dataDir = process.env.RING_DATA_DIR || path.join(process.env.APPDATA || HERE, 'Rynir', 'plugin-data', 'ring')
const instanceFile = path.join(dataDir, 'instance.json')
const store = new Store(dataDir)

for (const k of ['log', 'info', 'warn', 'error', 'debug']) console[k] = (...a) => store.log(...a)
process.on('unhandledRejection', (e) => store.log('unhandled:', e))
process.on('uncaughtException', (e) => store.log('uncaught:', e))

async function alreadyRunning() {
  try {
    const { port, key } = JSON.parse(fs.readFileSync(instanceFile, 'utf8'))
    const r = await fetch(`http://127.0.0.1:${port}/api/state`, { headers: { 'x-ring-key': key }, signal: AbortSignal.timeout(2000) })
    return r.ok
  } catch {
    return false
  }
}

const RUN = ['HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run', '/v', 'ReelNotesRing']
const reg = (...a) => new Promise((resolve) => execFile('reg.exe', a, { windowsHide: true }, (e) => resolve(!e)))

async function main() {
  if (await alreadyRunning()) process.exit(0)

  const ffmpeg = path.join(HERE, 'node_modules', 'ffmpeg-for-homebridge', 'ffmpeg.exe')
  let version = 0
  let autostart = false
  let lastError = null
  let eventNumber = 0
  const events = [] // what the tab tells the user about
  const changed = () => void version++
  const settings = () => store.settings
  const recorder = new Recorder({ ffmpeg, settings, log: (...a) => store.log(...a), changed })

  const run = (camera, promise) => {
    const tell = (ok) => {
      lastError = ok ? null : { camera: camera.name, time: Date.now() }
      events.push({ n: ++eventNumber, ok, camera: camera.name })
      if (events.length > 20) events.shift()
      changed()
    }
    promise?.then(() => tell(true), () => tell(false))
  }

  // Ring's library takes a while to load the first time: the tab doesn't wait for it
  let ring = null
  const loading = import('./ring.mjs').then(({ RingService }) => {
    ring = new RingService({
      store,
      ffmpeg,
      changed,
      onEvent: (camera, kind) => {
        store.log(`${kind}: ${camera.name}`)
        run(camera, recorder.event(camera, kind))
      },
    })
    changed()
    return ring
  })

  let quitting = false
  const quit = () => {
    if (quitting) return
    quitting = true
    recorder.stopAll()
    // recordings in progress get a moment to be finished
    const until = Date.now() + 5000
    const check = setInterval(() => {
      if (recorder.active.size && Date.now() < until) return
      clearInterval(check)
      fs.rmSync(instanceFile, { force: true })
      ring?.stop()
      server.close()
      store.queue.catch(() => {}).then(() => process.exit(0))
    }, 100)
  }

  const server = new Server({
    get: {
      state: () => ({
        version,
        state: ring?.state ?? 'loading',
        message: ring?.message ?? '',
        cameras: ring?.view() ?? [],
        active: [...recorder.active].map(([id, j]) => ({ id: String(id), kind: j.kind })),
        settings: settings(),
        backup: ring?.backup ?? null,
        autostart,
        lastError,
        events,
      }),
      recordings: () => listRecordings(settings().folder).slice(0, 500).map((r) => ({ ...r, path: path.join(settings().folder, ...r.id.split('/')) })),
    },
    post: {
      login: async ({ email, password }) => (await loading).login(String(email ?? '').trim(), String(password ?? '')),
      code: async ({ code }) => (await loading).code(String(code ?? '').trim()),
      logout: async () => (await loading).logout(),
      settings: (s) => {
        store.saveSettings(s)
        changed()
      },
      record: ({ id }) => {
        const cam = ring?.camera(id)
        if (!cam) throw new Error('not found')
        if (!recorder.active.has(cam.id)) run(cam, recorder.record(cam, 'manual'))
      },
      stop: ({ id }) => recorder.active.get(ring?.camera(id)?.id)?.stop(),
      backup: () => void ring?.saveOld(settings().folder),
      autostart: async ({ on }) => {
        const cmd = `conhost.exe --headless "${process.execPath}" "${path.join(HERE, 'main.mjs')}"`
        const ok = on ? await reg('add', ...RUN, '/t', 'REG_SZ', '/d', cmd, '/f') : await reg('delete', ...RUN, '/f')
        autostart = await reg('query', ...RUN)
        changed()
        if (!ok) throw new Error('registry')
      },
      quit: () => void setTimeout(quit, 50),
    },
  })
  await server.listen()
  fs.writeFileSync(instanceFile, JSON.stringify({ port: server.port, key: server.key, pid: process.pid }), { mode: 0o600 })

  // ReelNotes can't replace or remove the plugin's folder while this program runs from it:
  // step aside when a new version is waiting (.ring-bida) or the plugin has been removed.
  const waiting = path.join(path.dirname(PLUGIN), `.${path.basename(PLUGIN)}-bida`)
  setInterval(() => {
    if (fs.existsSync(waiting) || !fs.existsSync(path.join(PLUGIN, 'plugin.json'))) {
      store.log('the plugin is being replaced or removed')
      quit()
    }
  }, 2000)

  const tidy = () => {
    const n = removeOld(settings().folder, settings().keepDays)
    if (n) store.log(`removed ${n} old recording(s)`)
    changed()
  }
  tidy()
  setInterval(tidy, 6 * 3600_000)
  autostart = await reg('query', ...RUN)

  await loading
  try {
    const token = await store.loadToken()
    if (token) ring.start(token)
  } catch (e) {
    store.log('saved sign-in could not be read:', e)
    ring.set('signed-out', 'expired')
  }
}

main()
