import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { chromium } from '../frontend/node_modules/playwright/index.mjs'
const root = new URL('../.runtime/integration/', import.meta.url)
const read = (name) => JSON.parse(readFileSync(new URL(name, root)))
const control = read('control.json'),
  state = read('state.json')
assert.equal(control.base, 'http://127.0.0.1:18380')
assert.equal(control.username, 'eval-admin')
assert.equal(control.pool_quota_fixture, true)
const ledger = () => {
  const r = read('upstream-observations.json')
  return [r.models.length, r.quota_reads.length]
}
const before = ledger(),
  errors = [],
  writes = []
const browser = await chromium.launch({ channel: 'chrome', headless: true })
try {
  const context = await browser.newContext({
    viewport: { width: 1440, height: 1024 },
    reducedMotion: 'reduce',
  })
  const login = await context.request.post(control.base + '/api/auth/login', {
    headers: { Origin: control.base },
    data: { mode: 'admin', username: control.username, password: control.password },
  })
  assert(login.ok())
  const page = await context.newPage()
  page.on('pageerror', (e) => errors.push(e.message))
  page.on('request', (r) => {
    if (
      /account-groups|\/api\/(refresh|run|batch-submit|pool\/rotation)$/.test(r.url()) &&
      r.method() === 'POST'
    )
      writes.push(r.method())
  })
  const frame = page.frameLocator('iframe')
  const shot = async (name) =>
    page.screenshot({
      path: fileURLToPath(new URL('insights-' + name + '.png', root)),
      animations: 'disabled',
    })
  if (process.argv[2] === 'candy') {
    await page.goto(control.base + '/plugins/' + state.instanceId + '/codex-candy-eval')
    await frame.getByRole('radio', { name: '记录', exact: true }).click()
    assert.equal(await frame.getByText('旧版轮转', { exact: true }).count(), 0)
    await page.reload()
    await frame.getByRole('radio', { name: '测试', exact: true }).waitFor()
    await page.setViewportSize({ width: 320, height: 800 })
    assert(await frame.locator('html').evaluate((e) => e.scrollWidth <= innerWidth + 1))
  } else {
    const legacy = process.argv[2] === 'legacy'
    await page.goto(control.base + '/plugins/' + state.insightsId + '/codex-pool-insights')
    await frame.getByText('容量与需求', { exact: true }).waitFor()
    if (legacy) await frame.getByLabel('账号范围').selectOption(state.poolSourceId)
    else {
      await frame.getByRole('combobox', { name: '账号范围' }).click()
      await frame.getByRole('option', { name: new RegExp(state.poolSourceId.slice(-6)+'$') }).click()
    }
    await frame.getByRole('status').filter({ hasText: '3 / 3' }).waitFor()
    await frame.getByLabel('情景').selectOption('custom')
    if (!legacy) await frame.getByRole('button', { name: /^筛选/ }).click()
    if (legacy) await frame.getByLabel('套餐').selectOption('plus')
    else {
      await frame.getByRole('combobox', { name: '套餐' }).click()
      await frame.getByRole('option', { name: /Plus/i }).click()
    }
    await frame.getByRole('spinbutton').first().fill('2.4')
    await frame
      .getByText(/首个缺口时段|出现缺口/)
      .first()
      .waitFor()
    await page.waitForTimeout(550)
    await shot('desktop')
    const button = frame.getByRole('button', { name: /有余量/ }).first()
    await button.focus()
    await button.press('Enter')
    await frame.getByRole('dialog').waitFor()
    await page.keyboard.press('Escape')
    await frame.getByRole('dialog').waitFor({ state: 'hidden' })
    assert(await button.evaluate((e) => document.activeElement === e))
    await frame.getByRole('button', { name: '分析', exact: true }).click()
    await frame.getByText('加权缓存命中率', { exact: true }).waitFor()
    await frame.getByLabel('统计维度').selectOption('key')
    await page.waitForTimeout(350)
    await shot('analysis')
    if (legacy) {
      await frame.getByText('策略预演', { exact: true }).click()
      await frame.getByRole('checkbox').first().check()
    } else {
      await frame.getByRole('button', { name: '账号', exact: true }).click()
      await frame.locator('.profiles tbody tr').first().waitFor()
      await frame.locator('.cells button').first().waitFor()
      await frame.getByRole('checkbox').first().press('Space')
      await frame.locator('.compare').waitFor()
      await shot('accounts')
    }
    await frame.getByText('导出统计摘要').click()
    await frame.getByRole('dialog').getByText('关闭').click()
    await frame.getByText('总览', { exact: true }).click()
    await page.getByRole('button', { name: '切换暗黑模式', exact: true }).click()
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 880 })
      await frame
        .getByRole('heading', { name: '容量概览', exact: true })
        .evaluate((e) => e.scrollIntoView())
      assert(await frame.locator('html').evaluate((e) => e.scrollWidth <= innerWidth + 1))
      await shot(String(width))
    }
    await page.reload()
    await frame.getByRole('status').filter({ hasText: '8 / 8' }).waitFor()
    if (!legacy) {
      await frame.getByRole('button', { name: /^筛选/ }).click()
      await frame.getByRole('combobox', { name: '常用范围' }).click()
      await frame.getByRole('option', { name: 'Fixture' }).click()
      await frame
        .getByText(/仅看已选/)
        .first()
        .waitFor()
      await frame.getByRole('button', { name: '账号', exact: true }).click()
      await frame.locator('.profiles tbody tr').first().waitFor()
      assert.equal(await frame.locator('.profiles tbody tr').count(), 1)
    }
  }
  await page.waitForTimeout(1200)
  assert.deepEqual(errors, [])
  assert.deepEqual(writes, [])
  assert.deepEqual(ledger(), before)
  console.log('PASS native iframe, reload, narrow layout and unchanged ledger', before)
} finally {
  await browser.close()
}
