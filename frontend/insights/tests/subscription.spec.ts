import { lifeStats, type LifeReport } from '../lifespan'
import { test, expect, type Page } from '@playwright/test'
import { economics, efficiency, type Report, type Amounts } from '../economics'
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
  expect(d.profit).toBe(-7)
  expect(d.keys.map((k) => k.cost)).toEqual([11.2, 2.8])
  expect(d.all.billed).toBe(100)
  expect(economics(report, true).profit).toBeNull()
  expect(economics({ ...report, partial: true }, false).cost).toBeNull()
  const missing = structuredClone(report)
  missing.groups[0].stats.priced = 9
  expect(economics(missing, false).profit).toBeNull()
  expect(economics(missing, false).cost).toBe(21)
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
async function mount(page: Page) {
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
            case 'api/lifespan': {
              if (body.purchase) {
                period = body.purchase
                return respond({ saved: 1 })
              }
              const today = Math.floor((t + body.offset * 60000) / 86400000)
              return respond({
                id: body.id,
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
                cycles: [
                  { points: 70, plan: 'plus', reset: t - 604800000 },
                  { points: 55, plan: 'plus', reset: t + 604800000 },
                ],
                early: 1,
                gaps: 1,
                rollbacks: 0,
              })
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
    { report, t },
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
  await expect(page.locator('.money-grid')).toContainText('−¥7.00')
  await page.getByText('导出统计摘要').click()
  const exported = JSON.parse(await page.getByLabel('可复制的统计摘要').inputValue())
  expect(exported.subscription).toMatchObject({ costCNY: 21, revenueCNY: 14, profitCNY: -7 })
  expect(JSON.stringify(exported)).not.toContain('shared')
  await page.keyboard.press('Escape')
  await page.getByRole('radio', { name: '业务 Key' }).click()
  await expect(page.locator('table')).toContainText('¥11.20')
  await page.getByRole('radio', { name: '模型', exact: true }).click()
  await expect(page.locator('table')).toContainText('astra')
  await page.getByRole('radio', { name: '资源效率' }).click()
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
          ['api/views', 'api/snapshot', 'api/history', 'api/economics'].includes(x),
        ),
    ),
  ).toBe(true)
})
test('保存成本、单独采购价、收费 Key 和分析价格，冲突保留输入', async ({ page }) => {
  await mount(page)
  await page.getByRole('radio', { name: '成本设置' }).click()
  await page.getByLabel('单号采购价', { exact: true }).fill('60')
  await page.getByLabel('收费单价', { exact: true }).fill('0.14')
  await page.getByRole('combobox', { name: '收费 Key' }).click()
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
    ['订阅经济性', '订阅收支'],
    ['资源效率', '查看 1 个账号'],
    ['成本设置', '保存并冻结价格'],
  ]) {
    await page.getByRole('radio', { name, exact: true }).click()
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
  await page.getByRole('radio', { name: '成本设置' }).click()
  const cost = page
    .locator('section')
    .filter({ has: page.getByText('成本与收费', { exact: true }) })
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
  await page.getByRole('radio', { name: '账号周期' }).click()
  await expect(page.getByText('Plus · 2.5 份')).toBeVisible()
  await expect(page.getByText('36', { exact: true })).toBeVisible()
  await expect(page.getByText('自动观测 2 个')).toBeVisible()
  await expect(page.locator('table')).not.toContainText('Relay')
  await page.getByLabel('搜索周期账号').fill('West')
  await expect(page.locator('table')).not.toContainText('North')
  await page.getByRole('button', { name: 'West', exact: true }).click()
  await page.getByRole('dialog').getByRole('button', { name: '关闭', exact: true }).click()
  await expect(page.getByLabel('搜索周期账号')).toHaveValue('West')
  expect(
    await page.evaluate(
      () => (window as any).calls.filter(([path]: any) => path === 'api/lifespan').length,
    ),
  ).toBe(2)
  await page.getByRole('button', { name: 'West', exact: true }).click()
  await expect(page.getByRole('dialog')).toContainText('1.25 份')
  await page.getByText('登记周期', { exact: true }).click()
  await expect(page.getByRole('textbox', { name: '开始使用日', exact: true })).not.toHaveValue('')
  await page.getByRole('textbox', { name: '开始使用日', exact: true }).click()
  await page
    .getByRole('textbox', { name: '开始使用日', exact: true })
    .fill(new Date(t - 34 * 86400000).toISOString().slice(0, 10))
  await page.getByRole('textbox', { name: '开始使用日', exact: true }).press('Enter')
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
  expect(lifeStats(r)).toMatchObject({ elapsed: 2, work: 60, calendarCost: 30 })
  expect(lifeStats({ ...r, last: 31 * 86400000 })).toMatchObject({ elapsed: 32, work: null })
  expect(lifeStats({ ...r, first: null, last: null })).toMatchObject({ elapsed: null, work: null })
})
