import { test, expect, type Page } from '@playwright/test'
import { inspect, summarize, hour, forecast, type Row } from '../metrics'
const t = Date.now()
const fixture: Row[] = [
  [6, 170, 74, 4200],
  [67, 245, 38, 5700],
  [0, 32, 56, 7200],
  [83, 15, 0, 1260],
  [null, null, 90, 8600],
  [null, null, 62, 3300],
  [null, null, 0, 110],
  [0, 10, 0, 85],
  [100, 200, 100, 6000],
].map(([s, sr, w, wr], i) => {
  const id = 'ABCDEFGHI'[i],
    plan = i === 5 ? 'pro_100' : i === 6 ? 'pro_200' : 'plus'
  const window = (left: number, minutes: number, seconds: number) => ({
    key: 'codex:' + seconds + 's',
    window_seconds: seconds,
    used_percent: 100 - left,
    reset_at_ms: t + minutes * 60000,
    limit_reached: left === 0,
  })
  const history = {
    partial: false,
    gaps: 0,
    rollbacks: 0,
    latest: { observed_at_ms: t, plan_type: plan },
    ends: [],
    increases: [],
  }
  return {
    id,
    name: '账号 ' + id,
    enabled: i !== 8,
    quota: {
      observed: t,
      limited: false,
      windows: [window(w!, wr!, 604800), ...(s === null ? [] : [window(s, sr!, 18000)])],
    },
    week: history,
    short: history,
  }
})
test('混合池与 Key 范围使用同档位覆盖及最后限制', () => {
  for (const [scope, states, shares, coverage, minutes] of [
    ['ABCDEFGHI', ['ABF', 'CDGH', 'E', 'I'], [1.56, 2.58], [5, 6], 32],
    ['AADEFH', ['AF', 'DH', 'E', ''], [0.89, 1.64], [3, 4], 85],
  ] as const) {
    const rows = fixture.filter((a) => scope.includes(a.id)).map((a) => inspect(a, t))
    expect(
      ['有余量', '受限', '待确认', '停用'].map((state) =>
        rows
          .filter((a) => a.state === state)
          .map((a) => a.row.id)
          .join(''),
      ),
    ).toEqual(states)
    const plus = rows.filter((a) => a.plan === 'plus'),
      short = summarize(plus, 'short', t)
    expect(short.shares).toBeCloseTo(shares[0])
    expect(summarize(plus, 'week', t).shares).toBeCloseTo(shares[1])
    expect([short.known, short.applicable]).toEqual(coverage)
    expect(Math.min(...rows.map((a) => a.recovery ?? Infinity))).toBe(t + minutes * 60000)
    expect(rows.find((a) => a.row.id === 'F')?.short.applies).toBe(false)
  }
  expect(inspect(fixture[5], t + 31 * 60000).state).toBe('待确认')
  expect(inspect(fixture[2], t + 33 * 60000).short.reason).toBe('重置待确认')
  const row = structuredClone(fixture[2])
  row.quota!.observed = t + 34 * 60000
  Object.assign(row.quota!.windows[1], {
    reset_at_ms: t + 333 * 60000,
    limit_reached: false,
    used_percent: 1,
  })
  expect(inspect(row, t + 34 * 60000).state).toBe('有余量')
})
test('新鲜度边界、冲突、分桶及顶层限制', () => {
  const a = structuredClone(fixture[0])
  expect(inspect(a, t + hour / 2).short.left).toBe(6)
  expect(inspect(a, t + hour / 2 + 1).short.left).toBeNull()
  expect(inspect(a, t + 24 * hour).week.left).toBe(74)
  expect(inspect(a, t + 24 * hour + 1).week.left).toBeNull()
  expect(inspect(a, t - 1).short.reason).toBe('未来观测')
  a.quota!.limited = true
  expect(inspect(a, t).anonymous).toBeTruthy()
  a.quota!.windows.push({ ...a.quota!.windows[1], key: 'model:18000s' })
  expect(inspect(a, t).short.left).toBe(6)
  a.quota!.windows.push(a.quota!.windows[1])
  expect(inspect(a, t).short.reason).toBe('重复窗口')
})
test('短窗只补给一次，缺少配对降级', () => {
  const row = structuredClone(fixture[0])
  expect(forecast([inspect(row, t)], t, 24, 'normal', 1).points).toHaveLength(0)
  row.week!.increases = Array.from({ length: 4 }, (_, i) => [
    t - (13 - i * 4) * hour,
    10,
    4 * hour,
    'plus',
  ])
  row.short = { ...row.week!, increases: row.week!.increases.map(([t, _, d, p]) => [t, 40, d, p]) }
  const f = forecast([inspect(row, t)], t, 24, 'normal', 1)
  expect(f.dual).toBe(true)
  expect(f.points.at(-1)!.gap).toBeGreaterThan(0)
  row.short.increases = []
  expect(forecast([inspect(row, t)], t, 24, 'normal', 1).dual).toBe(false)
})
async function mount(page: Page, n = 9) {
  await page.addInitScript(
    ({ fixture, n, t }) => {
      const rows = Array.from({ length: n }, (_, i) =>
        i < 9 ? fixture[i] : { ...fixture[0], id: String(i) },
      )
      const calls: any[] = []
      ;(window as any).calls = calls
      ;(window as any).codexProxyPlugin = {
        request: async (input: any) => {
          const body = JSON.parse(new TextDecoder().decode(input.body))
          calls.push([input.path, body])
          const response = (data: any) => ({
            status: 200,
            body: new TextEncoder().encode(JSON.stringify(data)).buffer,
          })
          if (input.path === 'api/usage') {
            const total = {
              requests: 4,
              counted: 4,
              comparable: 2,
              unknown: 1,
              invalid: 1,
              failed: 0,
              recovered: 1,
              knownInput: 450010,
              input: 400000,
              cached: 215000,
            }
            const detail = { key: 'slow', model: 'mock', account: 'B', transport: 'ws' }
            return response({
              total,
              unique: 5,
              duplicates: 1,
              nativeRequests: 4,
              end: t,
              hours: { 23: total },
              groups: [{ ...detail, size: 3, counts: total }],
              anomalyCount: 1,
              anomalies: [{ ...detail, time: t - 50, input: 300000, cached: 120000, recovered: false }],
            })
          }
          if (input.path === 'api/refresh')
            return response({
              results: Object.fromEntries(
                body.accountIds.map((id: string) => [
                  id,
                  id === 'A' && calls.filter((c) => c[0] === 'api/refresh').length === 1
                    ? 'failed'
                    : 'updated',
                ]),
              ),
            })
          if (input.path === 'api/history')
            return response({ rows: rows.filter((r) => body.ids.includes(r.id)) })
          if (body.clientKeyId === 'slow') await new Promise((r) => setTimeout(r, 350))
          const selected = body.clientKeyId ? rows.filter((a) => 'ADEFH'.includes(a.id)) : rows
          return response({ end: t, keys: [{ id: 'slow', name: '业务' }], rows: selected, next: null })
        },
      }
    },
    { fixture, n, t },
  )
  await page.goto('/')
  await expect(page.getByRole('status')).toContainText(n + ' / ' + n)
}
test('窄屏与焦点返回，预演和读取无消费，失败项单独重试', async ({ page }) => {
  await mount(page)
  for (const width of [1440, 390, 320]) {
    await page.setViewportSize({ width, height: 800 })
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy()
  }
  const limited = page.getByRole('button', { name: /^受限/ }).first()
  await limited.click()
  await expect(page.getByRole('dialog')).toContainText('账号 H')
  await page.keyboard.press('Escape')
  await expect(limited).toBeFocused()
  await page.getByLabel('情景').selectOption('custom')
  await page.getByText('策略预演').click()
  await page.getByRole('checkbox').first().check()
  await page.getByText('导出统计摘要').click()
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: '重新读取', exact: true }).click()
  expect(
    await page.evaluate(() =>
      (window as any).calls.every(([p]: string[]) => ['api/snapshot', 'api/history'].includes(p)),
    ),
  ).toBe(true)
  await page.getByRole('button', { name: /查询额度/ }).click()
  await page.getByText('重试失败项').click()
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window as any).calls
          .filter(([p]: string[]) => p === 'api/refresh')
          .map((c: any) => c[1].accountIds),
      ),
    )
    .toEqual([['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H'], ['A']])
})
test('迟到范围不覆盖当前快照', async ({ page }) => {
  await mount(page)
  await page.getByLabel('账号范围').selectOption('slow')
  await page.getByLabel('账号范围').selectOption('')
  await page.waitForTimeout(550)
  await expect(page.getByRole('status')).toContainText('9 / 9')
})
for (const n of [0, 1, 400])
  test('账号数量 ' + n, async ({ page }) => {
    await mount(page, n)
    if (n <= 1) await expect(page.getByLabel('套餐')).toHaveCount(0)
    if (n === 0) await expect(page.getByText('范围内暂无启用账号')).toBeVisible()
  })

test('按可比输入加权，恢复不推断切换', async ({ page }) => {
  await mount(page)
  await page.getByRole('button', { name: '分析', exact: true }).click()
  await expect(page.getByText('53.75%', { exact: true })).toBeVisible()
  await expect(page.getByText('185,000', { exact: true })).toBeVisible()
  await expect(page.getByText(/唯一记录 5 · 重复 1/)).toBeVisible()
  await page.getByLabel('统计维度').selectOption('transport')
  await expect(page.getByText('ws', { exact: true })).toBeVisible()
  await page.getByRole('button', { name: /40%/ }).click()
  await expect(page.getByRole('dialog')).toContainText('无法关联换号')
})

test('读取失败保留时间，权限冲突清除旧范围', async ({ page }) => {
  await mount(page)
  await page.evaluate(() => {
    let response = 502
    ;(window as any).codexProxyPlugin.request = async () => {
      const status = response
      response = 409
      return { status, body: new TextEncoder().encode('{}').buffer }
    }
  })
  await page.getByRole('button', { name: '重新读取', exact: true }).click()
  await expect(page.getByText(/读取未完成/)).toBeVisible()
  await page.getByRole('button', { name: /待确认 ↗/ }).click()
  await expect(page.getByRole('dialog')).toContainText('读取失败 · 旧值')
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: '重新读取', exact: true }).click()
  await expect(page.getByRole('status')).toContainText('0 / 0')
})
