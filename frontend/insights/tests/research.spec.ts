import { test, expect } from '@playwright/test'
import { compareModels, measured, type ResearchReport, type Sample } from '../research'
async function choose(page: import('@playwright/test').Page, name: string, option: string) {
  await page.getByRole('combobox', { name, exact: true }).click()
  await page.getByRole('option', { name: option, exact: true }).click()
}

const end = Date.now()
function sample(points: number, current: number): Sample {
  return {
    points,
    current,
    historical: current * 1.25,
    records: 10,
    priced: 10,
    archived: 10,
    blocks: 3,
    tokens: [20000, 50000, 500, 3000],
  }
}
const report: ResearchReport = {
  start: end - 14 * 86400000,
  end,
  days: 14,
  window: 'week',
  version: 4,
  partial: false,
  missing: 0,
  skipped: 0,
  total: 56,
  mixed: 12,
  invalid: 4,
  groups: [
    { index: 0, plan: 'plus', model: 'astra', tier: 'standard', count: 37 },
    { index: 1, plan: 'plus', model: 'astra', tier: 'fast', count: 19 },
  ],
  rows: [
    [0, 0, 0, sample(10, 20)],
    [0, 0, 1, sample(5, 12)],
    [0, 1, 1, sample(15, 90)],
    [1, 0, 0, { ...sample(9, 0), priced: 0, archived: 0 }],
  ],
  cycles: [
    [0, sample(10, 20)],
    [0, sample(5, 12)],
    [0, sample(15, 90)],
  ],
}

test('同账号对比排除新加入的账号，周期中位数与全池加权值分列', () => {
  const [normal, fast] = compareModels(report, 'current')
  expect(normal.accounts).toBe(2)
  expect(normal.amount).toBeCloseTo((100 * 122) / 30)
  expect(normal.pairs).toBe(1)
  expect(normal.change).toBeCloseTo(20)
  expect(normal.cycles).toEqual({ count: 3, median: 240, low: 220, high: 420 })
  expect(fast.amount).toBeNull()
  expect(compareModels(report, 'read')[1].amount).toBeCloseTo(50000 / 9)
})
test('没有历史价格的观测仍支持基准价和四种 Token 口径，不对小样本外推', () => {
  const v = { ...sample(10, 12), archived: 9 }
  expect(measured(v, 'historical')).toBeNull()
  expect(measured(v, 'current')).toBe(120)
  expect(measured(v, 'input')).toBe(2000)
  expect(measured(v, 'write')).toBe(50)
  expect(measured(v, 'output')).toBe(300)
  expect(measured(sample(4, 1), 'output')).toBeNull()
  expect(measured(sample(8, 0), 'current')).toBe(0)
})
test('模型对比按需读取，切换指标不重查，5H 窗口与窄屏可用', async ({ page }) => {
  await page.addInitScript(
    ({ report, end }) => {
      const calls: string[] = []
      ;(window as any).researchCalls = calls
      ;(window as any).codexProxyPlugin = {
        request: async (input: any) => {
          const body = JSON.parse(new TextDecoder().decode(input.body))
          const send = (v: unknown) => ({
            status: 200,
            body: new TextEncoder().encode(JSON.stringify(v)).buffer,
          })
          const rows = ['a', 'b'].map((id) => ({
            id,
            name: id,
            enabled: true,
            groups: [],
            quota: null,
            profile: { auth: 'oauth', plan: 'plus', state: 'active' },
          }))
          switch (input.path) {
            case 'api/snapshot':
              return send({ instance: 'local', end, rows, keys: [], next: null })
            case 'api/views':
              return send({ items: [], version: null })
            case 'api/history':
              return send({
                rows: rows.map(({ id }) => ({
                  id,
                  week: { increases: [], ends: [] },
                  short: { increases: [], ends: [] },
                })),
              })
            case 'api/journal':
              return send({ data: { days: {}, enabled: false }, today: 0 })
            case 'api/research':
              calls.push(body.window)
              return send({ ...report, window: body.window })
            default:
              return { status: 502, body: new TextEncoder().encode('{}').buffer }
          }
        },
      }
    },
    { report, end },
  )
  await page.goto('/')
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  const reads = () => page.evaluate(() => (window as any).researchCalls)
  expect(await reads()).toEqual([])
  await page.getByRole('radio', { name: '用量', exact: true }).click()
  await choose(page, '分析内容', '模型用量与效率')
  expect(await reads()).toEqual([])
  await page.getByText(/长期模型对比 ·/).click()
  const panel = page.locator('.research')
  await expect(panel).toContainText('中位数 $240.00')
  await expect(panel).toContainText('1 个可比账号')
  await page.screenshot({ path: '../.runtime/research27.png', fullPage: true })
  await page.getByRole('combobox', { name: '容量指标' }).click()
  await page.getByRole('option', { name: '输出 / 点', exact: true }).click()
  await panel.getByRole('button', { name: /快速/ }).click()
  await expect(panel).toContainText('333.33')
  expect(await reads()).toEqual(['week'])
  await page.getByRole('radio', { name: '5H 额度', exact: true }).click()
  await expect.poll(reads).toEqual(['week', 'short'])
  await expect(panel).toContainText('独立归因')
  await page.setViewportSize({ width: 320, height: 850 })
  await page.screenshot({ path: '../.runtime/research-mobile27.png', fullPage: true })
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1)).toBe(
    true,
  )
})
