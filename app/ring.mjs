// The connection to the Ring account: sign-in, cameras, notifications, old recordings.
import fs from 'node:fs'
import path from 'node:path'
import { Readable } from 'node:stream'
import { pipeline } from 'node:stream/promises'
import { RingApi, PushNotificationAction } from 'ring-client-api'
import { RingRestClient } from 'ring-client-api/rest-client'
import { recordingPath } from './store.mjs'

const DEVICE = 'ReelNotes Ring'

export class RingService {
  constructor({ store, ffmpeg, onEvent, changed = () => {} }) {
    Object.assign(this, { store, ffmpeg, onEvent, changed })
    this.state = 'signed-out' // signed-out | code | connecting | connected
    this.message = ''
    this.cameras = []
    this.backup = null
    this.generation = 0
  }

  set(state, message = '') {
    this.state = state
    this.message = message
    this.changed()
  }

  // The password is only in memory while signing in; what is kept is Ring's token.
  async login(email, password) {
    this.pending?.close()
    const client = new RingRestClient({ email, password, controlCenterDisplayName: DEVICE })
    this.pending = client
    try {
      const auth = await client.getCurrentAuth()
      await this.signedIn(client, auth.refresh_token)
    } catch (e) {
      if (this.pending !== client) return
      if (client.promptFor2fa) return this.set('code', client.promptFor2fa)
      this.drop(client)
      this.set('signed-out', 'login-failed')
      this.store.log('sign-in failed:', e)
    }
  }

  async code(code) {
    const client = this.pending
    if (!client) return this.set('signed-out')
    try {
      const auth = await client.getAuth(code)
      await this.signedIn(client, auth.refresh_token)
    } catch (e) {
      this.store.log('code refused:', e)
      this.set('code', 'code-failed')
    }
  }

  drop(client) {
    client.close()
    if (this.pending === client) this.pending = undefined
  }

  async signedIn(client, token) {
    this.drop(client)
    await this.store.saveToken(token)
    this.start(token)
  }

  // Connects and stays connected; tries again when the network is down.
  async start(token) {
    this.stop()
    const mine = ++this.generation
    this.set('connecting')
    for (let attempt = 0; mine === this.generation; attempt++) {
      const api = new RingApi({ refreshToken: token, cameraStatusPollingSeconds: 60, ffmpegPath: this.ffmpeg, controlCenterDisplayName: DEVICE })
      this.api = api
      this.tokenSub = api.onRefreshTokenUpdated.subscribe(({ newRefreshToken }) => {
        token = newRefreshToken
        if (mine === this.generation) this.store.saveToken(newRefreshToken).catch((e) => this.store.log('token not saved:', e))
      })
      try {
        const cameras = await api.getCameras()
        if (mine !== this.generation) return
        this.cameras = cameras
        for (const cam of cameras) {
          cam.onNewNotification.subscribe((n) => {
            const c = n.android_config?.category
            const kind = c === PushNotificationAction.Ding ? 'ding' : c === PushNotificationAction.Motion ? 'motion' : null
            if (kind) this.onEvent(cam, kind)
          })
          cam.onData.subscribe(() => this.changed())
        }
        this.store.log(`connected, ${cameras.length} camera(s)`)
        return this.set('connected')
      } catch (e) {
        if (mine !== this.generation) return
        this.store.log('connection failed:', e)
        this.tokenSub?.unsubscribe()
        api.disconnect()
        this.api = undefined
        if (/token is not valid/i.test(e?.message ?? '')) {
          await this.store.clearToken()
          return this.set('signed-out', 'expired')
        }
        this.set('connecting', 'retrying')
        await new Promise((r) => setTimeout(r, Math.min(300_000, 15_000 * 2 ** attempt)))
      }
    }
  }

  stop() {
    this.generation++
    this.tokenSub?.unsubscribe()
    this.api?.disconnect()
    this.api = undefined
    this.cameras = []
  }

  async logout() {
    this.stop()
    if (this.pending) this.drop(this.pending)
    await this.store.clearToken()
    this.set('signed-out')
  }

  camera(id) {
    return this.cameras.find((c) => String(c.id) === String(id))
  }

  view() {
    return this.cameras.map((c) => ({ id: String(c.id), name: c.name, model: c.model, battery: c.batteryLevel, offline: c.isOffline }))
  }

  // Fetches the recordings Ring still keeps (needs the subscription, so: before cancelling it).
  async saveOld(folder, days = 180) {
    if (this.backup?.running) return
    const b = (this.backup = { running: true, found: 0, saved: 0, skipped: 0, failed: 0 })
    const mine = this.generation
    this.changed()
    const week = 7 * 86400_000
    try {
      for (const cam of [...this.cameras]) {
        for (let to = Date.now(), from0 = to - days * 86400_000; to > from0; to -= week) {
          if (mine !== this.generation) throw new Error('disconnected')
          let list = []
          try {
            list = (await cam.videoSearch({ dateFrom: Math.max(from0, to - week), dateTo: to - 1, order: 'desc' })).video_search ?? []
          } catch (e) {
            b.failed++
            this.store.log('could not list old recordings:', e)
          }
          for (const v of list) {
            b.found++
            const out = recordingPath(folder, new Date(v.created_at), v.kind === 'ding' ? 'ding' : v.kind === 'motion' ? 'motion' : 'manual', cam.name)
            if (fs.existsSync(out)) b.skipped++
            else {
              try {
                await download(v.hq_url || (await cam.getRecordingUrl(v.ding_id)), out)
                b.saved++
              } catch (e) {
                b.failed++
                this.store.log(`could not fetch ${path.basename(out)}:`, e)
              }
            }
            this.changed()
          }
        }
      }
    } catch (e) {
      b.error = true
      this.store.log('fetching old recordings stopped:', e)
    } finally {
      b.running = false
      this.changed()
    }
  }
}

export async function download(url, out) {
  if (!/^https:\/\//i.test(url ?? '')) throw new Error('no address')
  const res = await fetch(url, { signal: AbortSignal.timeout(180_000) })
  if (!res.ok || !res.body) throw new Error(`HTTP ${res.status}`)
  fs.mkdirSync(path.dirname(out), { recursive: true })
  const part = `${out}.part`
  try {
    await pipeline(Readable.fromWeb(res.body), fs.createWriteStream(part))
    fs.renameSync(part, out)
  } catch (e) {
    fs.rmSync(part, { force: true })
    throw e
  }
}
