// Makes the pictures in docs/img. It copies the cards that the app drew, films scene.html frame by
// frame into target/demo for animate.py to put together, and photographs social.html.
//
//   cargo run --release --features docs -- --render docs/samples target/pictures
//   node docs/demo/make.mjs && python docs/demo/animate.py
//
// Needs Windows, Node 22 or newer, Edge, and Python with Pillow.
import { spawn } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath, pathToFileURL } from 'node:url'

const root = fileURLToPath(new URL('../..', import.meta.url))
const out = root + 'target\\demo', profile = root + 'target\\demo-edge'
const FPS = 30, SCALE = 2, SIZE = { width: 880, height: 495 }
const edge = process.env.EDGE ?? 'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe'

for (const name of ['sound', 'flash', 'focus', 'device', 'agent']) {
  copyFileSync(`${root}target\\pictures\\case-${name}.png`, `${root}docs\\img\\case-${name}.png`)
}
for (const dir of [out, profile]) { rmSync(dir, { recursive: true, force: true }); mkdirSync(dir, { recursive: true }) }
// Without the GPU, because reading each picture back from it takes over a second.
const browser = spawn(edge, ['--headless=new', '--disable-gpu', '--remote-debugging-port=0', '--no-first-run',
  '--hide-scrollbars', '--allow-file-access-from-files', `--user-data-dir=${profile}`, 'about:blank'], { stdio: 'ignore' })
const portFile = profile + '\\DevToolsActivePort'
for (let i = 0; i < 100 && !existsSync(portFile); i++) await sleep(100)
await sleep(200)
const port = readFileSync(portFile, 'utf8').split('\n')[0]
const page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find(t => t.type === 'page')
const socket = new WebSocket(page.webSocketDebuggerUrl)
await new Promise(done => socket.onopen = done)

let id = 0
const waiting = new Map
socket.onmessage = ({ data }) => { const m = JSON.parse(data); waiting.get(m.id)?.(m); waiting.delete(m.id) }
const send = (method, params = {}) => new Promise((done, fail) => {
  waiting.set(++id, m => m.error ? fail(new Error(m.error.message)) : done(m.result))
  socket.send(JSON.stringify({ id, method, params }))
})
const run = async expression => {
  const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text)
  return r.result.value
}

const photo = async () => {
  const { data } = await send('Page.captureScreenshot', { format: 'png', optimizeForSpeed: true })
  return Buffer.from(data, 'base64')
}

await send('Emulation.setDeviceMetricsOverride', { ...SIZE, deviceScaleFactor: SCALE, mobile: false })
await send('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } })
await send('Page.navigate', { url: pathToFileURL(root + 'docs/demo/scene.html').href + '#0' })
let end
for (let i = 0; i < 50 && !end; i++) { await sleep(100); end = await run('typeof ready === "undefined" ? 0 : ready').catch(() => 0) }

// Only film what changes. A still moment becomes one long frame.
const frames = []
let last
for (let n = 0; n < end * FPS; n++) {
  const state = await run(`render(${n / FPS})`)
  if (state === last) { frames.at(-1).ticks++; continue }
  last = state
  const file = `${String(frames.length).padStart(4, '0')}.png`
  writeFileSync(`${out}\\${file}`, await photo())
  frames.push({ file, ticks: 1 })
}
writeFileSync(out + '\\frames.json', JSON.stringify({ fps: FPS, frames }))
console.log(`${frames.length} frames, ${end} seconds`)

await send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 640, deviceScaleFactor: 1, mobile: false })
await send('Page.navigate', { url: pathToFileURL(root + 'docs/demo/social.html').href })
await sleep(300)
await run('Promise.all([...document.images].map(i => i.decode()))')
writeFileSync(root + 'docs\\img\\social.png', await photo())
await send('Browser.close')
socket.close()
