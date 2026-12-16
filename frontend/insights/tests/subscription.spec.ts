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
