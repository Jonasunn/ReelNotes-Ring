// Records a camera's live stream to an mp4 file.
import fs from 'node:fs'
import path from 'node:path'
import { spawn } from 'node:child_process'
import { recordingPath } from './store.mjs'

const wait = (ms) => new Promise((r) => setTimeout(r, ms))

function within(promise, ms, what) {
  let t
  const limit = new Promise((_, reject) => (t = setTimeout(() => reject(new Error(`${what}: timed out`)), ms)))
  return Promise.race([promise, limit]).finally(() => clearTimeout(t))
}

export class Recorder {
  constructor({ ffmpeg, settings, log = () => {}, changed = () => {}, startLimit = 40_000, slack = 30_000 }) {
    Object.assign(this, { ffmpeg, settings, log, changed, startLimit, slack })
    this.active = new Map() // camera id -> job
    this.lastMotion = new Map()
  }

  // A notification from Ring. Returns the recording's promise, or null when it is skipped.
  event(camera, kind) {
    const s = this.settings()
    if (kind === 'ding' ? !s.onDing : !s.onMotion) return null
    const job = this.active.get(camera.id)
    if (job) {
      if (kind === 'ding' && job.kind === 'motion') job.kind = 'ding' // someone walked up, then rang
      return null
    }
    if (kind === 'motion') {
      if (Date.now() - (this.lastMotion.get(camera.id) ?? -Infinity) < s.motionPause * 1000) return null
      this.lastMotion.set(camera.id, Date.now())
    }
    return this.record(camera, kind)
  }

  async record(camera, kind) {
    if (this.active.has(camera.id)) throw new Error('already recording')
    const job = { kind, camera: camera.name, started: Date.now(), stopped: false, stop() { this.stopped = true; this.call?.stop() } }
    this.active.set(camera.id, job)
    this.changed()
    const s = this.settings()
    try {
      let error
      // a sleeping battery doorbell sometimes misses the first call
      for (let attempt = 1; attempt <= 2 && !job.stopped; attempt++) {
        try {
          const file = await this.attempt(camera, job, s)
          this.log(`saved ${path.basename(file)}`)
          return file
        } catch (e) {
          error = e
          this.log(`recording attempt ${attempt} failed (${camera.name}):`, e)
        }
      }
      throw error ?? new Error('stopped')
    } finally {
      this.active.delete(camera.id)
      this.changed()
    }
  }

  async attempt(camera, job, s) {
    const date = new Date(job.started)
    const base = recordingPath(s.folder, date, job.kind, camera.name)
    fs.mkdirSync(path.dirname(base), { recursive: true })
    const tmp = `${base}.${Date.now()}.part`
    let timer
    try {
      const starting = camera.startLiveCall()
      let late = false
      starting.then((c) => late && c.stop(), () => {})
      const call = await within(starting, this.startLimit, 'live view').catch((e) => {
        late = true
        throw e
      })
      job.call = call
      const ended = new Promise((resolve) => call.onCallEnded.subscribe(() => resolve()))
      if (job.stopped) call.stop()
      try {
        // fragments: the file is usable even if the call is cut off
        await within(
          call.startTranscoding({ output: ['-t', String(s.seconds), '-movflags', '+frag_keyframe+empty_moov+default_base_moof', '-flush_packets', '1', '-f', 'mp4', tmp] }),
          this.startLimit,
          'video',
        )
        timer = setTimeout(() => call.stop(), s.seconds * 1000 + this.slack)
        await ended
      } finally {
        call.stop()
      }
      await wait(700) // ffmpeg lets go of the file
      if (!fs.existsSync(tmp) || fs.statSync(tmp).size < 5000) throw new Error('no video arrived')
      const out = recordingPath(s.folder, date, job.kind, camera.name) // the kind may have become "ding"
      await this.finish(tmp, out)
      return out
    } finally {
      clearTimeout(timer)
      job.call = undefined
      await this.discard(tmp)
    }
  }

  // Rewrites the fragments as an ordinary mp4 (seekable everywhere); no re-encoding.
  async finish(tmp, out) {
    const part = `${out}.ny.part`
    const code = await new Promise((resolve) => {
      const p = spawn(this.ffmpeg, ['-hide_banner', '-loglevel', 'error', '-y', '-i', tmp, '-c', 'copy', '-movflags', '+faststart', '-f', 'mp4', part], { windowsHide: true, stdio: 'ignore' })
      p.on('error', () => resolve(-1))
      p.on('close', resolve)
    })
    if (code === 0 && fs.existsSync(part)) fs.renameSync(part, out)
    else {
      await this.discard(part)
      fs.copyFileSync(tmp, out)
    }
  }

  async discard(file) {
    for (let i = 0; i < 5; i++) {
      try {
        fs.rmSync(file, { force: true })
        return
      } catch {
        await wait(400)
      }
    }
  }

  stopAll() {
    for (const j of this.active.values()) j.stop()
  }
}
