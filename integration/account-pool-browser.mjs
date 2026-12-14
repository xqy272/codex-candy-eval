import assert from 'node:assert/strict'
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { chromium } from '../frontend/node_modules/playwright/index.mjs'

const work = new URL('../.runtime/integration/', import.meta.url)
const read = name => JSON.parse(readFileSync(new URL(name, work)))
const control = read('control.json')
const state = read('state.json')
assert.equal(control.base, 'http://127.0.0.1:18380')
assert.equal(control.username, 'eval-admin')
assert.equal(control.pool_quota_fixture, true)
const calls = () => read('upstream-observations.json').models.length
const before = calls()
const browser = await chromium.launch({ channel: 'chrome', headless: true })
const checks = []

try {
  const context = await browser.newContext({ viewport: { width: 1440, height: 990 }, reducedMotion: 'reduce' })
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
  await frame.getByRole('radio', { name: state.poolArchiveSha256 ? '账号池' : '旧版轮转', exact: true }).click()
  await frame.getByRole('heading', { name: '周额度预测', exact: true }).waitFor()
  await frame.getByText('已关闭', { exact: true }).waitFor()
  await frame.getByRole('combobox', { name: '账号范围', exact: true }).click()
  await frame.getByRole('option', { name: /Key · Pool source fixture/ }).click()
  await frame.getByTestId('pool-weekly-remaining').getByText('/ 2 份', { exact: true }).waitFor()
  await frame.getByRole('radio', { name: '自定义', exact: true }).click()
  await frame.getByRole('spinbutton', { name: '自定义每天消耗', exact: true }).fill('2.4')
  await frame.getByText('预计出现周额度缺口', { exact: true }).waitFor()
  const chart = frame.getByRole('img', { name: 'Plus 预计周额度余量', exact: true })
  await chart.focus()
  await chart.press('End')
  await frame.getByText(/预计剩.+份/).waitFor()
  await chart.blur()
  await page.screenshot({ path: fileURLToPath(new URL('account-pool-native-desktop.png', work)), animations: 'disabled' })
  checks.push('Native iframe rendered real scope, staggered resets and a keyboard-accessible shortage forecast')

  await frame.getByRole('button', { name: '查看 Pool G 的重置', exact: true }).click()
  const quota = frame.getByRole('dialog', { name: 'Pool G', exact: true })
  await quota.getByText('35%', { exact: true }).waitFor()
  await quota.getByRole('button', { name: '关闭', exact: true }).last().click()
  await quota.waitFor({ state: 'hidden' })
  await frame.getByRole('button', { name: '轮转设置', exact: true }).click()
  const rotation = frame.getByRole('dialog', { name: '轮转设置', exact: true })
  await rotation.getByRole('combobox', { name: '来源账号池', exact: true }).getByText('指定账号', { exact: true }).waitFor()
  assert.equal(await rotation.getByRole('checkbox', { name: '自动同步轮转分组' }).isChecked(), false)
  await rotation.getByRole('button', { name: '取消', exact: true }).click()
  await rotation.waitFor({ state: 'hidden' })
  checks.push('Reset drill-down and rotation settings showed the saved source and paused state')

  const dark = page.getByRole('button', { name: '切换暗黑模式', exact: true })
  await dark.click()
  await page.setViewportSize({ width: 390, height: 844 })
  const title = frame.getByRole('heading', { name: '账号池', exact: true })
  await title.evaluate(heading => heading.scrollIntoView({ block: 'start' }))
  assert(await frame.locator('html').evaluate(element => element.scrollWidth <= innerWidth + 1))
  await page.screenshot({ path: fileURLToPath(new URL('account-pool-native-dark-mobile.png', work)), animations: 'disabled' })
  await page.setViewportSize({ width: 320, height: 790 })
  assert(await frame.locator('html').evaluate(element => element.scrollWidth <= innerWidth + 1))
  assert.deepEqual(errors, [])
  assert.equal(calls(), before)
  checks.push('390px dark and 320px layouts fit; viewing sent zero controlled generation requests and raised zero page errors')
  writeFileSync(new URL('account-pool-browser.json', work), JSON.stringify({ archiveSha256: state.poolArchiveSha256, checks }, null, 2))
  for (const check of checks) console.log('PASS ' + check)
} finally {
  await browser.close()
}
