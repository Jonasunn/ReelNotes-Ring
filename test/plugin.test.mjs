// node --test test/plugin.test.mjs   (RING_APP: the built app folder, with node_modules)
import { test as single, describe } from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import http from 'node:http'
import { spawn, spawnSync } from 'node:child_process'
import { pathToFileURL } from 'node:url'

const APP = process.env.RING_APP
const load = (f) => import(pathToFileURL(path.join(APP, f)).href)
const { Store, cleanSettings, DEFAULTS, listRecordings, recordingPath, removeOld } = await load('store.mjs')
const { Recorder } = await load('recorder.mjs')
const { Server } = await load('server.mjs')
const ffmpeg = path.join(APP, 'node_modules', 'ffmpeg-for-homebridge', 'ffmpeg.exe')
const tmp = (t) => {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 'rn-ring-'))
  t.after(() => fs.rmSync(d, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }))
  return d
}
const wait = (ms) => new Promise((r) => setTimeout(r, ms))

const tests = []
const test = (name, fn) => tests.push([name, fn])

// Behaves like ring-client-api's camera and call; the video is ffmpeg's test picture.
function fakeCamera({ failFirst = 0, cutAfter = 0, id = 7 } = {}) {
  const cam = {
    id, name: 'Front/Door', calls: 0,
    async startLiveCall() {
      cam.calls++
      if (cam.calls <= failFirst) throw new Error('asleep')
      const subs = []
      let ended = false
      let p
      const end = () => {
        if (ended) return
        ended = true
        p?.kill()
        subs.forEach((f) => f())
      }
      return {
        onCallEnded: { subscribe: (f) => (ended ? f() : subs.push(f)) },
        stop: end,
        async startTranscoding({ output }) {
          p = spawn(ffmpeg, ['-loglevel', 'error', '-re', '-f', 'lavfi', '-i', 'testsrc=size=320x240:rate=15', '-f', 'lavfi', '-i', 'sine', '-c:v', 'libx264', '-g', '15', '-tune', 'zerolatency', '-pix_fmt', 'yuv420p', '-c:a', 'aac', ...output], { stdio: 'ignore' })
          p.on('close', end)
          if (cutAfter) setTimeout(end, cutAfter)
        },
      }
    },
  }
  return cam
}
const recorderFor = (folder, more = {}) => {
  const settings = { ...DEFAULTS, folder, seconds: 2, ...more }
  return new Recorder({ ffmpeg, settings: () => settings, startLimit: 5000, slack: 3000 })
}
const playable = (file) => spawnSync(ffmpeg, ['-v', 'error', '-i', file, '-f', 'null', '-'], { encoding: 'utf8' })

test('records a playable mp4 and leaves no temporary files', async (t) => {
  const dir = tmp(t)
  const file = await recorderFor(dir).record(fakeCamera(), 'ding')
  const r = playable(file)
  assert.equal(r.status, 0)
  assert.equal(r.stderr, '')
  assert.match(path.basename(file), /_ding_Front Door\.mp4$/)
  assert.deepEqual(fs.readdirSync(path.dirname(file)), [path.basename(file)])
  assert.equal(listRecordings(dir).length, 1)
})

test('a call that is cut off still gives a playable file', async (t) => {
  const file = await recorderFor(tmp(t), { seconds: 30 }).record(fakeCamera({ cutAfter: 4000 }), 'motion')
  assert.equal(playable(file).status, 0)
})

test('tries once more when the doorbell sleeps, then gives up', async (t) => {
  const dir = tmp(t)
  const once = fakeCamera({ failFirst: 1 })
  assert.ok(await recorderFor(dir).record(once, 'ding'))
  assert.equal(once.calls, 2)
  const never = fakeCamera({ failFirst: 9 })
  const rec = recorderFor(dir)
  await assert.rejects(rec.record(never, 'ding'), /asleep/)
  assert.equal(never.calls, 2)
  assert.equal(rec.active.size, 0)
})

test('motion pause, switches, and a ring during a motion recording', async (t) => {
  const dir = tmp(t)
  const rec = recorderFor(dir)
  const cam = fakeCamera()
  const first = rec.event(cam, 'motion')
  assert.ok(first)
  assert.equal(rec.event(cam, 'ding'), null)
  assert.match(path.basename(await first), /_ding_/)
  assert.equal(rec.event(cam, 'motion'), null, 'within the pause')
  assert.equal(recorderFor(dir, { onMotion: false }).event(cam, 'motion'), null)
  assert.equal(recorderFor(dir, { onDing: false }).event(cam, 'ding'), null)
})

test('settings are kept within limits', () => {
  const s = cleanSettings({ folder: 'relative', seconds: 9999, motionPause: 'x', keepDays: -4, onDing: true, onMotion: 'yes' })
  assert.deepEqual(s, { folder: DEFAULTS.folder, seconds: 300, motionPause: 120, keepDays: 0, onDing: true, onMotion: false })
})

test('deleting old recordings touches only our own files', (t) => {
  const dir = tmp(t)
  const old = recordingPath(dir, new Date(2020, 0, 2, 3, 4, 5), 'motion', 'Front Door')
  const fresh = recordingPath(dir, new Date(), 'ding', 'Front Door')
  for (const f of [old, fresh, path.join(path.dirname(old), 'family.mp4')]) {
    fs.mkdirSync(path.dirname(f), { recursive: true })
    fs.writeFileSync(f, 'x')
  }
  assert.equal(removeOld(dir, 0), 0)
  assert.equal(removeOld(dir, 30), 1)
  assert.ok(!fs.existsSync(old) && fs.existsSync(fresh) && fs.existsSync(path.join(path.dirname(old), 'family.mp4')))
})

test('the token is stored encrypted and never logged', async (t) => {
  const dir = tmp(t)
  const s = new Store(dir)
  const token = 'secret-token-'.repeat(12)
  s.saveToken('older')
  await s.saveToken(token)
  assert.ok(!fs.readFileSync(s.tokenFile, 'utf8').includes('secret'))
  assert.ok(!Buffer.from(fs.readFileSync(s.tokenFile, 'utf8'), 'base64').includes('secret'))
  assert.equal(await new Store(dir).loadToken(), token)
  s.log('got', token)
  assert.ok(!fs.readFileSync(s.logFile, 'utf8').includes('secret-token-secret'))
  await s.clearToken()
  assert.equal(await s.loadToken(), null)
})

test('the recorder answers only the tab', async (t) => {
  const posted = []
  const srv = new Server({ get: { state: () => ({ ok: 1 }) }, post: { settings: (m) => void posted.push(m), fail: () => { throw new Error('no') } } })
  await srv.listen()
  t.after(() => srv.close())
  const base = `http://127.0.0.1:${srv.port}/api/`
  const h = { 'x-ring-key': srv.key }
  assert.equal((await fetch(base + 'state')).status, 403)
  assert.equal((await fetch(base + 'state', { headers: { 'x-ring-key': 'x' } })).status, 403)
  assert.equal((await fetch(base + 'state', { headers: { ...h, origin: 'https://evil.example' } })).status, 403)
  const wrongHost = await new Promise((r) => http.get({ port: srv.port, host: '127.0.0.1', path: '/api/state', headers: { ...h, host: 'evil.example' } }, (x) => r(x.statusCode)))
  assert.equal(wrongHost, 403)
  assert.deepEqual(await (await fetch(base + 'state', { headers: h })).json(), { ok: 1 })
  assert.equal((await fetch(base + 'constructor', { headers: h })).status, 404)
  const post = (name, body) => fetch(base + name, { method: 'POST', headers: h, body })
  assert.equal((await post('settings', '{bad')).status, 400)
  assert.equal((await post('fail', '{}')).status, 500)
  assert.equal(posted.length, 0)
  assert.equal((await post('settings', '{"a":1}')).status, 200)
  assert.deepEqual(posted, [{ a: 1 }])
})

test('the recorder program: one copy, settings, steps aside for an update', async (t) => {
  // a copy of the plugin's own files, so the "update waiting" folder is ours
  const root = tmp(t)
  const plugin = path.join(root, 'plugins', 'ring')
  fs.mkdirSync(path.join(plugin, 'app'), { recursive: true })
  fs.writeFileSync(path.join(plugin, 'plugin.json'), '{}')
  for (const f of fs.readdirSync(APP)) if (/\.(mjs|json)$/.test(f)) fs.copyFileSync(path.join(APP, f), path.join(plugin, 'app', f))
  fs.symlinkSync(path.join(APP, 'node_modules'), path.join(plugin, 'app', 'node_modules'), 'junction')
  const dir = path.join(root, 'data')
  const start = () => {
    const p = spawn(process.execPath, [path.join(plugin, 'app', 'main.mjs')], { env: { ...process.env, RING_DATA_DIR: dir }, cwd: root, stdio: 'ignore' })
    p.exit = new Promise((r) => p.on('close', r))
    t.after(async () => {
      p.kill()
      await p.exit
    })
    return p
  }
  const until = async (f, what) => {
    for (let i = 0; i < 400; i++) {
      if (await f()) return
      await wait(100)
    }
    assert.fail(what)
  }
  const a = start()
  await until(() => fs.existsSync(path.join(dir, 'instance.json')), 'started')
  await wait(200)
  const inst = JSON.parse(fs.readFileSync(path.join(dir, 'instance.json'), 'utf8'))
  const call = async (name, body) => (await fetch(`http://127.0.0.1:${inst.port}/api/${name}`, { method: body ? 'POST' : 'GET', headers: { 'x-ring-key': inst.key }, body: body && JSON.stringify(body) })).json()
  await until(async () => (await call('state')).state === 'signed-out', 'library loaded')
  assert.equal(await start().exit, 0, 'a second copy leaves')
  assert.equal(a.exitCode, null)

  const folder = path.join(root, 'rec')
  await call('settings', { ...(await call('state')).settings, folder, seconds: 20 })
  assert.equal((await call('state')).settings.seconds, 20)
  const f = recordingPath(folder, new Date(), 'ding', 'Front Door')
  fs.mkdirSync(path.dirname(f), { recursive: true })
  fs.writeFileSync(f, 'x')
  assert.deepEqual((await call('recordings')).map((r) => r.path), [f])

  fs.mkdirSync(path.join(root, 'plugins', '.ring-bida'))
  assert.equal(await a.exit, 0)
  assert.ok(!fs.existsSync(path.join(dir, 'instance.json')))
})
// most of the time is spent waiting on video, so they run side by side
describe('ring plugin', { concurrency: 4 }, () => tests.forEach(([name, fn]) => single(name, fn)))
