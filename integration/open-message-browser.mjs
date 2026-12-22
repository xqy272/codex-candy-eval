import { chromium } from '../frontend/node_modules/playwright/index.mjs'
import { readFileSync } from 'node:fs'
import assert from 'node:assert/strict'

const work = new URL('../.runtime/integration/', import.meta.url)
const read = name => JSON.parse(readFileSync(new URL(name, work)))
const control = read('control.json')
const state = read('state.json')
assert.equal(control.base, 'http://127.0.0.1:18380')
assert.equal(control.username, 'eval-admin')
const before = read('upstream-observations.json').models.length
const browser = await chromium.launch({ channel: 'chrome', headless: true })
try {
  const context = await browser.newContext({ viewport: { width: 1440, height: 960 }, reducedMotion: 'reduce' })
  const login = await context.request.post(control.base + '/api/auth/login', {
    headers: { Origin: control.base },
    data: { mode: 'admin', username: control.username, password: control.password },
  })
  assert(login.ok())
  const page = await context.newPage()
  const errors = []
  page.on('pageerror', error => errors.push(error.message))
  await page.goto(control.base + '/plugins/' + state.instanceId + '/codex-candy-eval')
  const frame = page.frameLocator('iframe')

  await frame.getByRole('radio', { name: '开放消息', exact: true }).click()
  const input = frame.getByLabel('测试消息', { exact: true })
  assert.equal(await input.inputValue(), 'ciallo')
  const message = '  你好👋\n42  '
  await input.fill(message)
  await page.waitForTimeout(1200)
  await page.reload()
  await input.waitFor()
  assert.equal(await input.inputValue(), message)
  for (const width of [1440, 390]) {
    await page.setViewportSize({ width, height: 850 })
    await input.scrollIntoViewIfNeeded()
    assert(await input.evaluate(el => el.getBoundingClientRect().right <= innerWidth + 1))
  }
  assert.deepEqual(errors, [])
  assert.equal(read('upstream-observations.json').models.length, before)
  console.log('PASS default, draft reload and input bounds')
} finally {
  await browser.close()
}
