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
    const navigation = legacy
      ? frame.getByRole('heading', { name: '容量概览', exact: true })
      : frame.getByRole('radiogroup', { name: '账号池页面' })
    await navigation.waitFor()
    if (!legacy) {
      await frame.getByRole('status').filter({ hasText: '8 / 8' }).waitFor()
      await frame.locator('.pulse-grid').waitFor()
      await page.waitForTimeout(400)
      await shot('dashboard')
      await frame.getByRole('button', {name:'运行复盘',exact:true}).click()
      const ops=frame.getByRole('dialog',{name:'全池运行复盘'})
      await ops.getByText('运行记录占用').waitFor()
      await ops.getByRole('button',{name:'账号质量',exact:true}).click()
      await ops.locator('.record').first().waitFor()
      await shot('operations')
      await ops.getByRole('button',{name:'来源核算',exact:true}).click()
      await ops.getByRole('button',{name:'生成脱敏复盘摘要'}).click()
      const excerpt = JSON.parse(await ops.getByLabel('脱敏复盘摘要').inputValue())
      assert(excerpt.sources.length && excerpt.events.every(e=>!('id' in e)))
      await page.keyboard.press('Escape')
      await ops.waitFor({state:'hidden'})
      await frame.getByRole('button', { name: '重新计算', exact: true }).click()
      await frame.locator('.pulse-grid').waitFor()
    }
    const choose = async (label, option) => {
      await frame.getByRole('combobox', { name: label }).click()
      await frame.getByRole('option', { name: option, exact: true }).click()
    }
    if (legacy) await frame.getByLabel('账号范围').selectOption(state.poolSourceId)
    else {
      await frame.locator('[aria-controls=pool-filters]').click()
      await choose('常用范围', 'Key fixture')
      await frame.locator('[aria-controls=pool-filters][aria-expanded=false]').click()
    }
    await frame.getByRole('status').filter({ hasText: '3 / 3' }).waitFor()
    if (legacy) await frame.getByLabel('情景').selectOption('custom')
    else await choose('情景', '自定义')
    if (legacy) await frame.getByLabel('套餐').selectOption('plus')
    else {
      await frame.getByRole('combobox', { name: '套餐' }).click()
      await frame.getByRole('option', { name: /Plus/i }).click()
      await frame.locator('[aria-controls=pool-filters]').click()
    }
    await frame.getByRole('spinbutton').first().fill('2.4')
    await frame.getByRole('spinbutton').first().blur()
    if (!legacy) {
      await frame.getByRole('button', { name: '预测依据' }).first().click()
      const basis = frame.getByRole('dialog')
      await basis.getByText(/同时检查两窗/).waitFor()
      assert.match(await basis.innerText(), /自身配对不足/)
      await page.keyboard.press('Escape')
      await basis.waitFor({ state: 'hidden' })
    }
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
    await frame.getByRole(legacy ? 'button' : 'radio', { name: '分析', exact: true }).click()
    await frame.getByText('加权缓存命中率', { exact: true }).waitFor()
    if (legacy) await frame.getByLabel('统计维度').selectOption('key')
    else await choose('统计维度', '业务 Key')
    await page.waitForTimeout(350)
    await shot('analysis')
    if (!legacy) {
      await frame.getByRole('radio', { name: '用量', exact: true }).click(); await frame.getByRole('combobox', { name: '分析内容' }).click(); await frame.getByRole('option', { name: '低命中请求', exact: true }).click()
      await frame.getByRole('radio', { name: '≥ 100K' }).click()
      await frame.locator('table tbody tr').first().waitFor()
      await page.waitForTimeout(350)
      await shot('low-hit')
    }
    if (legacy) {
      await frame.getByText('策略预演', { exact: true }).click()
      await frame.getByRole('checkbox').first().check()
    } else {
      await frame.getByRole('radio', { name: '账号', exact: true }).click()
      await frame.locator('.profiles tbody tr').first().waitFor()
      await frame.locator('.cells button').first().waitFor()
      assert.equal(await frame.getByRole('radiogroup', { name: '账号视图' }).count(), 0)
      const schedule = frame.getByRole('button', { name: /重置排期 ·/ })
      await schedule.click()
      await frame.locator('#reset-list').waitFor()
      await schedule.click()
      await frame.locator('#reset-list').waitFor({ state: 'hidden' })
      await frame.getByRole('checkbox').first().press('Space')
      await frame.locator('.compare').waitFor()
      assert(
        await frame
          .locator('.profiles table')
          .evaluate((el) => el.getBoundingClientRect().right <= innerWidth),
      )
      await shot('accounts')
    }
    if (!legacy) await frame.getByRole('button',{name:'更新与更多'}).click()
    await frame.getByText('导出统计摘要').click()
    await frame.getByRole('dialog').getByRole('button', { name: '关闭', exact: true }).click()
    await frame.getByText('总览', { exact: true }).click()
    await page.getByRole('button', { name: '切换暗黑模式', exact: true }).click()
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 880 })
      await navigation.evaluate((e) => e.scrollIntoView())
      assert(await frame.locator('html').evaluate((e) => e.scrollWidth <= innerWidth + 1))
      await shot(String(width))
    }
    await page.reload()
    await frame.getByRole('status').filter({ hasText: '8 / 8' }).waitFor()
    if (!legacy) {
      await frame.locator('[aria-controls=pool-filters]').click()
      await frame.getByRole('combobox', { name: '常用范围' }).click()
      await frame.getByRole('option', { name: 'Fixture',exact:true }).click()
      await frame
        .getByText(/仅看已选/)
        .first()
        .waitFor()
      await frame.getByRole('radio', { name: '账号', exact: true }).click()
      await frame.locator('.profiles tbody tr').first().waitFor()
      assert.equal(await frame.locator('.profiles tbody tr').count(), 1)
      await page.setViewportSize({ width: 1440, height: 1024 })
      await navigation.evaluate((e) => e.scrollIntoView({ block: 'center' }))
      const view = async (name) => {
        if (['模型对比','趋势','额度效率'].includes(name)) {
          await frame.getByRole('radio', { name: '分析', exact: true }).click()
          await frame.getByRole('radio', { name: name === '趋势' ? '趋势' : '用量', exact: true }).click()
          if (name !== '趋势') {
            await frame.getByRole('combobox', { name: '分析内容' }).click()
            await frame.getByRole('option', { name: '模型用量与效率', exact: true }).click()
            if (name === '模型对比') await frame.getByText(/长期模型对比 ·/).click()
          }
        } else {
          await frame.getByRole('radio', { name, exact: true }).click()
        }
      }
      await view('订阅')
      await frame.getByText('个人使用成本', { exact: true }).waitFor()
      await frame.getByText('切换到全部账号', { exact: true }).click()
      await frame.getByRole('status').filter({ hasText: '8 / 8' }).waitFor()
      await frame.getByText('付费 3',{exact:true}).waitFor()
      await navigation.evaluate((e) => e.scrollIntoView({ block: 'nearest' }))
      await page.waitForTimeout(350)
      await navigation.evaluate((e) => e.scrollIntoView({ block: 'center' }))
      await shot('economics')
      await view('成本与额度')
      await frame.locator('.split-track').waitFor()
      await shot('sharing')
      await view('业务 Key')
      await frame.getByText(/按同一账号去加价/).waitFor()
      await view('额度效率')
      await choose('核算时段', '近 7 天')
      await frame.locator('.eff-day').first().waitFor()
      await frame.getByText('$39.85', { exact: true }).first().waitFor()
      await frame.getByText('$20.65', { exact: true }).first().waitFor()
      await choose('额度窗口', '5H 额度')
      await frame.getByText('$19.93', { exact: true }).first().waitFor()
      await choose('额度窗口', '周额度')
      await frame.getByText('$39.85', { exact: true }).first().waitFor()
      await page.waitForTimeout(350)
      await shot('efficiency')
      await view('订阅')
      await view('账号交付与采购台账')
      await frame.getByText('已登记 1 个', { exact: true }).waitFor()
      await frame.getByText('自动观测 2 个', { exact: true }).waitFor()
      await page.waitForTimeout(350)
      await frame.getByRole('button',{name:'读取周额度与重置'}).click()
      await frame.getByText(/累计周额度/).first().waitFor()
      await shot('cycles')
      await choose('查找采购账号', 'Pool G')
      const period = frame.getByRole('dialog')
      await period.getByText('35 天', { exact: true }).waitFor()
      await period.getByText('0.1 份', { exact: true }).waitFor()
      await period.getByText('¥650.00', { exact: true }).waitFor()
      await page.waitForTimeout(350)
      await shot('lifespan')
      await page.keyboard.press('Escape')
      await period.waitFor({ state: 'hidden' })
      await frame.getByText('采购成本 · 含历史账号',{exact:true}).waitFor()
      await frame.getByText(/实付 ¥125.00 · 退款 ¥25.00/).first().waitFor()
      await frame.getByText(/近 30 天逐日花销/).click()
      await frame.locator('.day.entry').first().waitFor()
      await shot('purchase-book')
      await frame.locator('.ledger.head').evaluate(e=>e.scrollIntoView({block:'start'}))
      await shot('purchase-ledger')
      await view('账号')
      const registered = frame.locator('.profiles tbody tr').filter({hasText:'Pool G'})
      await registered.locator('.purchase-cycle').waitFor()
      assert.equal(await registered.locator('.cells button').count(),12)
      await shot('accounts-billing')
      await registered.locator('.account-link').click()
      await period.locator('.spend').waitFor()
      await shot('account-overview')
      await period.getByRole('radio',{name:'采购与交付'}).click()
      await period.locator('.timeline-life').waitFor()
      assert.equal(await period.locator('.purchase input').count(),0)
      await shot('account-delivery')
      await period.getByRole('radio',{name:'技术信息'}).click()
      await period.locator('.observations').waitFor()
      await shot('account-technical')
      await page.keyboard.press('Escape')
      await period.waitFor({state:'hidden'})
      await view('分析')
      await view('趋势')
      await frame.getByText('$38.40', { exact: true }).first().waitFor()
      await choose('趋势类别', '请求性能')
      await frame.locator('.trend-plot').waitFor()
      await shot('traffic')
      await view('模型对比')
      await frame.locator('.research .model').first().waitFor()
      await frame.locator('.research').getByText(/独立归因/).first().waitFor()
      await shot('research')
      await view('设置')
      const sale = frame.getByLabel('补贴单价', { exact: true })
      if (state.insightsHost) {
        // The earlier host already saved the second price version in this database.
        assert.equal(await sale.inputValue(), '0.19')
      } else {
        assert.equal(await sale.inputValue(), '0.15')
        await sale.fill('0.19')
        await frame.getByText('保存并冻结价格').click()
        await frame.getByText(/已保存价格版本/).waitFor()
      }
      await page.reload()
      await frame.getByRole('status').filter({ hasText: '8 / 8' }).waitFor()
      await view('设置')
      assert.equal(await sale.inputValue(), '0.19')
      await frame.getByRole('combobox', { name: '历史价格版本' }).click()
      const previous = frame.getByRole('option')
      await previous.first().waitFor()
      assert.equal(await previous.count(), 2)
      await previous.last().click()
      await frame.getByText(/补贴 ¥0.1500/).waitFor()
      await navigation.evaluate((e) => e.scrollIntoView({ block: 'center' }))
      await shot('rates')
      await view('数据管理')
      await frame.getByText('重算每日汇总', { exact: true }).waitFor()
      await shot('storage')
      await view('订阅')
      await frame.locator('.money-grid').getByText('¥0.60', { exact: true }).waitFor()
      await view('按现设置')
      await frame.locator('.money-grid').getByText('¥0.76', { exact: true }).waitFor()
      await view('自动估算')
      await frame.locator('.money-grid').getByText('¥0.60', { exact: true }).waitFor()
      for (const name of ['设置', '订阅', '成本与额度']) {
        await page.setViewportSize({ width: 320, height: 880 })
        await view(name)
        if (name === '订阅') await frame.getByText('个人使用成本', { exact: true }).waitFor()
        if (name === '成本与额度') await frame.locator('.money-grid').first().waitFor()
        assert(await frame.locator('html').evaluate((e) => e.scrollWidth <= innerWidth + 1))
      }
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
