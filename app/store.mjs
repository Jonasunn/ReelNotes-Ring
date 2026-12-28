// Settings, the encrypted Ring token, the log and the list of recordings on disk.
import fs from 'node:fs'
import path from 'node:path'
import os from 'node:os'
import { spawn } from 'node:child_process'

export const DEFAULTS = {
  folder: path.join(os.homedir(), 'Videos', 'Ring'),
  seconds: 45, // length of one recording
  onDing: true,
  onMotion: true,
  motionPause: 120, // seconds between motion recordings (saves the battery)
  keepDays: 0, // 0: never delete anything
}

const clamp = (v, lo, hi, dflt) => {
  const n = Math.round(Number(v))
  return Number.isFinite(n) ? Math.min(hi, Math.max(lo, n)) : dflt
}

export function cleanSettings(input, base = DEFAULTS) {
  const s = { ...base, ...input }
  const folder = String(s.folder ?? '').trim()
  return {
    folder: path.isAbsolute(folder) ? path.normalize(folder) : base.folder,
    seconds: clamp(s.seconds, 10, 300, base.seconds),
    onDing: s.onDing === true,
    onMotion: s.onMotion === true,
    motionPause: clamp(s.motionPause, 0, 3600, base.motionPause),
    keepDays: clamp(s.keepDays, 0, 3650, base.keepDays),
  }
}

function writeAtomic(file, text) {
  const tmp = `${file}.${process.pid}.tmp`
  fs.writeFileSync(tmp, text, { mode: 0o600 })
  fs.renameSync(tmp, file)
}

// Windows' own per-user encryption (DPAPI): only this Windows user can read the token.
function dpapi(mode, text) {
  const script =
    "$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Security; " +
    '$b=[Convert]::FromBase64String([Console]::In.ReadToEnd().Trim()); ' +
    `$r=[Security.Cryptography.ProtectedData]::${mode}($b,$null,'CurrentUser'); ` +
    '[Console]::Out.Write([Convert]::ToBase64String($r))'
  return new Promise((resolve, reject) => {
    const p = spawn('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], { windowsHide: true })
    let out = ''
    p.stdout.on('data', (d) => (out += d))
    p.stderr.resume()
    p.on('error', reject)
    p.on('close', (code) => (code === 0 && out ? resolve(out.trim()) : reject(new Error(`DPAPI ${mode} failed (${code})`))))
    p.stdin.on('error', () => {})
    p.stdin.end(text)
  })
}

export class Store {
  constructor(dir) {
    this.dir = dir
    fs.mkdirSync(dir, { recursive: true })
    this.settingsFile = path.join(dir, 'settings.json')
    this.tokenFile = path.join(dir, 'token.dat')
    this.logFile = path.join(dir, 'ring.log')
    this.queue = Promise.resolve()
    let saved = {}
    try {
      saved = JSON.parse(fs.readFileSync(this.settingsFile, 'utf8'))
    } catch {}
    this.settings = cleanSettings(saved)
  }

  saveSettings(input) {
    const next = cleanSettings(input, this.settings)
    fs.mkdirSync(next.folder, { recursive: true })
    writeAtomic(this.settingsFile, JSON.stringify(next, null, 2))
    this.settings = next
    return next
  }

  async loadToken() {
    let text
    try {
      text = fs.readFileSync(this.tokenFile, 'utf8')
    } catch {
      return null
    }
    return Buffer.from(await dpapi('Unprotect', text), 'base64').toString('utf8')
  }

  // Ring replaces the token about once an hour: writes go one at a time, newest last.
  saveToken(token) {
    this.queue = this.queue
      .catch(() => {})
      .then(async () => writeAtomic(this.tokenFile, await dpapi('Protect', Buffer.from(token, 'utf8').toString('base64'))))
    return this.queue
  }

  clearToken() {
    this.queue = this.queue.catch(() => {}).then(() => fs.rmSync(this.tokenFile, { force: true }))
    return this.queue
  }

  log(...parts) {
    const text = parts
      .map((p) => (p instanceof Error ? p.message : typeof p === 'string' ? p : JSON.stringify(p)))
      .join(' ')
      .replace(/[A-Za-z0-9+/_=.-]{60,}/g, '[…]') // never tokens in the log
    try {
      if (fs.existsSync(this.logFile) && fs.statSync(this.logFile).size > 1_000_000) fs.renameSync(this.logFile, `${this.logFile}.old`)
      fs.appendFileSync(this.logFile, `${new Date().toISOString()} ${text}\n`)
    } catch {}
  }
}

const two = (n) => String(n).padStart(2, '0')
export const KINDS = ['ding', 'motion', 'manual']
const NAME = /^(\d{4}-\d{2}-\d{2})_(\d{2})-(\d{2})-(\d{2})_(ding|motion|manual)_(.+)\.mp4$/

export function recordingPath(folder, date, kind, camera) {
  const day = `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`
  const time = `${two(date.getHours())}-${two(date.getMinutes())}-${two(date.getSeconds())}`
  const name = String(camera).replace(/[<>:"/\\|?*\x00-\x1f]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 60).replace(/[. ]+$/, '') || 'Ring'
  return path.join(folder, day, `${day}_${time}_${kind}_${name}.mp4`)
}

// Only files this plugin named itself, in its own day folders.
export function listRecordings(folder) {
  const out = []
  let days = []
  try {
    days = fs.readdirSync(folder, { withFileTypes: true }).filter((d) => d.isDirectory() && /^\d{4}-\d{2}-\d{2}$/.test(d.name))
  } catch {}
  for (const d of days) {
    let names = []
    try {
      names = fs.readdirSync(path.join(folder, d.name))
    } catch {}
    for (const f of names) {
      const m = NAME.exec(f)
      if (!m || m[1] !== d.name) continue
      try {
        const st = fs.statSync(path.join(folder, d.name, f))
        out.push({ id: `${d.name}/${f}`, time: new Date(`${m[1]}T${m[2]}:${m[3]}:${m[4]}`).getTime(), kind: m[5], camera: m[6], size: st.size })
      } catch {}
    }
  }
  return out.sort((a, b) => b.time - a.time)
}

export function removeOld(folder, keepDays, now = Date.now()) {
  if (!(keepDays > 0)) return 0
  let n = 0
  for (const r of listRecordings(folder)) {
    if (now - r.time > keepDays * 86400_000) {
      try {
        fs.rmSync(path.join(folder, r.id))
        n++
      } catch {}
    }
  }
  return n
}
