import { consumption, limits, effectiveTotals } from '../limits'
import { reconcile, deferredCheck, needsCheck } from '../refresh'
import { test, expect, type Page } from '@playwright/test'
import { series, profiles, requestWindow } from '../portfolio'
import { inspect, summarize, hour, forecast, type Row } from '../metrics'
async function choose(page: Page, label: string, option: string) {
  if (label === '预测范围') return page.getByLabel(label).getByText(option, { exact: true }).click()
  await page.getByRole('combobox', { name: label, exact: true }).click()
  await page.getByRole('option', { name: option, exact: true }).click()
}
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
    groups: i <= 1 ? ['blue'] : [],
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
  expect(inspect(a, t + hour / 2 + 1)).toMatchObject({ classified: true, current: false })
  expect(summarize([inspect(a, t + hour / 2 + 1)], 'short', t).average).toBeNull()
  expect(summarize([inspect(a, t + hour / 2 + 1)], 'week', t).average).toBe(74)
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
test('两窗独立约束，缺少配对时保留已知限制', () => {
  const row = structuredClone(fixture[0])
  expect(forecast([inspect(row, t)], t, 24, 'normal', 1).points).toHaveLength(0)
  row.week!.increases = Array.from({ length: 4 }, (_, i) => [
    t - (13 - i * 4) * hour,
    10,
    4 * hour,
    'plus',
  ])
  row.short = {
    ...row.week!,
    increases: row.week!.increases.map(([t, _, d, p]) => [t, 40, d, p, 1, 1]),
  }
  const f = forecast([inspect(row, t)], t, 24, 'normal', 1)
  expect(f.dual).toBe(true)
  expect(f.points.at(-1)!.gap).toBeGreaterThan(0)
  row.short.increases = []
  expect(forecast([inspect(row, t)], t, 24, 'normal', 1).dual).toBe(false)
})
async function mount(page: Page, n = 9, large = false, realistic = false, supplied?: Row[]) {
  await page.addInitScript(
    ({ fixture, n, t, large, realistic, supplied }) => {
      const rows = Array.from({ length: n }, (_, i) =>
        i < 9 ? fixture[i] : { ...fixture[0], id: String(i) },
      )
      if (large) {
        for (const [i, row] of rows.entries()) {
          const sample = structuredClone(fixture[0])
          sample.id = row.id
          sample.name = '账号 ' + row.id
          sample.quota!.windows[1].reset_at_ms = t + (10 + i) * 60000
          if (i === 0) sample.quota!.windows[1].reset_at_ms = t - 1
          sample.week!.latest = null
          sample.short = {
            ...sample.week!,
            ends: [
              [
                t - (1 + i) * 3600000,
                i === 0 ? 7200000 : 100000,
                i === 1 ? null : 20,
                'plus',
                i === 1 ? '用量回退' : '',
              ],
            ],
          }
          if (n === 1) sample.short.ends.push([t - 6 * 3600000, 100000, 40, 'plus', ''])
          rows[i] = sample
        }
      }

      if (realistic) {
        for (let i = 0; i < n; i++) {
          const a = structuredClone(fixture[0])
          a.id = String(i)
          a.name = 'sample-workspace-' + String(i + 1).padStart(2, '0') + '@example.invalid'
          a.groups = []
          a.profile = { plan: 'plus', auth: 'oauth', state: 'active' }
          a.quota!.windows[0].used_percent = 26 + i * 3 + (n === 14 && i > 3 ? 0.72 : 0)
          a.quota!.windows[0].reset_at_ms = t + (i < 2 ? 5 : 36 + i) * 3600000
          a.quota!.windows[1].used_percent = i < 2 ? 100 : 10 + i * 4
          a.quota!.windows[1].reset_at_ms = t + (i < 2 ? 2 : 3 + i / 5) * 3600000
          a.week!.increases = [0, 1, 2, 3, 4, 5, 6, 16, 17, 18, 19, 20, 21, 22, 23].map((j) => [
            t - (24 - j) * 3600000 + 1800000,
            ((j * 3 + i) % 9) / 2,
            1200000,
            'plus',
            i < 3 ? 51 : 24,
            0,
          ])
          a.week!.recent = [
            [0, 'plus', 0],
            [1, 'plus', 1],
            [2, 'plus', 1],
            [4, 'plus', 2],
          ]
          a.week!.daily = [
            [0, 'plus', 2],
            [2, 'plus', 0],
            [6, 'plus', 3],
          ]
          a.week!.observed7d = 59 + 4 * i
          a.short = {
            ...a.week!,
            increases: a.week!.increases.map(([at, d, ms, k, count]) => [
              at,
              d * 4,
              ms,
              k,
              count,
              3,
            ]),
          }
          rows[i] = a
        }
      }
      if (realistic && n === 6) {
        rows[2].quota!.windows[0].used_percent = 97
        rows[2].quota!.windows[1].used_percent = 0
      }
      if (supplied) rows.splice(0, rows.length, ...supplied)
      let views: any = { items: [], version: null }
      let maintenance = { enabled: false, version: 0 }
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
          if (input.path === 'api/operations') {
            const sample = {
              traffic: { requests: 321, success: 301, cache: 92.3, p50: 380, p95: 4100, speed: 57 },
              failed: 3,
              known: 200,
              delivered: 301,
              usd: 26.2,
              prewarm: 7,
              metered: 285,
              uncached: 564500,
              output: 54010,
            }
            return response({
              ...body,
              at: t,
              since: t - 86400000,
              bytes: 24000,
              limit: 235000,
              inferred: 2,
              missing: 1,
              events: [
                {
                  id: rows[0].id,
                  at: t - 10000,
                  plan: 'plus',
                  kind: 'early',
                  window: 'week',
                  previous: t + 86400000,
                  reset: t + 7 * 86400000,
                  used: 70,
                  restored: 69,
                },
              ],
              sources: [{ id: 'api_key', ...sample }],
              quality: [{ id: rows[0].id, ...sample }],
            })
          }
          if (input.path === 'api/maintenance') {
            if (typeof body.enabled === 'boolean' && body.version === maintenance.version)
              maintenance = { enabled: body.enabled, version: maintenance.version + 1 }
            return response(maintenance)
          }
          if (input.path === 'api/views') {
            if (body.items) views = { items: body.items, version: 1 }
            return response(views)
          }
          if (
            input.path === 'api/economics' &&
            body.window === 'summary' &&
            realistic &&
            n === 14
          ) {
            const plans = Object.fromEntries(rows.map((row) => [row.id, 'plus']))
            return response({
              end: body.end,
              start: body.end - (body.hours ?? body.days * 24) * 3600000,
              days: body.days,
              window: 'summary',
              samples: [],
              version: 2,
              plans,
              purchases: Object.fromEntries(
                rows.map((row, i) => [
                  row.id,
                  {
                    amount: i === 2 ? 0 : 32,
                    elapsed: 26 - i,
                    term: 24,
                    estimated: i !== 2,
                    replacement: i === 2 ? 'free' : undefined,
                  },
                ]),
              ),
              costs: Object.fromEntries(rows.map((row) => [row.id, 2])),
              traffic: {
                requests: body.hours === 5 ? 500 : body.days === 7 ? 7000 : 2176,
                success: body.hours === 5 ? 490 : body.days === 7 ? 6980 : 2169,
                speed: 72.2,
                cache: 87,
                p95: 5200,
              },
              hourly: Object.fromEntries(
                Array.from({ length: 24 }, (_, i) => [
                  i,
                  { requests: 40 + 25 * Math.sin(i / 3) + 9 * (i % 4) },
                ]),
              ),
              missingProfiles: 0,
              partial: false,
              groups: [
                ...rows
                  .filter((row) => row.id !== '1')
                  .map((row, i) => ({
                    id: row.id,
                    model: 'Astra',
                    key: 'own',
                    stats: {
                      count: 510 - 24 * i,
                      resolved: i % 3 === 0 ? 5 : 0,
                      priced: 510 - 24 * i - (i % 3 === 0 ? 5 : 0),
                      input: 72740000 - i * 4100000,
                      output: 1810100 - i * 96000,
                      base: 60 - i * 4,
                      reference: 61.35 - i * 4.22,
                      revenue: 0,
                      billed: 0,
                    },
                  })),
                {
                  id: '1',
                  model: 'Astra',
                  key: 'shared',
                  stats: {
                    count: 2140,
                    priced: 2140,
                    reference: 220,
                    base: 210,
                    billed: 50,
                    revenue: 7.5,
                    input: 17345000,
                    output: 834512,
                  },
                },
              ],
            })
          }
          if (input.path === 'api/economics' && body.window === 'capacity') {
            const balances: any = {},
              plans: any = {}
            for (const row of rows) {
              plans[row.id] = 'plus'
              const sample = (i: number, value: number) => {
                const w = row.quota?.windows[i]
                return {
                  reset: w?.reset_at_ms,
                  used: ((w?.used_percent ?? 0) * value) / 100,
                  missing: realistic && Number(row.id) > 3 ? 2 : 0,
                  points: 100,
                  value,
                  workPoints: 100,
                  work: 100000,
                  models: {
                    'Astra · Standard': {
                      points: 50,
                      value: value * 0.8,
                      workPoints: 50,
                      work: 75000,
                    },
                    'Sol · Fast': { points: 50, value: value * 0.2, workPoints: 50, work: 25000 },
                  },
                }
              }
              balances[row.id] = { week: sample(0, 300), short: sample(1, 50) }
            }
            return response({ balances, plans, partial: false, unmatched: 0 })
          }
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
            if (body.anomalies) {
              const { minimum, offset } = body.anomalies
              const matches = Array.from({ length: 132 }, (_, i) => ({
                ...detail,
                model: 'sample-model-' + i,
                time: t - i * 60000,
                input: i === 0 || i === 117 ? 200000 : 20000,
                cached: 0,
                recovered: false,
              })).filter((a) => a.input >= minimum)
              return response({
                end: t,
                partial: false,
                anomalies: matches.slice(offset, offset + 100),
                anomalyCount: matches.length,
              })
            }
            if (realistic) {
              const groups = rows.map((row, i) => ({
                ...detail,
                account: row.id,
                size: 3,
                counts: {
                  ...total,
                  requests: 600 - i * 30,
                  input: 100000,
                  cached: 95000 + i * 200,
                },
              }))
              const activity = Object.fromEntries(
                rows.map((r, i) => [
                  r.id,
                  {
                    last: t - 10000,
                    succeeded: 599 - i * 30,
                    issues: { 23: [1, 0] },
                    hours: Array.from({ length: 24 }, (_, j) =>
                      j >= 7 && j <= 15 ? 0 : 40 - 2 * i + ((j % 3) - 1) * 10,
                    ),
                  },
                ]),
              )
              return response({
                total: { ...total, requests: 4650 },
                groups,
                activity,
                end: t,
                anomalies: [],
                anomalyCount: 0,
                hours: {},
              })
            }
            return response({
              total,
              activity: {
                B: {
                  last: t - 500,
                  succeeded: 3,
                  issues: { 23: [1, 0] },
                  hours: [...Array(23).fill(0), 4],
                },
              },
              unique: 5,
              duplicates: 1,
              nativeRequests: 4,
              end: t,
              hours: { 23: total },
              groups: [{ ...detail, size: 3, counts: total }],
              anomalyCount: large ? 132 : 1,
              anomalies: large
                ? Array.from({ length: 100 }, (_, i) => ({
                    ...detail,
                    model: 'sample-model-' + i,
                    time: t - i * 60000,
                    input: i === 0 ? 200000 : 20000,
                    cached: 0,
                    recovered: false,
                  }))
                : [{ ...detail, time: t - 50, input: 300000, cached: 120000, recovered: false }],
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
          return response({
            end: t,
            keys: [{ id: 'slow', name: '业务' }],
            rows: selected,
            next: null,
          })
        },
      }
    },
    { fixture, n, t, large, realistic, supplied },
  )
  await page.goto('/')
  await expect(page.getByRole('status')).toContainText(n + ' / ' + n)
}
test('窄屏与焦点返回，对比和读取无消费，失败项单独重试', async ({ page }) => {
  await mount(page)
  for (const width of [1440, 390, 320]) {
    await page.setViewportSize({ width, height: 800 })
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
    ).toBeTruthy()
  }
  const limited = page.getByRole('button', { name: /^受限/ }).first()
  await limited.click()
  await expect(page.getByRole('dialog')).toContainText('账号 H')
  await page.keyboard.press('Escape')
  await expect(limited).toBeFocused()
  await page.getByRole('button', { name: '预测依据' }).first().click()
  await page
    .getByRole('button', { name: /不足 3 段/ })
    .first()
    .click()
  await expect(page.getByRole('dialog', { name: /未纳入推演/ })).toBeVisible()
  await page.keyboard.press('Escape')
  await choose(page, '情景', '自定义')
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  await page.getByRole('checkbox').first().press('Space')
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByText('导出统计摘要').click()
  await expect(page.getByLabel('可复制的统计摘要')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByRole('button', { name: '重新读取', exact: true }).click()
  await expect(page.getByRole('dialog', { name: '更新与更多' })).toHaveCount(0)
  expect(
    await page.evaluate(() =>
      (window as any).calls.every(([p]: string[]) =>
        [
          'api/snapshot',
          'api/views',
          'api/usage',
          'api/history',
          'api/economics',
          'api/trends',
          'api/research',
          'api/journal',
        ].includes(p),
      ),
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
  await page.locator('[aria-controls=pool-filters]').click()
  await page.evaluate(async () => {
    const bridge = (window as any).codexProxyPlugin
    await bridge.request({
      path: 'api/views',
      body: new TextEncoder().encode(
        JSON.stringify({
          items: [{ name: '业务', key: 'slow', group: '', plan: '*', activity: 'all', ids: [] }],
        }),
      ),
    })
  })
  await page.locator('[aria-controls=pool-filters]').click()
  await page.locator('[aria-controls=pool-filters]').click()
  await choose(page, '常用范围', '业务')
  await page.getByRole('button', { name: '清除筛选' }).click()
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
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await expect(page.locator('.stat').getByText('53.75%', { exact: true })).toBeVisible()
  await expect(page.locator('.stat').getByText('185,000', { exact: true })).toBeVisible()
  await expect(page.getByText(/唯一记录 5 · 重复 1/)).toBeVisible()
  await choose(page, '统计维度', '客户端传输')
  await expect(page.locator('table').getByText('ws', { exact: true })).toBeVisible()
  await page.getByRole('radio', { name: '用量', exact: true }).click()
  await choose(page, '分析内容', '低命中请求')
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
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByRole('button', { name: '重新读取', exact: true }).click()
  await expect(page.getByRole('dialog', { name: '更新与更多' })).toHaveCount(0)
  await expect(page.getByText(/读取未完成/)).toBeVisible()
  await page
    .locator('.state-breakdown')
    .first()
    .getByRole('button', { name: /待确认 / })
    .click()
  await expect(page.getByRole('dialog')).toContainText('读取失败 · 旧值')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByRole('button', { name: '重新读取', exact: true }).click()
  await expect(page.getByRole('dialog', { name: '更新与更多' })).toHaveCount(0)
  await expect(page.getByRole('status')).toContainText('0 / 0')
})

test('套餐未知仍显示有效读数，排期筛选和翻页保留明细', async ({ page }) => {
  await mount(page, 10, true)
  await expect(page.locator('.stat').filter({ hasText: '周额度 · 平均剩余' })).toContainText('74%')
  const short = page.locator('.stat').filter({ hasText: '5H · 平均剩余' })
  await expect(short).toContainText('6%')
  await expect(short).toContainText('实测 9 / 10')
  await page.getByRole('button', { name: /重置排期 ·/ }).click()
  await expect(page.locator('.slots button')).toHaveCount(8)
  await page.screenshot({ path: '../.runtime/overview149.png', fullPage: true })
  await page
    .getByRole('group', { name: '重置排期分页' })
    .getByRole('button', { name: '下一页' })
    .click()
  await expect(page.locator('.slots button')).toHaveCount(1)
  await page.locator('.slots button').click()
  await expect(page.getByRole('dialog')).toContainText('账号 9')
  await page.keyboard.press('Escape')
  await choose(page, '排期筛选', '周额度')
  await expect(page.getByText('暂无符合条件的记录')).toBeVisible()
  await choose(page, '排期筛选', '5H')
  await expect(page.locator('.slots button')).toHaveCount(8)
})
test('窗口和低命中明细独立翻页，筛选重置页码', async ({ page }) => {
  await mount(page, 10, true)
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await page.getByRole('radio', { name: '趋势', exact: true }).click()
  await page.getByText(/已结束窗口 · 近 7 天/).click()
  await page.getByRole('button', { name: '查看周期' }).click()
  await expect(page.locator('.cycle > .line')).toContainText('≥ 80%')
  await expect(page.locator('.cycle > .line')).toContainText('9 / 10')
  await expect(page.locator('.cycle-breakdown')).toContainText('用量回退 · 1')
  await expect(page.locator('.cycle-breakdown')).toContainText('> 1 小时 · 1')
  await expect(page.locator('.ended')).toHaveCount(8)
  await page.locator('.cycle').getByRole('button', { name: '下一页' }).click()
  await expect(page.locator('.ended')).toHaveCount(2)
  await page.getByRole('radio', { name: '用量', exact: true }).click()
  await choose(page, '分析内容', '低命中请求')
  await page
    .getByRole('group', { name: '低命中请求分页' })
    .getByRole('button', { name: '下一页' })
    .click()
  await expect(page.getByText('sample-model-10', { exact: true })).toBeVisible()
  await expect(page.locator('table tbody tr').first()).toContainText('sample-model-10')
  await page.screenshot({ path: '../.runtime/analysis149.png', fullPage: true })
  for (const width of [1440, 820, 390, 320]) {
    await page.setViewportSize({ width, height: 800 })
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
    ).toBeTruthy()
  }
  const pagination = page.getByRole('group', { name: '低命中请求分页' })
  for (let n = 3; n <= 11; n++) await pagination.getByRole('button', { name: '下一页' }).click()
  await expect(page.locator('table tbody tr').first()).toContainText('sample-model-100')
  await expect(page.getByText('101–110 / 132 条')).toBeVisible()
  await pagination.getByRole('button', { name: '上一页' }).click()
  await expect(page.locator('table tbody tr').first()).toContainText('sample-model-90')
  await pagination.getByRole('button', { name: '下一页' }).click()
  await expect(page.locator('table tbody tr').first()).toContainText('sample-model-100')
  expect(
    await page.evaluate(
      () =>
        (window as any).calls.filter(
          ([p, b]: any) => p === 'api/usage' && b.anomalies?.offset === 100,
        ).length,
    ),
  ).toBe(1)
  await page.getByRole('radio', { name: '≥ 100K' }).click()
  await expect(page.getByText('sample-model-117', { exact: true })).toBeVisible()
  await expect(page.getByText('sample-model-0', { exact: true })).toBeVisible()
  await expect(page.getByText('1–2 / 2 条')).toBeVisible()
  await expect(page.locator('table tbody tr').first()).toContainText('sample-model-0')
  await page.getByRole('radio', { name: '≥ 10K' }).click()
  await expect(page.locator('table tbody tr').first()).toContainText('sample-model-0')
  await expect(page.getByText(/当前批次|下 100 条|上 100 条/)).toHaveCount(0)
})

test('历史套餐不放宽额度时效、同刻冲突和 Pro 豁免', () => {
  const a = structuredClone(fixture[0])
  a.week!.latest!.observed_at_ms = t - 6 * 24 * hour
  a.short = { ...a.week!, partial: true, readIncomplete: true, latest: null }
  expect(inspect(a, t)).toMatchObject({ classified: true, current: false, plan: 'plus' })
  expect(inspect(a, t + 24 * hour + 1).classified).toBe(false)
  a.short.latest = { plan_type: 'pro_100', observed_at_ms: t - 6 * 24 * hour }
  expect(inspect(a, t).planReason).toBe('套餐记录冲突')
  a.short.latest = null
  a.week!.planConflict = t - 1
  expect(inspect(a, t).classified).toBe(false)
  expect(inspect(fixture[5], t + hour).short.applies).toBeNull()
})
test('缺测账号不阻断预测，未观测账号不增加常态需求', () => {
  const a = structuredClone(fixture[0])
  a.week!.increases = Array.from({ length: 3 }, (_, i) => [
    t - (9 - i * 4) * hour,
    8,
    4 * hour,
    'plus',
  ])
  a.short = { ...a.week!, increases: a.week!.increases.map(([t, d, h, p]) => [t, d, h, p, 1, 1]) }
  a.week!.partial = true
  a.week!.omittedEnds = 2
  const rows = [inspect(a, t), inspect(fixture[1], t)]
  for (const mode of ['normal', 'busy']) {
    const f = forecast(rows, t, 24, mode, 1)
    expect([f.included, f.total]).toEqual([1, 2])
    expect(f.excluded.get('不足 3 段')).toEqual(['B'])
    expect(f.points[0].left).toBeCloseTo(0.74)
    expect(f.points[0].ids).toEqual(['A'])
  }
  expect(forecast(rows, t, 24, 'custom', 1).included).toBe(2)
  a.week!.omittedIncreases = 1
  expect(forecast([inspect(a, t)], t, 24, 'normal', 1).points).toHaveLength(0)
})

test('宿主补齐套餐，冲突时保留原始值，过期额度只作参考', () => {
  const row = structuredClone(fixture[0])
  row.profile = { plan: 'plus', state: 'ready' }
  row.week!.latest = null
  row.short!.latest = null
  expect(inspect(row, t)).toMatchObject({ classified: true, origin: '宿主资料', plan: 'plus' })
  expect(inspect(row, t + hour).short).toMatchObject({ previous: 6, left: null })
  row.week!.latest = { plan_type: 'pro_100', observed_at_ms: t }
  expect(inspect(row, t)).toMatchObject({ classified: false, planReason: '套餐记录冲突' })
})
test('滚动小时按起始时间取边界，进行中不计为失败，旧数据不推测成功率', () => {
  const a = inspect(structuredClone(fixture[0]), t)
  const hours = Array(24).fill(0)
  hours[11] = 20
  hours[12] = 8
  hours[23] = 3
  const activity = {
    last: t - 5,
    succeeded: 25,
    hours,
    issues: { 11: [3, 0], 12: [1, 1], 23: [0, 1] },
  }
  const usage = { activity: { [a.row.id]: activity } } as import('../data').Usage
  expect(requestWindow(usage, 12).data.get(a.row.id)).toEqual({
    count: 11,
    ok: 8,
    failed: 1,
    peak: 8,
  })
  expect(requestWindow(usage, 5).total).toBe(3)
  expect(requestWindow(usage, 24).total).toBe(31)
  expect(series(a, 'requests', t, usage, 12)[0]).toMatchObject({ value: 8, ok: 6, failed: 1 })
  delete usage.activity![a.row.id].issues
  expect(requestWindow(usage, 12).data.get(a.row.id)?.ok).toBeNull()
  expect(requestWindow(usage, 24).data.get(a.row.id)?.ok).toBe(25)
})
test('热力图保留零、缺测和重置，周用量按区间算', () => {
  const row = structuredClone(fixture[0])
  Object.assign(row.week!, {
    increases: [
      [t - hour - 1, 0, hour, 'plus'],
      [t - hour, 2, 1, 'plus'],
      [t - 10, 3, hour - 10, 'plus'],
    ],
    observed7d: 16,
    ends: [[t - 3 * hour, 100, 20, 'plus', '']],
  })
  const a = inspect(row, t)
  const cells = series(a, 'week', t)
  expect(cells[21]).toEqual({ reset: true, value: null })
  expect(cells[22].value).toBe(0)
  expect(cells[23].value).toBe(5)
  expect(profiles([a])[0]).toMatchObject({ requests: null, utilization: 80, delta: 5, seven: 16 })
})
test('组合范围、常用名单和缓存仅统计匹配账号', async ({ page }) => {
  await mount(page)
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  await page.locator('[aria-controls=pool-filters]').click()
  await page.getByRole('combobox', { name: '账号分组' }).click()
  await page.getByRole('option', { name: 'blue' }).click()
  await page.locator('[aria-controls=pool-filters]').click()
  await expect(page.locator('.profiles tbody tr')).toHaveCount(2)
  await expect(page.locator('.profiles tbody tr').first()).toContainText('75%')
  await page.getByLabel('选择 账号 A').press('Space')
  await page.getByLabel('仅看已选').press('Space')
  await page.locator('[aria-controls=pool-filters]').click()
  await page.getByText('保存范围').click()
  await page.getByLabel('范围名称').fill('蓝组一号')
  await page.getByRole('button', { name: '保存', exact: true }).click()
  await expect(page.getByText('已保存', { exact: true })).toBeVisible()
  await page.getByText('清除筛选').click()
  await page.getByRole('combobox', { name: '常用范围' }).click()
  await page.getByRole('option', { name: '蓝组一号' }).click()
  await expect(page.locator('.profiles tbody tr')).toHaveCount(1)
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await expect(page.getByText(/明细请求 0/)).toBeVisible()
  await page.locator('main').getByRole('button', { name: '清除筛选' }).click()
  await page.locator('[aria-controls=pool-filters]').click()
  await page.getByRole('combobox', { name: '请求活跃度' }).click()
  await page.getByRole('option', { name: '24h 有请求' }).click()
  await page.locator('[aria-controls=pool-filters]').click()
  await expect(page.getByText(/明细请求 4/)).toBeVisible()
  await page.getByRole('button', { name: /查询额度/ }).click()
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).calls.find(([p]: string[]) => p === 'api/refresh')?.[1].accountIds,
      ),
    )
    .toEqual(['B'])
})
test('跨页对比和热力图在不同宽度可用', async ({ page }) => {
  await mount(page, 25)
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  await page.getByLabel('选择 账号 B').press('Space')
  await page
    .getByRole('group', { name: '账号对比分页' })
    .getByRole('button', { name: '下一页' })
    .click()
  await page.locator('.profiles input').first().press('Space')
  await expect(page.locator('.compare')).toContainText('已选 · 2 个')
  await page
    .getByRole('group', { name: '账号对比分页' })
    .getByRole('button', { name: '上一页' })
    .click()
  await page.locator('.profiles tr .cells button').nth(11).click()
  await expect(page.getByRole('dialog')).toContainText('4 次')
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: '排序与图表' }).click()
  await page.getByRole('radio', { name: '周增量', exact: true }).click()
  await expect(page.locator('.cells .blank').first()).toBeVisible()
  await page.getByRole('radio', { name: '请求量', exact: true }).click()
  for (const width of [1440, 1024, 820, 390, 320]) {
    await page.setViewportSize({ width, height: 920 })
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
    ).toBeTruthy()
    if (width === 1440 || width === 320)
      await page.screenshot({ path: '../.runtime/profiles-' + width + '.png', fullPage: true })
  }
})

test('短历史可按观测速率推演，读取不完整的账号不外推', () => {
  const a = structuredClone(fixture[0])
  a.week!.increases = [[t - 1, 10, hour, 'plus', 3, 3]]
  a.short = { ...a.week!, increases: [[t - 1, 1, hour, 'plus', 3, 3]] }
  const b = structuredClone(a)
  b.id = 'other'
  b.week!.readIncomplete = true
  const result = forecast([inspect(a, t), inspect(b, t)], t, 5, 'observed', 1)
  expect(result.included).toBe(1)
  expect(result.points.at(-1)!.left).toBeCloseTo(0.24)
  expect(result.dual).toBe(true)
})
test('前台定时同步不查上游，补查只选缺测项', async ({ page }) => {
  await page.clock.install({ time: new Date(t) })
  await mount(page)
  await page.clock.fastForward(210000)
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).calls.filter(([p]: string[]) => p === 'api/snapshot').length,
      ),
    )
    .toBeGreaterThan(1)
  expect(
    await page.evaluate(() => (window as any).calls.some(([p]: string[]) => p === 'api/refresh')),
  ).toBe(false)
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByRole('button', { name: /补查待确认/ }).click()
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).calls.find(([p]: string[]) => p === 'api/refresh')?.[1].accountIds,
      ),
    )
    .toEqual(['E'])
})

test('高频池按完整聚合参与预测，时间轴与同一行的热力图可交互', async ({ page }) => {
  await mount(page, 10, false, true)
  await page.getByRole('button', { name: '预测依据' }).first().click()
  await expect(page.getByRole('dialog')).toContainText('10 / 10')
  await expect(page.getByRole('dialog')).toContainText('5H 与周额度')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(page.getByLabel('账号分组')).toHaveCount(0)
  await expect(page.locator('.week-forecast .next-reset')).toContainText('2 个周重置')
  await choose(page, '预测范围', '5 小时')
  await expect(page.locator('.short-forecast .next-reset')).toContainText('2 个5H重置')
  await choose(page, '预测范围', '24 小时')
  await page.locator('.week-forecast .curve').focus()
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('.pin')).toBeVisible()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('dialog')).toContainText('周剩余')
  await page.keyboard.press('Escape')
  await choose(page, '情景', '按请求分布')
  await expect(page.locator('.week-forecast .curve')).toBeVisible()
  await choose(page, '情景', '常态')
  for (const width of [1440, 390, 320]) {
    await page.setViewportSize({ width, height: 900 })
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
    ).toBeTruthy()
    await page.screenshot({ path: '../.runtime/pool12-' + width + '.png', fullPage: true })
  }
  await page.setViewportSize({ width: 1440, height: 950 })
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  await expect(page.locator('.profiles .cells')).toHaveCount(10)
  await expect(page.locator('.account-id')).toHaveCount(0)
  expect(
    await page
      .locator('.profiles tbody tr')
      .evaluateAll(
        (rows) => new Set(rows.map((r) => (r.firstElementChild as HTMLElement).clientHeight)).size,
      ),
  ).toBe(1)
  await page.screenshot({ path: '../.runtime/pool12-accounts.png', fullPage: true })
})
test('请求分布随时段变化，重置按真实时点生效，缺口不跨重置抵销', () => {
  const a = structuredClone(fixture[0])
  a.week!.increases = [[t - 2000, 24, 3600000, 'plus', 600, 3]]
  a.short = { ...a.week!, increases: [[t - 2000, 1, hour, 'plus', 3, 3]] }
  a.quota!.windows[0].reset_at_ms = t + hour * 1.5
  a.quota!.windows[0].used_percent = 99
  const rows = [inspect(a, t)]
  const result = forecast(rows, t, 24, 'normal', 1)
  expect(result.included).toBe(1)
  expect(result.points.find((p) => p.resets.length)?.time).toBe(t + hour * 1.5)
  expect(result.points.at(-1)!.gap).toBeCloseTo(0.005)
  const rhythmic = forecast(rows, t, 24, 'rhythm', 1, {
    A: { hours: [0, 0, 5, ...Array(21).fill(0)] },
  })
  expect(rhythmic.points.at(-1)!.gap).toBe(0)
  expect(rhythmic.points.at(-1)!.left).toBeCloseTo(0.76)
  expect(forecast(rows, t, 24, 'rhythm', 1).points).toHaveLength(0)
})

test('状态明细能直接转到名单并恢复范围', async ({ page }) => {
  await mount(page, 10, false, true)
  await page.getByRole('button', { name: /^受限 / }).click()
  await page.getByRole('button', { name: /对比这 2 个账号/ }).click()
  await expect(page.locator('.profiles tbody tr')).toHaveCount(2)
  await expect(page.getByLabel('仅看已选')).toBeChecked()
  await page.getByLabel('仅看已选').press('Space')
  await expect(page.locator('.profiles tbody tr')).toHaveCount(10)
  await expect(page.locator('.compare')).toContainText('其余 · 8 个')
})

test('闲置余量纳入可用，超过两小时保留，重置后按新窗推算', () => {
  const row = structuredClone(fixture[0])
  const now = t + 45 * 60000
  row.checkedAt = now
  row.activity = { short: { work: {}, unknown: false } }
  const a = inspect(row, now)
  expect(a.short).toMatchObject({ left: 6, observedLeft: 6, basis: '闲置推算', age: '45 分钟前' })
  expect(a.state).toBe('有余量')
  expect(needsCheck(a)).toBe(false)
  expect(summarize([a], 'short', now)).toMatchObject({
    shares: 0,
    known: 0,
    references: 1,
    referenceShares: 0.06,
  })
  for (const activity of [{ short: { unknown: true, work: {} } }, null, undefined]) {
    expect(needsCheck(inspect({ ...row, activity }, now))).toBe(true)
  }
  expect(inspect(row, now + 5 * 60000).short.reference).toBe(true)
  expect(inspect({ ...row, checkedAt: t + 2 * hour }, t + 2 * hour + 1).short.reference).toBe(true)
  row.quota!.limited = true
  expect(inspect(row, now).state).toBe('受限')
  row.quota!.limited = false
  row.quota!.windows[1].reset_at_ms = now
  expect(inspect(row, now).short).toMatchObject({
    reference: true,
    left: 100,
    reset: now + 5 * hour,
    basis: '预计重置',
  })
})

test('查询回执与回读快照同时前进才算成功，跨重置不能继续静默', () => {
  const row = structuredClone(fixture[0])
  const attempt = {
    status: 'updated',
    previous: structuredClone(row.quota),
    receipt: { before: t, observed: t + 100 },
    at: t + 150,
  }
  expect(reconcile(attempt, row).outcome).toBe('无新观测')
  row.quota!.observed = t + 50
  expect(reconcile(attempt, row).outcome).toBe('待核对')
  row.quota!.observed = t + 100
  expect(reconcile(attempt, row).outcome).toBe('额度未变')
  row.quota!.windows[1].used_percent = 80
  expect(reconcile(attempt, row).outcome).toBe('更新成功')
  expect(reconcile(attempt, { ...row, retained: true }).outcome).toBe('待核对')
  expect(reconcile({ ...attempt, status: 'failed' }, row).outcome).toBe('查询失败')
  const noData = reconcile({ ...attempt, status: 'unchanged' }, row)
  expect(deferredCheck(inspect(row, t + 500), noData, t + 500)).toBe(true)
  row.quota!.windows[1].reset_at_ms = t + 400
  expect(deferredCheck(inspect(row, t + 500), noData, t + 500)).toBe(false)
  expect(reconcile(attempt, row).outcome).toBe('更新成功')
  row.quota!.windows.pop()
  expect(reconcile(attempt, row).outcome).toBe('无新观测')
})

test('连续两次查询同一旧快照，刷新只读不催第三次，新快照数值相同可确认', async ({ page }) => {
  await page.clock.install({ time: new Date(t) })
  await mount(page, 1)
  await page.evaluate(
    ({ row, t }) => {
      const w = window as any
      const prior = w.codexProxyPlugin.request
      const old = t - 45 * 60000
      row.quota!.observed = old
      row.idle = false
      row.checkedAt = t
      let calls = 0
      w.codexProxyPlugin.request = async (input: any) => {
        const answer = await prior(input)
        if (input.path === 'api/refresh') {
          calls++
          if (calls === 3) row.quota!.observed = t
          answer.body = new TextEncoder().encode(
            JSON.stringify({
              results: { A: calls === 1 ? 'unchanged' : 'updated' },
              receipts: { A: { before: old, observed: calls === 1 ? old : t } },
            }),
          ).buffer
        }
        if (input.path === 'api/snapshot' || input.path === 'api/history') {
          const result = JSON.parse(new TextDecoder().decode(answer.body))
          result.rows = [row]
          answer.body = new TextEncoder().encode(JSON.stringify(result)).buffer
        }
        return answer
      }
    },
    { row: fixture[0], t },
  )
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByText('重新读取', { exact: true }).click()
  await expect(page.getByRole('dialog', { name: '更新与更多' })).toHaveCount(0)
  await page.getByRole('button', { name: '更新与更多' }).click()
  const fill = page.getByRole('button', { name: /补查待确认/ })
  await fill.click()
  await expect(page.getByText(/无新观测 1/)).toBeVisible()
  await expect(page.getByRole('dialog')).toContainText('无新观测')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.getByRole('button', { name: '更新与更多' }).click()
  await expect(fill).toHaveCount(0)
  await page.getByRole('button', { name: '上次查询' }).click()
  await expect(page.getByRole('dialog', { name: '更新与更多' })).toHaveCount(0)
  await expect(page.getByRole('dialog', { name: /上次查询/ })).toBeVisible()
  await expect(page.getByRole('dialog')).toContainText('无新观测')
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: /查询额度/ }).click()
  await page.getByText(/无新观测 1/).click()
  await expect(page.getByRole('dialog')).toContainText('快照时间没有前进')
  await expect(page.getByRole('dialog')).toContainText('旧 6%')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByText('重新读取', { exact: true }).click()
  await expect(page.getByRole('dialog', { name: '更新与更多' })).toHaveCount(0)
  await page.getByRole('button', { name: '更新与更多' }).click()
  await expect(fill).toHaveCount(0)
  await page.screenshot({ path: '../.runtime/pool13-receipt.png', fullPage: true })
  await page.clock.fastForward(11 * 60000)
  await expect(fill).toBeVisible()
  await fill.click()
  await expect(page.getByText(/额度未变 1/)).toBeVisible()
  await expect(page.getByText('额度未变的账号已取得新快照。', { exact: true })).toBeVisible()
  await page.clock.runFor(400)
  await expect(page.getByRole('dialog')).toHaveCSS('opacity', '1')
  await page.getByRole('dialog').getByRole('button', { name: '额度未变 1' }).click({ trial: true })
  await page.screenshot({ path: '../.runtime/receipt22.png' })
  await expect(fill).toHaveCount(0)
  expect(
    await page.evaluate(
      () => (window as any).calls.filter(([p]: string[]) => p === 'api/refresh').length,
    ),
  ).toBe(3)
})

test('未见新请求的老快照在总览、详情与账号表格可见，无需立即补查', async ({ page }) => {
  await mount(page, 1)
  await page.evaluate(
    ({ row, t }) => {
      const w = window as any
      const prior = w.codexProxyPlugin.request
      row.quota!.observed = t - 45 * 60000
      row.activity = { short: { work: {}, unknown: false } }
      row.checkedAt = t
      w.codexProxyPlugin.request = async (input: any) => {
        const answer = await prior(input)
        if (input.path === 'api/snapshot' || input.path === 'api/history') {
          const result = JSON.parse(new TextDecoder().decode(answer.body))
          result.rows = [row]
          answer.body = new TextEncoder().encode(JSON.stringify(result)).buffer
        }
        return answer
      }
    },
    { row: fixture[0], t },
  )
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByText('重新读取', { exact: true }).click()
  await expect(page.getByRole('dialog', { name: '更新与更多' })).toHaveCount(0)
  await expect(page.locator('.balances')).toContainText('闲置推算 1 个 · 约 0.06 份')
  await expect(page.locator('.balances')).toContainText('45 分钟前')
  await page.getByRole('button', { name: '更新与更多' }).click()
  await expect(page.getByRole('button', { name: /补查待确认/ })).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog', { name: '更新与更多' })).toHaveCount(0)
  await page.getByRole('button', { name: /有余量 / }).click()
  await expect(page.getByRole('dialog')).toContainText('上次实测剩余 6%')
  await page.keyboard.press('Escape')
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  await expect(page.locator('.profiles')).toContainText('≈6%')
  await expect(page.locator('.profiles b[title=闲置推算]')).toBeVisible()
})

test('确认移除共享范围，取消不写入', async ({ page }) => {
  await mount(page)
  await page.locator('[aria-controls=pool-filters]').click()
  await page.getByText('保存范围', { exact: true }).click()
  await page.getByLabel('范围名称').fill('临时范围')
  await page.getByRole('button', { name: '保存', exact: true }).click()
  const remove = page.getByRole('button', { name: '移除范围 临时范围' })
  await remove.click()
  await page.getByRole('alertdialog').getByRole('button', { name: '取消' }).click()
  await expect(remove).toBeVisible()
  await remove.click()
  await page.getByRole('alertdialog').getByRole('button', { name: '移除', exact: true }).click()
  await expect(remove).toHaveCount(0)
  expect(
    await page.evaluate(
      () =>
        (window as any).calls.filter(
          ([name, body]: [string, any]) => name === 'api/views' && body.items,
        ).length,
    ),
  ).toBe(2)
})
test('CPR 弹窗打开时暂停定时读取，关闭后恢复', async ({ page }) => {
  await page.clock.install({ time: new Date(t) })
  await mount(page)
  const count = () =>
    page.evaluate(
      () => (window as any).calls.filter(([name]: string[]) => name === 'api/snapshot').length,
    )
  const before = await count()
  await page.getByRole('button', { name: /^受限/ }).first().click()
  await expect(page.getByRole('dialog')).toBeVisible()
  await page.clock.fastForward(210000)
  expect(await count()).toBe(before)
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.clock.fastForward(31000)
  await expect.poll(count).toBeGreaterThan(before)
})
test('点击列头排序，窄屏保留指标，键盘逐小时查看', async ({ page }) => {
  await mount(page, 10, false, true)
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  const limit = page.locator('.profiles th').filter({ hasText: '预计可用' })
  await limit.getByRole('button').click()
  await expect(limit).toHaveAttribute('aria-sort', 'ascending')

  await expect(page.locator('.account-name').first()).toContainText('workspace-01')
  await page.setViewportSize({ width: 320, height: 860 })
  await expect(
    page.locator('.mobile-usage .window-balance[data-period=week]').first(),
  ).toContainText('74%')
  const cells = page.locator('.cells').first().getByRole('button')
  await cells.first().focus()
  await page.keyboard.press('ArrowRight')
  await expect(cells.nth(1)).toBeFocused()
  await page.keyboard.press('End')
  await expect(cells.nth(11)).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('dialog')).toContainText('workspace-01')
})

test('窄屏不用横向滚动就能查看排期、缓存、低命中请求和周期', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 880 })
  await mount(page, 10, true)
  const check = async (text: string) => {
    const table = page.locator('table').first()
    await expect(table).toContainText(text)
    await expect
      .poll(() => table.evaluate((el) => el.getBoundingClientRect().right <= innerWidth))
      .toBe(true)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  }
  await page.getByRole('button', { name: /重置排期 ·/ }).click()
  await expect(page.locator('.slots')).toContainText('可能恢复')
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await check('未缓存')
  await page.getByRole('radio', { name: '用量', exact: true }).click()
  await choose(page, '分析内容', '低命中请求')
  await check('sample-model-0')
  await page.getByRole('radio', { name: '趋势', exact: true }).click()
  await page.getByText(/已结束窗口 · 近 7 天/).click()
  await page.getByRole('button', { name: '查看周期' }).click()
  await check('未用 ≤')
})

test('同一账号不同结束周期各自保留读数', async ({ page }) => {
  await mount(page, 1, true)
  await page.getByRole('radio', { name: '分析', exact: true }).click()
  await page.getByRole('radio', { name: '趋势', exact: true }).click()
  await page.getByText(/已结束窗口 · 近 7 天/).click()
  await page.getByRole('button', { name: '查看周期' }).click()
  const rows = page.locator('.cycle tbody tr')
  await expect(rows).toHaveCount(2)
  await expect(rows.nth(0)).toContainText('已用 ≥ 80%')
  await expect(rows.nth(1)).toContainText('已用 ≥ 60%')
  await rows.nth(1).getByRole('button').click()
  await expect(page.getByRole('dialog')).toHaveCSS('opacity', '1')
  await expect(page.getByRole('dialog').locator('..')).toHaveCSS('opacity', '1')
  await page.screenshot({ path: '../.runtime/detail27.png', animations: 'disabled' })
  await page.getByRole('radio', { name: '技术信息' }).click()
  await expect(
    page.getByRole('dialog').locator('dt').filter({ hasText: '账号 ID' }).locator('+ dd'),
  ).toHaveText('A')
})

test('5H 余量区分实测与推算，跨重置后不延用', () => {
  const rows = Array.from({ length: 10 }, (_, i) => {
    const row = structuredClone(fixture[0])
    row.id = String(i)
    row.quota!.windows[1].used_percent = i < 3 ? 73 : 38
    if (i >= 3) {
      row.checkedAt = t
      row.activity = { short: { work: {}, unknown: false } }
      row.quota!.observed = t - 45 * 60000
    }
    return inspect(row, t)
  })
  const s = summarize(rows, 'short', t)
  expect(s.known).toBe(3)
  expect(s.references).toBe(7)
  expect(s.shares).toBeCloseTo(0.81)
  expect(s.referenceShares).toBeCloseTo(4.34)
  expect(s.estimatedShares).toBeCloseTo(5.15)
})

test('周窗余 3% 时满 5H 仅可用 9 美元，账面值和有效份数分开', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 930 })
  await mount(page, 6, false, true)
  await expect(page.locator('.limit-summary').first()).toContainText('有效 5H 余量')
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  const row = page.locator('.profiles tbody tr').filter({ hasText: 'workspace-03' })
  await expect(row.locator('.limit-amount')).toHaveCount(0)
  await expect(row.locator('.window-money[data-period=week]')).toContainText('291.00/300.00')
  await expect(row.locator('.window-money[data-period=short]')).toContainText('0.00/50.00')
  await expect(row.locator('.restricted')).toHaveCount(1)
  await expect(row.locator('.usable')).toContainText('可用 $9')
  await expect(page.getByRole('button', { name: '窗口金额' })).toHaveCount(0)
  await row.locator('.account-link').click()
  await expect(page.getByRole('dialog')).toContainText('$291.00')
  await expect(page.getByRole('dialog')).toContainText('预计可用 $9.00')
  await expect(page.getByRole('dialog')).toContainText('周窗限制')
  await page.keyboard.press('Escape')
  await page.screenshot({ path: '../.runtime/accounts24.png', fullPage: true })
  await page.setViewportSize({ width: 320, height: 860 })
  await expect(row.locator('.window-money')).toHaveCount(2)
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await page.screenshot({ path: '../.runtime/mobile24.png', fullPage: true })
  await page.setViewportSize({ width: 1080, height: 920 })
  expect(
    await page
      .locator('.profiles table')
      .evaluate((el) => el.getBoundingClientRect().right <= innerWidth),
  ).toBe(true)
  await page.emulateMedia({ colorScheme: 'dark' })
  await page.setViewportSize({ width: 1280, height: 960 })
  await page.reload()
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  await expect(row.locator('.limit-amount')).toHaveCount(0)
  await expect(row.locator('.window-money[data-period=week]')).toContainText('291.00/300.00')
  await expect(row.locator('.window-money[data-period=short]')).toContainText('0.00/50.00')
  await page.screenshot({ path: '../.runtime/dark24.png', fullPage: true })
})

test('同套餐回退、窗口错位、缺测及周窗限制', () => {
  const row = structuredClone(fixture[0])
  row.quota!.windows[0].used_percent = 97
  row.quota!.windows[1].used_percent = 0
  const a = inspect(row, t)
  const sample = { points: 10, value: 5, missing: 0, used: 1, reset: t + 1 }
  const data = {
    plans: { A: 'plus', B: 'plus' },
    balances: { B: { short: sample, week: { ...sample, value: 30 } } },
    partial: false,
    unmatched: 0,
  }
  const result = limits([a], data)
  expect(result.get('A')?.short.source).toContain('同套餐')
  expect(effectiveTotals([a], result).shares.value).toBeCloseTo(0.18)
  expect(limits([a], { ...data, plans: { A: 'plus', B: 'pro' } }).get('A')?.available).toBeNull()
  expect(limits([a], { ...data, partial: true }).size).toBe(0)
  expect(limits([a], { ...data, balances: { A: data.balances.B } }).get('A')?.week.used).toBeNull()
})

test('14 个账号定时同步时估值卡、焦点和预测不跳变，模拟模型不访问上游', async ({ page }) => {
  await page.clock.install({ time: new Date(t) })
  await page.setViewportSize({ width: 1440, height: 980 })
  await mount(page, 14, false, true)
  const estimates = page.locator('.limit-summary').first()
  await expect(estimates).toContainText('$360.00')
  const initial = await estimates.innerText()
  await expect(page.locator('.pulse-grid')).toContainText('¥20.50')
  await page.screenshot({ path: '../.runtime/overview27.png', fullPage: true })
  const chart = page.locator('.curve').first()
  await chart.focus()
  await page.keyboard.press('ArrowRight')
  const card = await estimates.elementHandle()
  const caption = await page.locator('.outlook').first().innerText()
  await page.evaluate(() => {
    const w = window as any
    const old = w.codexProxyPlugin.request
    w.codexProxyPlugin.request = async (input: any) => {
      if (input.path === 'api/snapshot')
        await new Promise((resolve) => {
          w.finishSnapshot = resolve
        })
      const reply = await old(input)
      if (input.path === 'api/snapshot') {
        const data = JSON.parse(new TextDecoder().decode(reply.body))
        data.end += 210000
        reply.body = new TextEncoder().encode(JSON.stringify(data)).buffer
      }
      return reply
    }
  })
  await page.clock.fastForward(210000)
  await expect(page.getByRole('status')).toContainText('同步中')
  expect(await card!.evaluate((n) => n.isConnected)).toBe(true)
  expect(await estimates.innerText()).toBe(initial)
  expect(await page.locator('.outlook').first().innerText()).toBe(caption)
  await page.evaluate(() => (window as any).finishSnapshot())
  await expect(page.getByRole('status')).not.toContainText('同步中')
  await expect(chart).toBeFocused()
  await expect(page.locator('.pin')).toBeVisible()
  expect(await card!.evaluate((n) => n.isConnected)).toBe(true)
  await choose(page, '预测模型', '自定义模型组合')
  await expect(page.getByLabel('第一模型占比', { exact: true })).toBeVisible()
  await expect(estimates).toContainText('$252.00')
  await page.getByText('完成配置').click()
  await choose(page, '预测模型', 'Astra · Standard')
  await expect(estimates).toContainText('$576.00')
  expect(await estimates.innerText()).not.toBe(initial)
  await page.setViewportSize({ width: 320, height: 850 })
  await page.clock.runFor(500)
  await page.screenshot({
    path: '../.runtime/overview-mobile27.png',
    fullPage: true,
    animations: 'disabled',
  })
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1)).toBe(
    true,
  )
  expect(
    await page.evaluate(() => (window as any).calls.some(([p]: any) => p === 'api/refresh')),
  ).toBe(false)
})
test('仅手动刷新暂停轮询，手动仍可读 CPR', async ({ page }) => {
  await page.clock.install({ time: new Date(t) })
  await mount(page)
  await page.getByRole('radio', { name: '设置', exact: true }).click()
  await page.getByRole('radio', { name: '统计偏好' }).click()
  await choose(page, '自动刷新', '仅手动刷新')
  const reads = () =>
    page.evaluate(() => (window as any).calls.filter(([p]: any) => p === 'api/snapshot').length)
  await page.clock.fastForward(20 * 60000)
  expect(await reads()).toBe(1)
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByRole('button', { name: '重新读取', exact: true }).click()
  await expect(page.getByRole('dialog', { name: '更新与更多' })).toHaveCount(0)
  await expect.poll(reads).toBe(2)
})

test('先显示缺口和恢复，账号列表与双窗下钻和暗色布局可用', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark' })
  await page.setViewportSize({ width: 1440, height: 940 })
  await mount(page, 14, false, true)
  await choose(page, '情景', '自定义')
  await page.getByRole('spinbutton', { name: '周份额 / 天' }).fill('36')
  await page.getByRole('spinbutton', { name: '周份额 / 天' }).blur()
  await expect(page.locator('.outlook')).toContainText('出现缺口')
  await page.locator('.outlook .demand button').click()
  await expect(page.locator('.outages')).toContainText('恢复')
  await page.screenshot({ path: '../.runtime/risk27.png', animations: 'disabled', fullPage: true })
  await page.keyboard.press('Escape')
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  await expect(page.locator('.profiles tbody tr').first()).toContainText('workspace')
  await expect(page.locator('.profiles tbody tr')).toHaveCount(14)
  await page.screenshot({ path: '../.runtime/accounts29-dark.png', fullPage: true })
})
test('后台历史失败不显示半批数据，权限失败清除旧范围', async ({ page }) => {
  await page.clock.install({ time: new Date(t) })
  await mount(page, 14, false, true)
  const node = page.locator('.limit-summary').first()
  await expect(node).toContainText('$360.00')
  await page.evaluate(() => {
    const bridge = (window as any).codexProxyPlugin
    const orig = bridge.request
    let count = 0
    bridge.request = async (input: any) => {
      if (input.path === 'api/history' && ++count >= 2)
        return { status: count === 2 ? 502 : 403, body: new TextEncoder().encode('{}').buffer }
      return orig(input)
    }
  })
  await page.clock.fastForward(210000)
  await expect(page.getByText(/本次同步失败/)).toBeVisible()
  await expect(node).toContainText('$360.00')
  await page.clock.fastForward(210000)
  await expect(page.getByRole('status')).toContainText('0 / 0')
  await expect(node).toHaveCount(0)
})

test('4 个近期实测和 10 个闲置账号统一参与估值与推演，页面不额外查询上游', async ({ page }) => {
  const rows = Array.from({ length: 14 }, (_, i) => {
    const row = structuredClone(fixture[0])
    row.id = String(i)
    row.name = 'Plus ' + i
    row.checkedAt = t
    row.quota!.windows[1].used_percent = i < 3 ? 20 : i === 3 ? 22 : 0
    row.quota!.windows[1].reset_at_ms = t + 2 * hour
    row.activity = { short: { unknown: false, work: {} }, week: { unknown: false, work: {} } }
    if (i >= 4) {
      row.quota!.observed = t - 3 * hour
    } else {
      row.week!.increases = [1, 2, 3].map((j) => [t - j * hour, 2, hour, 'plus', 1, 1])
      row.short = {
        ...row.week!,
        increases: [1, 2, 3].map((j) => [t - j * hour, 8, hour, 'plus', 1, 1]),
      }
    }
    return row
  })
  await page.setViewportSize({ width: 1440, height: 940 })
  await mount(page, 14, false, true, rows)
  await expect(page.getByRole('status')).toContainText('同步')
  await expect(page.locator('.state-breakdown')).toContainText('有余量 14')
  await expect(page.locator('.balances')).toContainText('闲置推算 10 个')
  const totals = page.locator('.limit-summary')
  await expect(totals).toContainText('13.18 份')
  await expect(totals).toContainText('$659.00')
  await expect(totals).not.toContainText('部分')
  await page.screenshot({ path: '../.runtime/projected28.png' })
  await page.getByRole('button', { name: '预测依据' }).click()
  await expect(page.getByRole('dialog')).toContainText('10 个闲置账号仅提供余量')
  await expect(page.getByRole('dialog')).toContainText('$159.00')
  await expect(page.getByRole('dialog')).toContainText('$500.00')
  await page.keyboard.press('Escape')
  await page.setViewportSize({ width: 320, height: 860 })
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  expect(
    await page.evaluate(() => (window as any).calls.filter(([p]: string[]) => p === 'api/refresh')),
  ).toEqual([])
})

test('有用量时按模型扣减，同套餐回退，预测耗尽不改写观测', () => {
  const row = structuredClone(fixture[1])
  const original = structuredClone(row.quota)
  const model = 'Astra · Standard'
  row.checkedAt = t + 60000
  row.activity = {
    short: { unknown: false, work: { [model]: 100 } },
    week: { unknown: false, work: { [model]: 100 } },
  }
  const sample = {
    points: 10,
    value: 5,
    used: 1,
    reset: t + 10000,
    missing: 0,
    work: 500,
    workPoints: 10,
    models: { [model]: { points: 10, value: 5, work: 100, workPoints: 10 } },
    checks: 2,
    absoluteError: 6,
  }
  const data = {
    plans: { A: 'plus', B: 'plus' },
    balances: { A: { short: sample, week: { ...sample, models: {}, value: 30 } } },
    partial: false,
    unmatched: 0,
  }
  const project = () => inspect(row, row.checkedAt!, consumption(data))
  const account = project()
  expect(account.short).toMatchObject({
    basis: '用量推算',
    left: 57,
    deduction: { points: 10, source: '同套餐同模型' },
  })
  expect(account.week.left).toBe(36)
  expect(limits([account], data).get('B')!.available).toBeCloseTo(28.5)
  expect(needsCheck(account)).toBe(false)
  row.activity.short!.work[model] = 600
  expect(needsCheck(project())).toBe(true)
  row.activity.short!.work[model] = 700
  expect(project()).toMatchObject({ state: '预计耗尽', short: { left: 0, limited: false } })
  expect(row.quota).toEqual(original)
  const provisional = inspect(row, row.checkedAt, consumption({ ...data, partial: true }))
  expect(provisional.short).toMatchObject({ basis: '近期观测', left: 67, reference: true })
  expect(inspect(row, t + 31 * 60000, consumption({ ...data, partial: true })).state).toBe('待确认')
  row.quota!.windows[1].limit_reached = true
  expect(project().state).toBe('受限')
})

test('新观测替换推算，跨重置从满额扣减，缺少 5H 换算时不按无限供给处理', () => {
  const row = structuredClone(fixture[0])
  row.checkedAt = t + 3 * hour
  row.activity = { short: { unknown: false, work: { model: 200 } } }
  const sample = {
    points: 10,
    value: 5,
    used: 0,
    missing: 0,
    reset: t,
    work: 200,
    workPoints: 10,
    checks: 2,
    absoluteError: 24,
  }
  const data = {
    plans: { A: 'plus' },
    balances: { A: { short: sample, week: { ...sample, value: 30 } } },
    partial: false,
    unmatched: 0,
  }
  const account = inspect(row, row.checkedAt, consumption(data))
  expect(account.short).toMatchObject({
    left: 90,
    basis: '预计重置',
    deduction: { points: 10, error: 12 },
  })
  expect(needsCheck(account)).toBe(true)
  expect(forecast([account], row.checkedAt, 5, 'custom', 1).included).toBe(0)
  const forecasted = forecast(
    [account],
    row.checkedAt,
    5,
    'custom',
    1,
    undefined,
    limits([account], data),
  )
  expect(forecasted.dual).toBe(true)
  expect(forecasted.points.flatMap((p) => p.inferred)).toContain('A')
  row.quota!.observed = row.checkedAt
  Object.assign(row.quota!.windows[1], { used_percent: 18, reset_at_ms: t + 7 * hour })
  row.activity.short!.work = {}
  expect(inspect(row, row.checkedAt, consumption(data)).short).toMatchObject({
    left: 82,
    reference: false,
    deduction: null,
  })
})

test('本地用量换算在总览和账号详情一致，校准建议不自动查询', async ({ page }) => {
  const row = structuredClone(fixture[1])
  row.id = '0'
  row.checkedAt = t
  row.quota!.observed = t - hour
  row.activity = {
    short: { unknown: false, work: { 'Astra · Standard': 90000 } },
    week: { unknown: false, work: { 'Sol · Fast': 2500 } },
  }
  await mount(page, 1, false, true, [row])
  await expect(page.locator('.limit-summary')).toContainText('$3.50')
  await expect(page.locator('.limit-summary')).toContainText('0.07 份')
  await page.getByRole('button', { name: /有余量 1/ }).click()
  await expect(page.getByRole('dialog')).toContainText('本账号同模型扣减 60 个百分点')
  await expect(page.getByRole('dialog')).toContainText('约 7% 剩余')
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: '更新与更多' }).click()
  await expect(page.getByRole('button', { name: /补查待确认或低余量 \(1\)/ })).toBeVisible()
  expect(
    await page.evaluate(() => (window as any).calls.filter(([p]: string[]) => p === 'api/refresh')),
  ).toEqual([])
})

test('账号直接进入列表，状态、搜索、重置排期与就地筛选保留同一批选择', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  await mount(page, 14, false, true)
  await expect(page.getByLabel('目标周利用率')).toHaveCount(0)
  await expect(page.getByText('查看需求推演')).toHaveCount(0)
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  await expect(page.getByRole('radiogroup', { name: '账号视图' })).toHaveCount(0)
  const rows = page.locator('.profiles tbody tr')
  await expect(rows).toHaveCount(14)
  await expect(rows.first()).toContainText('5H 受限')
  await expect(rows.nth(2).locator('.window-money')).toHaveCount(2)
  await expect(rows.nth(2).locator('.identity-info .usable')).toContainText('可用 $41')
  await expect(rows.nth(2).locator('.quota-lines')).not.toContainText('$41.00')
  await expect(rows.first().locator('.quota-lines .limit-bar')).toHaveCount(2)
  await expect(rows.first().locator('.quality [aria-label^="成功率"]')).toBeVisible()
  await expect(rows.first().locator('.quality [aria-label^="缓存命中率"]')).toBeVisible()
  await expect(rows.first().locator('.activity')).toContainText('10.4%')
  await expect(rows.first().locator('.purchase-cycle')).toContainText('¥1.23')
  await expect(rows.first().locator('td')).toHaveCount(6)
  expect(
    await page
      .locator('.paired-label')
      .evaluateAll((nodes) =>
        nodes.every(
          (n) =>
            n.lastElementChild!.getBoundingClientRect().left -
              n.firstElementChild!.getBoundingClientRect().right >
            10,
        ),
      ),
  ).toBe(true)
  await expect(rows.first().locator('.net-cost')).toHaveText('¥2.00')
  await expect(rows.nth(1).locator('.net-cost .credit')).toBeVisible()
  await expect(rows.first().locator('.account-link')).toHaveText(
    'sample-workspace-01@example.invalid',
  )
  await expect(rows.first().locator('.activity')).toContainText('失败 1')
  await expect(page.getByRole('combobox', { name: '账号范围' })).toHaveCount(0)
  await expect(page.getByRole('combobox', { name: '排序依据' })).toHaveCount(0)
  expect(await page.locator('.primary-tools').evaluate((el) => el.clientHeight)).toBeLessThan(48)
  expect(await rows.first().evaluate((el) => el.offsetHeight)).toBeLessThanOrEqual(70)

  const quick = page.getByRole('group', { name: '快速查看' })
  await expect(quick.getByRole('button', { name: /受限/ })).toContainText('2')
  await expect(rows.first().locator('.cells button')).toHaveCount(12)
  await expect(rows.first().locator('.cycle-meter')).toContainText('+2 天')
  await expect(rows.nth(2).locator('.price-pair')).toContainText('¥0')
  expect(
    await page
      .locator('.profiles .window-balance b, .profiles .window-money')
      .evaluateAll((els) => els.every((el) => el.clientWidth + 1 >= el.scrollWidth)),
  ).toBe(true)
  await expect(rows.nth(2).locator('.cycle-meter')).toContainText('免费补号')
  await rows.first().locator('.cells button').last().hover()
  await expect(rows.first().locator('.reading')).toContainText('× 1')
  await page.mouse.move(1, 1)
  await page.screenshot({ path: '../.runtime/accounts39.png', animations: 'disabled' })
  await rows.nth(2).locator('.account-link').click()
  await expect(page.getByRole('dialog')).toBeVisible()
  await expect(page.getByRole('radio', { name: '采购与交付' })).toBeVisible()
  expect(await page.locator('.account-detail').evaluate((el) => el.clientHeight)).toBeLessThan(590)
  await expect(page.getByRole('dialog').locator('.spend')).toContainText('净支出')
  await page.screenshot({ path: '../.runtime/detail39.png', animations: 'disabled' })
  await page.getByRole('radio', { name: '技术信息' }).click()
  await expect(page.locator('.technical')).toContainText('账号 ID')
  await page.screenshot({ path: '../.runtime/tech39.png', animations: 'disabled' })
  const reads = () =>
    page.evaluate(
      () =>
        (window as any).calls.filter(
          ([path]: string[]) => path === 'api/usage' || path === 'api/economics',
        ).length,
    )
  const before = await reads()
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: '排序与图表' }).click()
  await page.getByRole('radio', { name: '近 24 小时', exact: true }).click()
  await expect(rows.first().locator('.cells button')).toHaveCount(24)
  await page.getByRole('radio', { name: '近 5 小时', exact: true }).click()
  await page.getByRole('button', { name: '排序与图表' }).click()
  expect(await reads()).toBe(before)
  await quick.getByRole('button', { name: /受限/ }).click()
  await expect(rows).toHaveCount(2)
  await rows.first().getByRole('checkbox').press('Space')
  await page.getByRole('button', { name: /重置排期 ·/ }).click()
  await choose(page, '排期筛选', '可能恢复')
  await expect(page.locator('.slots')).toContainText('2 个账号')
  await expect(rows.first().getByRole('checkbox')).toBeChecked()
  await page.screenshot({ path: '../.runtime/resets29.png', animations: 'disabled' })
  await page.getByRole('button', { name: /重置排期 ·/ }).click()
  await quick.getByRole('button', { name: /全部/ }).click()
  await page.locator('[aria-controls=pool-filters]').click()
  await expect(page.getByRole('region', { name: '筛选账号' })).toBeVisible()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.locator('[aria-controls=pool-filters]').click()
  await page.getByPlaceholder('搜索名称或 ID').fill('workspace-03')
  await expect(rows).toHaveCount(1)
  await page.getByPlaceholder('搜索名称或 ID').fill('')
  await page.getByRole('button', { name: '清空选择' }).click()
  for (const width of [1560, 1280, 1080, 960, 941, 820, 390, 320]) {
    await page.setViewportSize({ width, height: 860 })
    await expect
      .poll(() =>
        page
          .locator('.profiles table')
          .evaluate((el) => el.getBoundingClientRect().right <= innerWidth + 1),
      )
      .toBe(true)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    expect(await page.locator('.account-link').first().getAttribute('title')).toContain(
      'workspace-01',
    )
    if ([1560, 1280, 390, 960, 941].includes(width))
      await page.screenshot({
        path: '../.runtime/accounts39-' + width + '.png',
        animations: 'disabled',
      })
  }
  await choose(page, '账号状态', '受限 · 2')
  await expect(rows).toHaveCount(2)
  expect(
    await page.evaluate(() =>
      (window as any).calls.filter(([path]: string[]) => path === 'api/refresh'),
    ),
  ).toHaveLength(0)
})

test('总览单入口、三图与成本时段联动，订阅沿用时段', async ({ page }) => {
  await page.clock.install({ time: new Date(t) })
  await page.setViewportSize({ width: 1440, height: 920 })
  await mount(page, 14, false, true)
  await expect(page.locator('.pulse-grid')).toContainText('2,176')
  await expect(page.locator('.timeline').first().locator(':scope > div')).toHaveCount(3)
  await expect(page.getByRole('combobox', { name: '账号范围' })).toHaveCount(0)
  await page.getByRole('button', { name: /全部账号 · 14/ }).click()
  await expect(page.getByRole('combobox', { name: '账号范围' })).toHaveCount(0)
  await expect(page.getByRole('region', { name: '筛选账号' })).toBeVisible()
  await page.getByRole('button', { name: /全部账号 · 14/ }).click()
  await page.screenshot({ path: '../.runtime/overview31.png', fullPage: true })
  for (const [period, count, bins] of [
    ['7 天', '7,000', 7],
    ['5 小时', '500', 5],
  ] as const) {
    await choose(page, '预测范围', period)
    await expect(page.locator('.pulse-grid')).toContainText(count)
    await expect(page.locator('.past').first().locator('button')).toHaveCount(bins)
    await expect(page.locator('.past .chart-caption').first()).toContainText(
      bins === 7 ? '0.7 份' : '0.56 份',
    )
    await expect(page.locator('.past').first().locator('button.hatched')).toHaveCount(
      bins === 7 ? 4 : 1,
    )
    await expect(page.locator('.week-forecast').first()).toContainText('未来 ' + period)
    await expect(page.locator('.short-forecast').first()).toContainText('未来 5 小时')
  }
  await page.getByRole('radio', { name: '订阅', exact: true }).click()
  await expect(page.getByRole('combobox', { name: '核算时段' })).toContainText('近 5 小时')
  expect(
    await page.evaluate(() =>
      (window as any).calls.filter(([path]: string[]) => path === 'api/refresh'),
    ),
  ).toHaveLength(0)
})
test('消耗未齐时短期沿用读数，过期和重置后不外推', () => {
  const row = structuredClone(fixture[0])
  row.checkedAt = t + 60000
  row.activity = { short: { unknown: true, work: {} }, week: { unknown: true, work: {} } }
  expect(inspect(row, row.checkedAt).short).toMatchObject({
    basis: '近期观测',
    left: 6,
    reference: true,
  })
  row.activity.short!.work = { Mock: 40 }
  expect(
    inspect(row, row.checkedAt, () => ({ points: 2, source: '同套餐', error: null })).short,
  ).toMatchObject({ basis: '近期观测', left: 4 })
  expect(inspect(row, t + 31 * 60000).short.left).toBeNull()
  row.quota!.windows[1].reset_at_ms = t + 1
  expect(inspect(row, row.checkedAt).short.left).toBeNull()
})

test('首次进入偏好缓存，手动读取绕过缓存，补查需单独开启', async ({ page }) => {
  await mount(page)
  const snapshots = () =>
    page.evaluate(() =>
      (window as any).calls
        .filter(([path]: string[]) => path === 'api/snapshot')
        .map(([, body]: [string, any]) => body.preferCache),
    )
  expect(await snapshots()).toEqual([true])
  await page.getByRole('button', { name: '更新与更多' }).click()
  await page.getByRole('button', { name: '重新读取', exact: true }).click()
  await expect.poll(snapshots).toEqual([true, false])
  await page.getByRole('radio', { name: '设置', exact: true }).click()
  await page.getByRole('radio', { name: '统计偏好' }).click()
  await page.getByRole('button', { name: '开启补查' }).click()
  await expect(page.getByText('自动补查额度 · 开启')).toBeVisible()
  await page.getByRole('button', { name: '关闭补查' }).click()
  await expect(page.getByText('自动补查额度 · 关闭')).toBeVisible()
  expect(
    await page.evaluate(() =>
      (window as any).calls.some(([path]: string[]) => path === 'api/refresh'),
    ),
  ).toBe(false)
})

test('复盘按需读取、脱敏、方案与窄屏', async ({ page }) => {
  await mount(page, 14, false, true)
  await page.getByRole('button', { name: '运行复盘' }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.getByText(/净恢复 69 点/)).toBeVisible()
  await page.screenshot({ path: '../.runtime/review148.png' })
  await dialog.getByRole('button', { name: '账号质量' }).click()
  await expect(dialog.getByText(/321 次/)).toBeVisible()
  await dialog.getByRole('button', { name: '来源核算' }).click()
  await expect(dialog.getByText('API Key', { exact: true })).toBeVisible()
  await dialog.getByRole('button', { name: '生成脱敏复盘摘要' }).click()
  const s = await dialog.getByLabel('脱敏复盘摘要').inputValue()
  expect(s).not.toContain('sample-workspace')
  expect(JSON.parse(s).events[0]).not.toHaveProperty('id')
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: '补号与退役模拟' }).click()
  await expect(dialog.getByText('+5', { exact: true })).toBeVisible()
  await dialog.locator('summary').filter({ hasText: '模拟退役' }).click()
  await dialog.getByRole('checkbox').first().check()
  await expect(dialog.locator('summary').filter({ hasText: '模拟退役' })).toContainText('已选 1 个')
  await page.screenshot({ path: '../.runtime/plan148.png' })
  await page.setViewportSize({ width: 390, height: 844 })
  await page.screenshot({ path: '../.runtime/plan148mobile.png' })
  await expect
    .poll(() => dialog.evaluate((e) => e.scrollWidth - e.clientWidth))
    .toBeLessThanOrEqual(2)
  expect(
    await page.evaluate(() => (window as any).calls.filter((x: any) => x[0] === 'api/refresh')),
  ).toHaveLength(0)
})
