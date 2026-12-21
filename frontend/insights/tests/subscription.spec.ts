import { lifeStats, type LifeReport } from '../lifespan'
import { test, expect, type Page } from '@playwright/test'
import {
  personal,
  economics,
  efficiency,
  distribution,
  type Report,
  type Amounts,
} from '../economics'
const t = Date.now()
const stats: Amounts = {
  count: 10,
  priced: 10,
  reference: 100,
  base: 80,
  billed: 100,
  revenue: 14,
  input: 3000000,
  cached: 1500000,
  output: 400000,
  long: 4,
  hosted: 82,
  known: 10,
  resolved: 0,
  fallback: 0,
  substitute: 0,
}
const report: Report = {
  traffic: { requests: 102, success: 101, speed: 52.8, p50: 1000, p95: 3800, cache: 82.5 },
  hourly: Object.fromEntries(
    Array.from({ length: 24 }, (_, i) => [
      i,
      { requests: 1 + ((13 * i) % 8), success: 1, speed: 25, p50: 1000, p95: 2000, cache: 80 },
    ]),
  ),
  start: t - 7 * 86400000,
  end: t,
  days: 7,
  window: 'week',
  version: 2,
  partial: false,
  missingProfiles: 0,
  duplicates: 0,
  plans: { a: 'plus', b: 'plus' },
  costs: { a: 14, b: 7 },
  groups: [
    { id: 'a', model: 'astra', key: 'shared', stats },
    {
      id: 'a',
      model: 'sol',
      key: 'mine',
      stats: { ...stats, base: 20, reference: 20, billed: 0, revenue: 0 },
    },
  ],
  coverage: { empty: 0, unallocated: 0, unmatched: 2, unpriced: 0, incomplete: 0 },
  samples: [
    {
      id: 'a',
      plan: 'plus',
      model: 'astra',
      day: 0,
      stats: { records: 80, intervals: 40, duration: 7200000, points: 20, reference: 40, base: 30 },
    },
    {
      id: 'a',
      plan: 'plus',
      model: 'astra',
      day: 6,
      stats: { records: 50, intervals: 30, duration: 3600000, points: 10, reference: 15, base: 12 },
    },
    {
      id: 'a',
      plan: 'plus',
      model: 'sol',
      day: 6,
      stats: { records: 30, intervals: 20, duration: 3600000, points: 4, reference: 10, base: 8 },
    },
    {
      id: 'b',
      plan: 'plus',
      model: null,
      day: 1,
      stats: { records: 15, intervals: 8, duration: 3600000, points: 6, reference: 10, base: 7 },
    },
  ],
}
test('自用与收费共用成本，闲置账号仍计整池开销', () => {
  const d = economics(report, false)
  expect(d.cost).toBe(21)
  expect(d.idle).toBe(7)
  expect(d.models.map((m) => m.cost)).toEqual([11.2, 2.8])
  expect(d.units).toEqual({ input: 7, output: 26.25, hundred: 17.5, value: 120 / 21 })
  expect(d.profit).toBe(-7)
  expect(d.keys.map((k) => k.cost)).toEqual([11.2, 2.8])
  expect(d.all.billed).toBe(100)
  const partialCost = { ...report, costs: { a: 14, b: null } }
  expect(economics(partialCost, false).knownCost).toBe(14)
  expect(economics(partialCost, false).net).toBeNull()
  expect(economics(partialCost, true).knownCost).toBeNull()
  expect(economics(report, true).profit).toBeNull()
  expect(economics({ ...report, partial: true }, false).cost).toBeNull()
  const missing = structuredClone(report)
  missing.groups[0].stats.priced = 9
  expect(economics(missing, false).profit).toBeNull()
  expect(economics(missing, false).cost).toBe(21)
  expect(economics(missing, false).units.value).toBeNull()
})
test('按额度增量合并，低样本、5H 和混合模型不误推周成本', () => {
  const rows = efficiency(report, 85)
  expect(rows).toHaveLength(3)
  expect(rows[0].ref).toBeCloseTo(55 / 0.3)
  expect(rows[0].unit).toBeCloseTo((14 * 0.3) / 55 / 0.85)
  expect(rows[0].change).toBeCloseTo(-20)
  expect(rows[1].model).toBeNull()
  expect(rows[2].ref).toBeNull()
  expect(efficiency({ ...report, window: 'short' }, 100)[0].unit).toBeNull()
  expect(efficiency({ ...report, partial: true }, 85)[0].ref).toBeNull()
})
async function mount(page: Page, fixture = report) {
  await page.addInitScript(
    ({ report, t }) => {
      const calls: any[] = []
      ;(window as any).calls = calls
      const rows = ['a', 'b', 'c'].map((id, i) => ({
        id,
        name: ['North', 'West', 'Relay'][i],
        enabled: i !== 1,
        groups: [],
        quota: null,
        profile: { plan: 'plus', auth: i === 2 ? 'api_key' : 'oauth', state: 'active' },
      }))
      let period: any = null
      let version: number | null = null
      let versions: any[] = []
      const book = { astra: { standard: [8, 0.4, 40, 10], long_standard: [16, 0.8, 60, 20] } }
      ;(window as any).codexProxyPlugin = {
        request: async (req: any) => {
          const body = JSON.parse(new TextDecoder().decode(req.body))
          calls.push([req.path, body])
          const respond = (o: any, status = 200) => ({
            status,
            body: new TextEncoder().encode(JSON.stringify(o)).buffer,
          })
          switch (req.path) {
            case 'api/snapshot':
              return respond({
                end: t,
                rows,
                keys: [
                  { id: 'shared', name: '团队' },
                  { id: 'mine', name: '自用' },
                ],
                next: null,
              })
            case 'api/history':
              return respond({
                rows: rows.map(({ id }) => ({
                  id,
                  week: { increases: [], ends: [] },
                  short: { increases: [], ends: [] },
                })),
              })
            case 'api/views':
              return respond({ items: [], version: null })
            case 'api/rates':
              if (body.config) {
                if (body.config.fixed === 99) return respond({}, 409)
                version = (version ?? 0) + 1
                versions.push({
                  config: body.config,
                  at: t + version,
                  saved: t + version,
                  book: 0,
                  members: ['a', 'b'],
                })
              }
              return respond({ version, versions, catalog: book, books: [book] })
            case 'api/purchases':
              return respond({ rows: [] })
            case 'api/lifespan': {
              if (body.purchase) {
                period = body.purchase
                return respond({ saved: 1 })
              }
              const today = Math.floor((t + body.offset * 60000) / 86400000)
              if (body.ids && (window as any).failBatch) return respond({}, 409)
              const row = (id: string) => ({
                id,
                priced: 452,
                reference: 520,
                offset: body.offset,
                today,
                version: period ? 1 : null,
                purchase: period,
                defaults: [60, 30],
                start: t - 44 * 86400000,
                end: t,
                first: t - 34 * 86400000,
                last: t - 30000,
                active: 18,
                success: 452,
                requests: 460,
                input: 1520000,
                output: 13000,
                known: 452,
                usage: 452,
                tokens: 452,
                usd: 525.75,
                finished: [
                  ['plus', 80],
                  ['plus', 75],
                ],
                cycles: [
                  { points: 70, plan: 'plus', reset: t - 604800000 },
                  { points: 55, plan: 'plus', reset: t + 604800000 },
                ],
                early: 1,
                gaps: 1,
                rollbacks: 0,
              })
              return respond(body.ids ? { rows: body.ids.map(row) } : row(body.id))
            }
            case 'api/trends': {
              const lines: any = {}
              for (const [i, plan] of ['plus', 'pro_100', 'pro_200'].entries()) {
                const n = body.days * 24
                const hours = Array.from({ length: n }, (_, index) => ({
                  index,
                  points: 8,
                  speed: 21 + i * 5,
                  p50: 1100,
                  p95: 4700,
                  success: 55,
                  requests: 59,
                  cache: 77,
                  reference: 100 * (i + 1) + 6 * Math.cos(index * 0.6) + (index > 120 ? 32 : 0),
                  base: 81 * (i + 1),
                })).filter((v) => v.index !== 8 && (i !== 1 || v.index < 80 || v.index > 98))
                lines[plan] = {
                  hours,
                  accounts: i + 3,
                  cycles: i + 4,
                  reference: 100 * (i + 1),
                  base: 81 * (i + 1),
                  total: {
                    speed: 21 + i * 5,
                    requests: 59,
                    success: 55,
                    cache: 77,
                    p50: 1100,
                    p95: 4700,
                    measured: 50,
                    timed: 55,
                  },
                }
              }
              return respond({
                lines,
                models: ['astra', 'sol'],
                start: t - body.days * 86400000,
                end: t,
                version: 2,
                coverage: { unmatched: 0, unpriced: 0 },
              })
            }
            case 'api/journal':
              return respond({
                version: null,
                bytes: 0,
                today: Math.floor(t / 86400000),
                data: { enabled: false, days: {} },
              })
            case 'api/usage':
              return respond({
                total: { input: 0 },
                groups: [],
                hours: [],
                end: t,
                anomalies: [],
                anomalyCount: 0,
              })
            case 'api/economics':
              if (body.days === 1) await new Promise((resolve) => setTimeout(resolve, 80))
              return respond({
                ...report,
                days: body.days,
                window: body.window,
                start: t - body.days * 86400000,
                version: body.days === 7 ? 2 : 1,
              })
            default:
              throw Error(req.path)
          }
        },
      }
    },
    { report: fixture, t },
  )
  await page.goto('/')
  await page.getByRole('radio', { name: '订阅', exact: true }).click()
}
async function choose(page: Page, name: string, option: string) {
  await page.getByRole('combobox', { name, exact: true }).click()
  await page.getByRole('option', { name: option, exact: true }).click()
}
test('按账号、Key 与模型切换，改时段后只展示最新核算', async ({ page }) => {
  await mount(page)
  await choose(page, '核算时段', '近 7 天')
  await expect(page.getByText('价格版本 2')).toBeVisible()
  await expect(page.locator('.money-grid')).toContainText('¥7.00')
  await page.getByRole('radio', { name: '按现设置' }).click()
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).calls.filter(([p]: any) => p === 'api/economics').at(-1)[1].current,
      ),
    )
    .toBe(true)
  await page.getByRole('radio', { name: '自动估算' }).click()
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByText('导出统计摘要').click()
  const exported = JSON.parse(await page.getByLabel('可复制的统计摘要').inputValue())
  expect(exported.subscription).toMatchObject({ costCNY: 21, revenueCNY: 14, profitCNY: -7 })
  expect(JSON.stringify(exported)).not.toContain(JSON.stringify('shared'))
  await page.keyboard.press('Escape')
  await page.getByRole('radio', { name: '业务 Key' }).click()
  await expect(page.locator('table')).toContainText('¥11.20')
  await page.getByRole('radio', { name: '模型', exact: true }).click()
  await expect(page.locator('table')).toContainText('astra')
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await choose(page, '分析内容', '模型用量与效率')
  await choose(page, '核算时段', '近 7 天')
  await expect(page.locator('table')).toContainText('混合模型')
  await expect(page.locator('table')).toContainText('-20%')
  await expect(page.locator('.eff-day')).toHaveCount(7)
  await page.screenshot({ path: '../.runtime/efficiency20.png', fullPage: true })
  await page.getByRole('button', { name: 'sol', exact: true }).click()
  await expect(page.getByText('累计不足 5 个百分点')).toBeVisible()
  await choose(page, '额度窗口', '5H 额度')
  await expect(page.getByText('等效 5H', { exact: true })).toBeVisible()
  await expect(page.getByLabel('假设利用率')).toHaveCount(0)
  expect(
    await page.evaluate(() =>
      (window as any).calls
        .map((v: any) => v[0])
        .every((x: string) =>
          [
            'api/views',
            'api/snapshot',
            'api/history',
            'api/journal',
            'api/economics',
            'api/trends',
            'api/research',
            'api/usage',
          ].includes(x),
        ),
    ),
  ).toBe(true)
})
test('保存成本、单独采购价、共享 Key 和分析价格，冲突保留输入', async ({ page }) => {
  await mount(page)
  await page.getByRole('radio', { name: '设置', exact: true }).click()
  await page.getByLabel('单号采购价', { exact: true }).fill('60')
  await page.getByLabel('补贴单价', { exact: true }).fill('0.14')
  await page.getByRole('combobox', { name: '共享 Key' }).click()
  await page.getByRole('option', { name: /团队/ }).click()
  await page.keyboard.press('Escape')
  await page.getByRole('combobox', { name: '单独定价账号' }).click()
  await expect(page.getByRole('option', { name: /Relay/ })).toHaveCount(0)
  await page.getByRole('option', { name: /North/ }).click()
  await page.getByText('添加账号', { exact: true }).click()
  await page.getByLabel('采购价 a', { exact: true }).fill('75')
  await page.getByText('添加模型价格', { exact: true }).click()
  await page.getByLabel('实际模型 ID 1').fill('test')
  await page.getByLabel('1 标准 输入', { exact: true }).fill('8')
  await page.getByText('单列超过 272k 的价格', { exact: true }).click()
  await page.getByLabel('1 长输入 输入', { exact: true }).fill('16')
  await page.getByText('首次按当前设置回算近 7 天', { exact: true }).click()
  await page.getByText('保存并冻结价格').click()
  await expect(page.getByText('已保存价格版本 1')).toBeVisible()
  const saved = await page.evaluate(
    () => (window as any).calls.find(([path, b]: any) => path === 'api/rates' && b.config)[1],
  )
  expect(saved).toMatchObject({
    version: null,
    backfill: true,
    config: {
      purchase: { price: 60, days: 30 },
      overrides: { a: { price: 75, days: 30 } },
      billed: ['shared'],
      sale: 0.14,
      manual: [{ model: 'test', standard: [8, 0, 0, 0], long: [16, 0, 0, 0] }],
    },
  })
  await page.getByLabel('固定开销', { exact: true }).fill('99')
  await page.getByText('保存并冻结价格').click()
  await expect(page.getByText(/未确认保存/)).toBeVisible()
  await expect(page.getByLabel('固定开销', { exact: true })).toHaveValue('99')
  await page.getByText('重新载入价格').click()
  await expect(page.getByLabel('固定开销', { exact: true })).toHaveValue('0')
})
test('订阅三个视图明暗窄屏不溢出', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark' })
  await page.setViewportSize({ width: 320, height: 860 })
  await mount(page)
  for (const [name, wait] of [
    ['成本与额度', '个人使用成本'],
    ['额度效率', '查看 1 个账号'],
    ['设置', '保存并冻结价格'],
  ]) {
    if (name === '额度效率') {
      await page.getByRole('radio', { name: '分析', exact: true }).click()
      await choose(page, '分析内容', '模型用量与效率')
    } else {
      await page.getByRole('radio', { name, exact: true }).click()
    }
    await expect(page.getByText(wait, { exact: true })).toBeVisible()
    await page.screenshot({ path: '../.runtime/dark20-' + name + '.png', fullPage: true })
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  }
})

test('提前失效、挽留和重置卡按实际覆盖分摊，不增加虚构额度', () => {
  const r = {
    purchase: { price: 60, days: 30, grace: 7, start: 100, last: 109, cards: 2, cardCost: 10 },
    cycles: [
      { plan: 'plus', points: 80 },
      { plan: 'plus', points: 60 },
    ],
    active: 7,
    today: 136,
  } as LifeReport
  expect(lifeStats(r)).toMatchObject({
    elapsed: 10,
    days: -20,
    work: 70,
    activeCost: 10,
    calendarCost: 7,
    shares: 1.4,
    shareCost: 50,
  })
  r.purchase!.last = null
  expect(lifeStats(r)).toMatchObject({ elapsed: 37, days: 7, deadline: 136 })
  expect(lifeStats({ ...r, quotaPartial: true }).shareCost).toBeNull()
  r.cycles[0].plan = 'pro'
  expect(lifeStats(r).shares).toBeNull()
})
test('成本卡顶部能直接保存，价格目录读取失败仍可保存采购价', async ({ page }) => {
  await mount(page)
  await page.evaluate(() => {
    const bridge = (window as any).codexProxyPlugin
    const request = bridge.request
    bridge.request = async (p: any) => {
      const res = await request(p)
      if (p.path === 'api/rates') {
        const data = JSON.parse(new TextDecoder().decode(res.body))
        data.catalog = null
        res.body = new TextEncoder().encode(JSON.stringify(data)).buffer
      }
      return res
    }
  })
  await page.getByRole('radio', { name: '设置', exact: true }).click()
  const cost = page
    .locator('section')
    .filter({ has: page.getByText('采购与共享', { exact: true }) })
    .last()
  await expect(cost.getByText(/目录不可用/)).toBeVisible()
  await cost.getByLabel('单号采购价', { exact: true }).fill('72')
  await cost.getByText('保存并冻结价格').click()
  await expect(cost.getByText('已保存价格版本 1')).toBeVisible()
  await cost.getByText('重新载入价格').click()
  await expect(cost.getByLabel('单号采购价', { exact: true })).toHaveValue('72')
})
test('账号周期编辑、实际消耗和窄屏', async ({ page }) => {
  await mount(page)
  await page.getByRole('radio', { name: '账号交付' }).click()
  await expect(page.getByText('Plus · 2.5 份')).toBeVisible()
  await expect(page.getByText('36', { exact: true })).toBeVisible()
  await expect(page.getByText('自动观测 2 个')).toBeVisible()
  await expect(page.getByText('利用率 ≥ 77.5%')).toBeVisible()
  await expect(page.getByText('未用 ≤ 0.9 份')).toBeVisible()
  await page.getByRole('combobox', { name: '查找采购账号' }).click()
  await expect(page.getByRole('option', { name: 'Relay' })).toHaveCount(0)
  await page.getByRole('option', { name: 'West' }).click()
  await page.getByRole('dialog').getByRole('button', { name: '关闭', exact: true }).click()
  expect(
    await page.evaluate(
      () => (window as any).calls.filter(([path]: any) => path === 'api/lifespan').length,
    ),
  ).toBe(1)
  await choose(page, '查找采购账号', 'West')
  await expect(page.getByRole('dialog')).toContainText('1.25 份')
  await page.getByText('修改价格', { exact: true }).click()
  await expect(page.getByRole('textbox', { name: '开始使用日', exact: true })).not.toHaveValue('')
  await page.getByRole('textbox', { name: '开始使用日', exact: true }).click()
  await page
    .getByRole('textbox', { name: '开始使用日', exact: true })
    .fill(new Date(t - 34 * 86400000).toISOString().slice(0, 10))
  await page.getByRole('textbox', { name: '开始使用日', exact: true }).press('Enter')
  await page.getByText('更多登记选项').click()
  await page.getByLabel('已用重置卡', { exact: true }).fill('2')
  await page.getByLabel('重置卡总费用', { exact: true }).fill('10')
  await page.getByText('保存账号周期').click()
  await expect(page.getByText('已保存账号周期')).toBeVisible()
  await expect(page.getByText('¥56.00', { exact: true })).toBeVisible()
  await page.screenshot({ path: '../.runtime/life21.png', fullPage: true })
  await page.setViewportSize({ width: 320, height: 850 })
  await page.getByText('编辑周期', { exact: true }).click()
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
})
test('额度趋势缺测断线、键盘定位、性能维度和套餐选择', async ({ page }) => {
  await mount(page)
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await page.getByRole('radio', { name: '趋势', exact: true }).click()
  await expect(page.locator('.trend-entry')).toHaveCount(3)
  const chart = page.getByRole('slider', { name: '逐小时趋势' })
  expect(await chart.locator('g path').first().getAttribute('d')).toMatch(/M.*M/)
  await chart.press('Home')
  await chart.press('ArrowRight')
  await expect(chart).toHaveAttribute('aria-valuenow', '1')
  await page.waitForTimeout(300)
  await page.screenshot({ path: '../.runtime/trends21.png', fullPage: true })
  await choose(page, '趋势时段', '近 24 小时')
  await expect(chart).toHaveAttribute('aria-valuemax', '23')
  await choose(page, '趋势类别', '请求性能')
  await expect(page.locator('.trend-entry').first()).toContainText('21 tok/s')
  await choose(page, '趋势指标', '耗时 P95')
  await expect(page.locator('.trend-entry').first()).toContainText('4.7 s')
  await choose(page, '趋势模型', 'sol')
  await expect(chart).toBeVisible()
  await page.locator('.trend-entry').first().getByRole('checkbox').press('Space')
  await expect(chart.locator('g')).toHaveCount(2)
  await page.setViewportSize({ width: 320, height: 850 })
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
})

test('零条 Token 计价仍展示 CPR 金额和原因，自动估算不改历史', async ({ page }) => {
  await mount(page)
  await page.evaluate(() => {
    const bridge = (window as any).codexProxyPlugin,
      request = bridge.request
    bridge.request = async (p: any) => {
      const res = await request(p)
      if (p.path === 'api/economics') {
        const auto = JSON.parse(new TextDecoder().decode(p.body)).estimate
        const data = JSON.parse(new TextDecoder().decode(res.body))
        data.groups = data.groups.slice(0, 1)
        Object.assign(data.groups[0].stats, {
          count: 2213,
          priced: 0,
          known: 1928,
          hosted: 289.14,
          reference: 0,
          base: 0,
          billed: 0,
          revenue: auto ? 43.371 : 0,
          resolved: auto ? 1928 : 0,
          fallback: auto ? 1928 : 0,
          substitute: auto ? 289.14 : 0,
        })
        data.reasons = auto ? { tokens: 2213 } : { history: 2213 }
        data.estimatedBefore = auto ? data.end - 100 : null
        res.body = new TextEncoder().encode(JSON.stringify(data)).buffer
      }
      return res
    }
  })
  await choose(page, '核算时段', '近 7 天')
  await expect(page.locator('.money-grid')).toContainText('$289.14')
  await expect(page.locator('.money-grid')).toContainText('¥43.37')
  await expect(page.locator('.money-grid')).not.toContainText('$0.00')
  await expect(page.locator('table')).toContainText('$289.14')
  await page.getByRole('button', { name: '计价详情' }).click()
  await expect(page.getByRole('dialog')).toContainText('Token 缺失或不一致')
  await expect(page.getByRole('dialog')).toContainText('0 / 1,928 / 285')
  await page.keyboard.press('Escape')
  await page.getByRole('radio', { name: '仅历史价' }).click()
  await expect(page.locator('.money-grid')).toContainText('$289.14')
  await expect(page.locator('.money-grid')).not.toContainText('¥43.37')
  await page.getByRole('button', { name: '计价详情' }).click()
  await expect(page.getByRole('dialog')).toContainText('早于首版价格')
})
test('自动观测按本地日期计跨度，跨约定周期不推断续费', () => {
  const r = {
    purchase: null,
    offset: 480,
    first: 15 * 3600000,
    last: 16 * 3600000,
    cycles: [],
    active: 2,
    defaults: [60, 30],
  } as unknown as LifeReport
  expect(lifeStats(r)).toMatchObject({ elapsed: 2, work: 60, calendarCost: 30, dailyRate: 2 })
  expect(lifeStats({ ...r, last: 31 * 86400000 })).toMatchObject({
    elapsed: 32,
    work: 60,
    dailyRate: 60 / 32,
  })
  expect(lifeStats({ ...r, first: null, last: null })).toMatchObject({ elapsed: null, work: null })
})

test('个人净支出与共享占比分开，空分母和缺价不补零', () => {
  const a = { ...stats, reference: 1000, billed: 200, revenue: 40 }
  expect(personal(a, 100, true)).toMatchObject({
    own: 800,
    net: 60,
    rate: 0.075,
    shared: 20,
    recovery: 40,
    grossRate: 0.1,
  })
  expect(personal({ ...a, billed: 0, revenue: 0 }, 100, true)).toMatchObject({
    net: 100,
    rate: 0.1,
    shared: 0,
  })
  expect(personal({ ...a, billed: 1000 }, 100, true).rate).toBeNull()
  expect(personal({ ...a, priced: 9, resolved: 1 }, 100, true)).toMatchObject({
    net: 60,
    rate: 0.075,
    shared: 20,
    pricedOnly: true,
  })
  expect(personal(a, 100, false).net).toBeNull()
  expect(personal({ ...a, priced: 9, resolved: 0 }, 100, true)).toMatchObject({
    net: null,
    rate: null,
  })
  expect(
    personal({ ...a, priced: 0, resolved: 10, reference: 0, billed: 0 }, 100, true).rate,
  ).toBeNull()
})
test('总览与自用核算共用读取，重算刷新缓存，不查询上游', async ({ page }) => {
  await mount(page)
  await expect(page.getByText('个人使用成本', { exact: true })).toBeVisible()
  await page.getByRole('radio', { name: '总览', exact: true }).click()
  const overview = page.locator('.pulse-grid')
  await expect(overview).toContainText('52.8')
  await expect(overview).toContainText('¥7.00')
  const calls = () =>
    page.evaluate(
      () =>
        (window as any).calls.filter(
          ([p, b]: any) => p === 'api/economics' && b.window === 'summary',
        ).length,
    )
  expect(await calls()).toBe(1)
  await page.getByRole('button', { name: '重新计算', exact: true }).click()
  await expect.poll(calls).toBe(2)
  expect(
    await page.evaluate(
      () => (window as any).calls.filter(([p]: any) => p === 'api/snapshot').length,
    ),
  ).toBe(1)
  await overview.getByRole('button', { name: /共享占比/ }).click()
  await expect(page.locator('.split-track')).toHaveAccessibleName('共享占比 83.3%')
  await expect(page.getByText(/停止共享后/)).toContainText('1.05×')
  expect(await calls()).toBe(2)
  expect(
    await page.evaluate(() => (window as any).calls.some(([p]: any) => p === 'api/refresh')),
  ).toBe(false)
  await page.getByRole('radio', { name: '总览', exact: true }).click()
  await page.setViewportSize({ width: 320, height: 860 })
  await expect(overview).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await page.getByRole('button', { name: '查看趋势' }).click()
  await choose(page, '趋势时段', '近 30 天')
  expect(
    await page.evaluate(() => (window as any).calls.some(([p]: any) => p === 'api/usage')),
  ).toBe(false)
  await expect(page.getByRole('slider', { name: '逐小时趋势' })).toHaveAttribute(
    'aria-valuemax',
    '719',
  )
  await choose(page, '趋势时段', '自定义日期')
  await expect(page.getByRole('slider', { name: '逐小时趋势' })).toHaveAttribute(
    'aria-valuemax',
    '167',
  )
})
test('全池日趋势在无数据时不伪造零，确认后才清空', async ({ page }) => {
  await mount(page)
  await page.evaluate(() => {
    const w = window as any
    const bridge = w.codexProxyPlugin,
      request = bridge.request
    bridge.request = async (p: any) => {
      const r = await request(p)
      if (p.path !== 'api/journal') return r
      const q = JSON.parse(new TextDecoder().decode(p.body))
      const d = JSON.parse(new TextDecoder().decode(r.body))
      if (q.action === 'enable') {
        d.data.enabled = true
        d.version = 1
        d.bytes = 1450
        d.updated = 2
        for (const i of [1, 3])
          d.data.days[d.today - i] = {
            count: 5,
            priced: 5,
            resolved: 0,
            cost: 100,
            reference: 1000,
            billed: 200,
            revenue: 40,
            version: 1,
            traffic: { requests: 5, speed: 25, cache: 80 },
          }
      }
      r.body = new TextEncoder().encode(JSON.stringify(d)).buffer
      return r
    }
  })
  await page.getByRole('radio', { name: '设置', exact: true }).click()
  await page.getByRole('radio', { name: '数据管理' }).click()
  await page.getByRole('button', { name: '开启自动补算' }).click()
  await expect(page.locator('.daily-chart')).toHaveCount(0)
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await page.getByRole('radio', { name: '趋势', exact: true }).click()
  await page.locator('summary').filter({ hasText: '全池日趋势' }).click()
  await expect(page.locator('.daily-chart circle')).toHaveCount(2)
  await expect(page.locator('.daily-chart g path')).toHaveCount(0)
  await expect(page.locator('table:visible')).toContainText('0.075×')
  await page.setViewportSize({ width: 320, height: 860 })
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await page.getByRole('radio', { name: '设置', exact: true }).click()
  await page.getByRole('button', { name: '清空每日汇总' }).click()
  await page.getByRole('button', { name: '取消', exact: true }).click()
  await expect(page.getByRole('button', { name: '清空每日汇总' })).toBeEnabled()
  await page.getByRole('button', { name: '清空每日汇总' }).click()
  await page.getByRole('button', { name: '清空', exact: true }).click()
  await expect(page.locator('.daily-chart')).toHaveCount(0)
  expect(
    await page.evaluate(
      () =>
        (window as any).calls.filter(([p, q]: any) => p === 'api/journal' && q.action === 'clear')
          .length,
    ),
  ).toBe(1)
})

test('不完整成本显示已知小计和缺口账号，不虚算净额', async ({ page }) => {
  await mount(page, {
    ...report,
    costs: { a: 14, b: null },
    participation: { a: [14, 86400000], b: [2, 3600000] },
  })
  await expect(page.locator('.finance-grid')).toContainText('¥16.00')
  await expect(page.locator('.finance-grid')).toContainText('已知期间成本')
  await page.getByText('检查成本缺口').click()
  await expect(page.locator('details[open]')).toContainText('West · 已覆盖 1 小时')
  await page.screenshot({ path: '../.runtime/cost24.png', fullPage: true })
})

test('一天参与成本在 24 小时和七天视图保持一致，观测时段价格优先', () => {
  const sample = {
    ...report.samples[3],
    stats: { ...report.samples[3].stats, points: 5, reference: 12.7675 },
  }
  const r: Report = {
    ...report,
    costs: { b: 2 },
    participation: { b: [2, 86400000] },
    samples: [sample],
  }
  for (const days of [1, 7]) expect(efficiency({ ...r, days }, 85)[0].unit).toBeCloseTo(0.064502, 6)
  expect(efficiency({ ...r, participation: { b: [2, 0] } }, 85)[0].unit).toBeNull()
  sample.stats.cost = 1.4
  expect(efficiency(r, 85)[0].unit).toBeCloseTo(0.129004, 6)
  sample.stats.costGap = true
  expect(efficiency(r, 85)[0].unit).toBeNull()
})
test('混合区间组成与已计价金额对齐，未匹配记录仅计入全部分布', async ({ page }) => {
  const r = structuredClone(report)
  r.groups[0].stats.count = r.groups[0].stats.priced = 150
  r.groups[1].stats.count = r.groups[1].stats.priced = 40
  r.samples[3].stats = {
    ...r.samples[3].stats,
    parts: {
      astra: { count: 10, input: 30000, cached: 25000, output: 8000, reference: 8, base: 6 },
      sol: { count: 5, input: 6000, cached: 3000, output: 900, reference: 2, base: 1 },
    },
  }
  expect(distribution(r, 'plus').map((m) => m.share)).toEqual([80, 20])
  expect(distribution(r)[0].coverage).toBeCloseTo((100 * 130) / 150)
  expect(distribution(r, 'pro')).toEqual([])
  expect(efficiency(r, 85).find((m) => m.model === 'astra')?.traffic?.count).toBe(150)
  expect(efficiency(r, 85).find((m) => m.model === null)?.traffic).toBeNull()
  r.costs = { a: 2, b: 1 }
  r.participation = { a: [2, 86400000], b: [1, 86400000] }
  r.samples[3].stats.cost = 0.42
  await mount(page, r)
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await choose(page, '分析内容', '模型用量与效率')
  await page.getByRole('button', { name: '混合模型' }).click()
  const details = page.locator('.distribution').first()
  await expect(details).toContainText('10 条 · 66.7%')
  await expect(details).toContainText('$8.00 · 80%')
  await expect(page.locator('.distribution').last()).toContainText('86.7%')
  await expect(page.locator('.estimate-note')).toContainText('样本较少')
  await page.screenshot({ path: '../.runtime/mixed25.png', fullPage: true })
  await page.setViewportSize({ width: 320, height: 850 })
  await page.emulateMedia({ colorScheme: 'dark' })
  await page.reload()
  await page.getByRole('radio', { name: '订阅', exact: true }).click()
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await choose(page, '分析内容', '模型用量与效率')
  await page.getByRole('button', { name: '混合模型' }).click()
  await expect(details).toContainText('$8.00')
  await page.screenshot({ path: '../.runtime/mobile25.png', fullPage: true })
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
})
test('交付按批获取，切换和自动快照复用，重算强制更新，批量失败退回逐号', async ({ page }) => {
  await page.clock.install()
  await mount(page)
  const delivery = page.getByRole('radio', { name: '账号交付' })
  const calls = () =>
    page.evaluate(() => (window as any).calls.filter(([p]: any) => p === 'api/lifespan').length)
  await delivery.click()
  await expect(page.getByText('$1,040.00')).toBeVisible()
  await page.getByRole('radio', { name: '成本与额度' }).click()
  await expect(page.locator('.split-track')).toBeVisible()
  await page.screenshot({ path: '../.runtime/finance25.png', fullPage: true })
  await delivery.click()
  await page.clock.fastForward(185000)
  await expect(page.getByText('自动观测 2 个')).toBeVisible()
  expect(await calls()).toBe(1)
  await page.clock.fastForward(610000)
  await expect.poll(calls).toBe(2)
  await page.evaluate(() => {
    ;(window as any).failBatch = true
  })
  await page.getByRole('button', { name: '重新计算', exact: true }).click()
  await expect.poll(calls).toBe(5)
  await expect(page.getByText('自动观测 2 个')).toBeVisible()
  await page.screenshot({ path: '../.runtime/delivery25.png', fullPage: true })
})

test('固定频率复用默认趋势，弹窗暂停，按需模式停止预读且不查询上游', async ({ page }) => {
  await page.clock.install({ time: new Date(t) })
  await mount(page)
  await expect(page.locator('.money-grid')).toBeVisible()
  const menu = page.getByRole('button', { name: '更新与更多' })
  const reads = () =>
    page.evaluate(() => (window as any).calls.filter(([p]: any) => p === 'api/trends').length)
  await menu.click()
  await choose(page, '快照刷新频率', '仅手动刷新')
  await choose(page, '报表重算频率', '每 1 分钟')
  await page.clock.runFor(6000)
  expect(await reads()).toBe(0)
  await page.keyboard.press('Escape')
  await page.clock.runFor(6500)
  await expect.poll(reads).toBe(1)
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await page.getByRole('radio', { name: '趋势', exact: true }).click()
  await page.clock.runFor(500)
  expect(await reads()).toBe(1)
  await page.clock.fastForward(65000)
  await page.clock.runFor(800)
  await expect.poll(reads).toBe(2)
  await menu.click()
  await choose(page, '报表重算频率', '按需计算')
  await page.keyboard.press('Escape')
  await page.clock.fastForward(125000)
  await page.clock.runFor(800)
  expect(await reads()).toBe(2)
  expect(
    await page.evaluate(() => (window as any).calls.some(([p]: any) => p === 'api/refresh')),
  ).toBe(false)
})

test('历史采购和补贴独立核对，公共开销与历史补贴各计一次', () => {
  const history = {
    ...report,
    retiredCost: 32,
    retiredCount: 1,
    commonCost: 0.5,
    retiredUsageGap: true,
  }
  expect(economics(history, false)).toMatchObject({
    cost: 53.5,
    knownCost: 53.5,
    net: 39.5,
    rate: null,
  })
  expect(economics({ ...history, retiredRevenueGap: true }, false)).toMatchObject({
    cost: 53.5,
    knownCost: 53.5,
    net: null,
  })
  expect(
    economics({ ...history, retiredGap: true, retiredRevenueGap: false }, false),
  ).toMatchObject({ cost: null, net: null, knownCost: 53.5, revenueReady: true })
  expect(economics({ ...history, past: stats, retiredUsageGap: false }, false).net).toBe(25.5)
  expect(economics(history, true).knownCost).toBeNull()
})

test('已关联原号仅缺历史补贴时保留成本和可见净额，不要求再次登记', async ({ page }) => {
  await mount(page, {
    ...report,
    retiredCount: 1,
    retiredCost: 0.15,
    retiredUsageGap: true,
    retiredRevenueGap: true,
    gaps: [
      {
        suffix: '4c53b4',
        cost: 0.15,
        missing: false,
        linked: true,
        shared: true,
        from: t - 86400000,
        to: t - 22 * 3600000,
      },
    ],
    calendar: [
      {
        day: 20100,
        regular: 2,
        adjustment: 0,
        fixed: 0,
        credit: null,
        net: null,
        estimatedNet: 1.5,
      },
      { day: 20101, regular: 2, adjustment: 0, fixed: 0, credit: 0, net: 2 },
    ],
  })
  const audit = page.locator('.audit')
  await audit.locator('summary').click()
  await expect(audit).toContainText('已关联补号')
  await expect(audit).toContainText('期间成本 ¥0.15')
  await expect(audit.getByRole('button')).toHaveCount(0)
  const grid = page.locator('.finance-grid')
  await expect(grid).toContainText('¥21.15')
  await expect(grid).toContainText('已知共享补贴')
  await expect(grid).toContainText('估算净支出¥7.15')
  await page.screenshot({ path: '../.runtime/subsidy40.png', animations: 'disabled' })
  const calendar = page.locator('details').filter({ hasText: '本地自然日收支' })
  await calendar.locator('summary').click()
  await expect(calendar).toContainText('估算净支出 ¥1.50')
  await expect(calendar).toContainText('净支出 ¥2.00')
  await page.getByRole('radio', { name: '总览', exact: true }).click()
  await expect(page.locator('.tile.highlight')).toContainText('估算净支出')
  await expect(page.locator('.tile.highlight')).toContainText('¥7.15')
  await page.getByRole('button', { name: '自用倍率 ≈0.3575×', exact: true }).click()
  await audit.locator('summary').click()
  await expect(audit).toContainText('尾号 4c53b4')
})

test('真实采购缺口仍可补录，不能当作零成本', async ({ page }) => {
  await mount(page, {
    ...report,
    retiredCount: 1,
    retiredGap: true,
    retiredRevenueGap: true,
    gaps: [{ suffix: '4c53b4', cost: 0, missing: true, shared: true, from: t - 86400000, to: t }],
  })
  const audit = page.locator('.audit')
  await audit.locator('summary').click()
  await expect(audit).toContainText('缺采购价或起算日')
  await expect(audit.getByRole('button', { name: '核对采购资料' })).toBeVisible()
  await expect(page.locator('.finance-grid')).not.toContainText('估算净支出')
})

test('历史缺口仅提供单独估算，不掩盖扫描失败、缺价、未计价共享请求', () => {
  const h = { ...report, retiredUsageGap: true, retiredRevenueGap: true, retiredCost: 0.15 }
  expect(economics(h, false)).toMatchObject({
    net: null,
    profit: null,
    estimatedNet: expect.closeTo(7.15),
    rate: null,
    revenueReady: false,
  })
  expect(economics({ ...h, past: stats }, false).estimatedNet).toBeCloseTo(-6.85)
  expect(economics({ ...h, groups: [] }, false).estimatedNet).toBeCloseTo(21.15)
  expect(economics(h, true).estimatedNet).toBeNull()
  for (const override of [
    { partial: true },
    { version: null },
    { missingProfiles: 1 },
    { retiredGap: true },
    { past: { ...stats, priced: 0 } },
  ]) {
    expect(economics({ ...h, ...override }, false).estimatedNet).toBeNull()
  }
})

test('离池单号旧价留在历史，保存时只提交当前名单', async ({ page }) => {
  await mount(page)
  await page.evaluate(() => {
    const bridge = (window as any).codexProxyPlugin
    const request = bridge.request
    bridge.request = async (arg: any) => {
      const response = await request(arg)
      if (arg.path === 'api/rates' && !JSON.parse(new TextDecoder().decode(arg.body)).config) {
        const r = JSON.parse(new TextDecoder().decode(response.body))
        r.versions = [
          {
            at: Date.now(),
            saved: Date.now(),
            members: ['old'],
            book: 0,
            config: {
              purchase: { price: 60, days: 30 },
              overrides: { old: { price: 32, days: 24 } },
              billed: [],
              manual: [],
              fixed: 0,
              risk: 0,
              sale: 0,
            },
          },
        ]
        response.body = new TextEncoder().encode(JSON.stringify(r)).buffer
      }
      return response
    }
  })
  await page.getByRole('radio', { name: '设置', exact: true }).click()
  await expect(page.getByText(/已离池 1 个/)).toBeVisible()
  await page.getByText(/单号定价 · 1 个/).click()
  await expect(page.locator('.history-rate')).toContainText('¥32.00')
  await page.getByRole('button', { name: '保存并冻结价格' }).click()
  await expect(page.getByText('已保存价格版本 1')).toBeVisible()
  const saved = await page.evaluate(
    () => (window as any).calls.find(([path, b]: any) => path === 'api/rates' && b.config)[1],
  )
  expect(saved.config.overrides).toEqual({})
})

test('历史窄窗口区分可见净支出与确定缺失', async ({ page }) => {
  const r = { ...report, visibleHistory: true }
  expect(economics(r, false).complete).toBe(false)
  expect(economics(r, false).net).toBe(7)
  expect(economics({ ...r, retiredRevenueGap: true }, false).net).toBeNull()
  await mount(page, r)
  await expect(page.locator('.money-grid')).toContainText('估算净支出')
  await expect(page.getByText('按可见记录估算')).toBeVisible()
})

test('历史缺口保留已计价倍率和零抵扣，总览与订阅按同一数据展示', async ({ page }) => {
  const h = {
    ...report,
    costs: { a: 19.58, b: 0 },
    retiredCount: 1,
    retiredCost: 0.15,
    retiredUsageGap: true,
    retiredRevenueGap: true,
    gaps: [
      {
        suffix: '4c53b4',
        linked: true,
        missing: false,
        shared: true,
        cost: 0.15,
        from: t - 86400000,
        to: t - 22 * 3600000,
      },
    ],
    groups: [
      {
        ...report.groups[1],
        stats: {
          ...stats,
          reference: 880.77,
          hosted: 880.77,
          count: 6730,
          priced: 6541,
          known: 6541,
          resolved: 189,
          billed: 0,
          revenue: 0,
        },
      },
    ],
  }
  await page.setViewportSize({ width: 1440, height: 840 })
  await mount(page, h)
  const grid = page.locator('.finance-grid')
  await expect(grid).toContainText('全池倍率 ≈0.0224×')
  await expect(grid).toContainText('自用倍率 ≈0.0224×')
  await expect(grid).toContainText('已知抵扣 0%')
  await expect(grid).not.toContainText('—')
  await expect(page.locator('.split-track')).toHaveAccessibleName('已计价共享占比 0%')
  await grid.screenshot({ path: '../.runtime/ratios41.png', animations: 'disabled' })
  await page.getByRole('radio', { name: '总览', exact: true }).click()
  const overview = page.locator('.pulse-grid')
  await expect(overview).toContainText('自用倍率 ≈0.0224×')
  await expect(overview).toContainText('已计价共享占比 0%')
  await overview.screenshot({ path: '../.runtime/overview41.png', animations: 'disabled' })
  await overview.getByRole('button', { name: /共享占比/ }).click()
  await expect(page.locator('.split-track')).toBeVisible()
})
test('按可见记录区分共享用量和补贴，零分母与未定价补贴不补零', () => {
  const h = { ...report, retiredUsageGap: true, retiredRevenueGap: true }
  const visible = economics(h, false).visible
  expect(visible).toMatchObject({
    rate: 0.35,
    grossRate: 0.175,
    recovery: expect.closeTo((100 * 14) / 21),
    shared: expect.closeTo((100 * 100) / 120),
  })
  const group = { ...report.groups[0], stats: { ...stats, revenue: 0 } }
  expect(economics({ ...h, groups: [group] }, false).visible).toMatchObject({
    recovery: 0,
    rate: null,
    shared: 100,
  })
  expect(economics({ ...h, costs: { a: 0, b: 0 } }, false).visible.recovery).toBeNull()
  expect(economics({ ...h, groups: [] }, false).visible).toMatchObject({
    rate: null,
    shared: null,
    grossRate: null,
  })
  expect(economics({ ...h, past: { ...stats, priced: 9 } }, false).visible).toMatchObject({
    rate: null,
    recovery: null,
    net: null,
  })
  for (const flags of [{ partial: true }, { missingProfiles: 1 }, { version: null }]) {
    expect(economics({ ...h, ...flags }, false).visible).toMatchObject({
      rate: null,
      shared: null,
      grossRate: null,
      recovery: null,
    })
  }
})
