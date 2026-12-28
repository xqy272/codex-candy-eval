import { test, expect, type Page } from '@playwright/test'
import {
  dayMs,
  lifeStats,
  newPurchase,
  replacementOptions,
  invested,
  type LifeReport,
} from '../lifespan'
import {
  projectedPurchase,
  purchaseGroups,
  purchaseTotals,
  resetGroups,
  survival,
  dailyCosts,
} from '../purchaseBook'
const base: LifeReport = {
  id: 'sample',
  today: 100,
  start: 55 * dayMs,
  end: 100 * dayMs + 2 * 3600000,
  first: null,
  last: null,
  version: null,
  offset: 0,
  purchase: null,
  defaults: [60, 30],
  active: 0,
  cycles: [],
  requests: 0,
  success: 0,
  input: 0,
  output: 0,
  tokens: 0,
  known: 0,
  usage: 0,
  usd: 0,
  gaps: 0,
  early: 0,
  rollbacks: 0,
  partial: false,
  truncated: false,
  quotaPartial: false,
}

test('默认按 30 天估算，首次成功日按账号时区取值', () => {
  const p = newPurchase(base)
  expect(p).toMatchObject({ start: 100, price: 60, days: 30, last: null })
  expect(lifeStats({ ...base, purchase: p })).toMatchObject({
    deadline: 129,
    work: 60,
    elapsed: 1,
    calendarCost: 60,
  })
  expect(newPurchase({ ...base, first: 89 * dayMs + 23 * 3600000, offset: 480 }).start).toBe(90)
})
test('续费和重置卡按累计投入计算，手动截止后日均不再变化，草稿不修改历史', () => {
  const p = newPurchase(base)
  p.start = 91
  p.cards = 1
  p.cardCost = 3
  p.charges = [
    { day: 93, kind: 'renewal', amount: 24 },
    { day: 94, kind: 'card', amount: 3 },
  ]
  expect(invested(p)).toBe(90)
  expect(lifeStats({ ...base, purchase: p })).toMatchObject({
    elapsed: 10,
    calendarCost: 9,
    work: 90,
    deadline: 150,
  })
  p.last = 95
  expect(lifeStats({ ...base, purchase: p, today: 180 })).toMatchObject({
    elapsed: 5,
    calendarCost: 18,
  })
  const draft = newPurchase({ ...base, purchase: p })
  draft.charges?.splice(0, 1)
  expect(invested(p)).toBe(90)
})

async function openDelivery(page: Page, batch = false, free = false) {
  await page.addInitScript(
    ({ base, batch, free }) => {
      const w = window as any
      const t = Date.now()
      const row = {
        id: base.id,
        enabled: false,
        name: 'Example',
        groups: [],
        quota: null,
        profile: { auth: 'oauth', plan: 'plus', state: 'active' },
      }
      w.writes = []
      const rows = batch
        ? ['Alpha', 'Beta', 'Registered', 'Incomplete'].map((id) => ({ ...row, id, name: id }))
        : [row]
      const old = Array.from({ length: 4 }, (_, i) => ({
        ...base,
        id: 'old' + i,
        today: Math.floor(t / 86400000),
        archived: true,
        identity: { label: 'former' + i, plan: 'plus', seen: t - 1000, freeSince: t },
      }))
      if (free)
        rows.push(
          ...old.map((r) => ({
            ...row,
            id: r.id,
            name: r.id,
            profile: { ...row.profile, plan: 'free' },
          })),
        )
      const ledger = new Map<string, unknown>()
      ledger.set('Registered', {
        price: 60,
        days: 30,
        grace: 0,
        cards: 0,
        cardCost: 0,
        start: 96,
        last: null,
        offset: 0,
      })
      let purchase: any = null
      w.codexProxyPlugin = {
        request: async (input: any) => {
          const body = JSON.parse(new TextDecoder().decode(input.body))
          const send = (v: any, status = 200) => ({
            status,
            body: new TextEncoder().encode(JSON.stringify(v)).buffer,
          })
          switch (input.path) {
            case 'api/snapshot':
              return send({ end: t, instance: 'test', rows, keys: [], next: null })
            case 'api/history':
              return send({
                rows: rows.map((row) => ({
                  id: row.id,
                  week: { increases: [], ends: [] },
                  short: { increases: [], ends: [] },
                })),
              })
            case 'api/views':
              return send({ items: [], version: null })
            case 'api/journal':
              return send({ data: { days: {}, enabled: false } })
            case 'api/purchases':
              return send({ rows: free ? old : [] })
            case 'api/sites': {
              if (body.rules) {
                w.savedRules = body.rules
                return send({ saved: true })
              }
              const stats = {
                success: 4,
                failed: 1,
                other: 0,
                delivered: 4,
                tokens: 520,
                metered: 4,
                last: t,
              }
              return send({
                end: t,
                rules: w.savedRules ?? [],
                rows: [
                  { site: '站点甲', paid: false, stats },
                  { site: '', paid: false, stats },
                ],
                details: [{ site: '站点甲', paid: false, id: 'sample', model: 'Fixture', stats }],
              })
            }
            case 'api/lifespan': {
              if (body.expireFree) {
                w.writes.push(body)
                if (body.id === 'old2') return send({}, 409)
                return send({
                  ...old.find((r) => r.id === body.id),
                  version: 1,
                  closure: { reason: 'expired', last: body.expireFree },
                })
              }
              if (batch) {
                const item = (id: string) => ({
                  ...base,
                  id,
                  purchase: ledger.get(id) ?? null,
                  version: ledger.has(id) ? 1 : null,
                  first: id === 'Alpha' ? 95 * 86400000 : null,
                  partial: id === 'Incomplete',
                })
                if (body.purchase) {
                  w.writes.push(body)
                  if (body.id === 'Beta') return send({}, 409)
                  ledger.set(body.id, body.purchase)
                  return send({ saved: 1 })
                }
                return send(body.ids ? { rows: body.ids.map(item) } : item(body.id))
              }
              if (body.purchase) {
                w.writes.push(body.purchase)
                if (w.writes.length > 2) return send({}, 409)
                purchase = body.purchase
                return send({ saved: w.writes.length })
              }
              const today = Math.floor((t + body.offset * 60000) / 86400000)
              return send({
                ...base,
                purchase,
                version: w.writes.length || null,
                offset: body.offset,
                today,
                first: t - 9 * 86400000,
                last: t - 5 * 86400000,
                active: 3,
                success: 12,
                requests: 12,
                priced: 12,
                usage: 12,
                reference: 22.3,
              })
            }
            default:
              return send({}, 502)
          }
        },
      }
    },
    { base, batch, free },
  )
  await page.goto('/')
  await page.getByRole('radio', { name: '订阅', exact: true }).click()
  await page.getByRole('radio', { name: '账号交付与采购台账', exact: true }).click()
}

test('批量首购逐项确认，仅写入完整且未登记账号，冲突只提示核对', async ({ page }) => {
  await openDelivery(page, true)
  await page.getByRole('button', { name: '批量登记', exact: true }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('Alpha')
  await expect(dialog).toContainText('Beta')
  await expect(dialog).not.toContainText('Registered')
  await expect(dialog).not.toContainText('Incomplete')
  await dialog.getByLabel('首购单价', { exact: true }).fill('35')
  await dialog.getByText('Alpha', { exact: true }).click()
  await expect(dialog).toContainText('已选 1 / 2 个')
  await dialog.getByRole('button', { name: '全选', exact: true }).click()
  await dialog.getByRole('button', { name: '确认登记 2 个账号' }).click()
  await expect(dialog).toContainText('未确认保存')
  await expect(dialog).toContainText('已确认 1 / 2 个')
  await dialog.getByRole('button', { name: '完成', exact: true }).click()
  await page.getByRole('button', { name: '重试 1 个失败账号' }).click()
  await page.getByRole('combobox', { name: '查找采购账号' }).click()
  await expect(page.getByRole('option', { name: 'Beta', exact: true })).toBeVisible()
  const writes = await page.evaluate(() => (window as any).writes)
  expect(writes).toHaveLength(2)
  expect(writes).toEqual(
    expect.arrayContaining([
      expect.objectContaining({
        id: 'Alpha',
        version: null,
        purchase: expect.objectContaining({ price: 35, start: 95, days: 30 }),
      }),
      expect.objectContaining({
        id: 'Beta',
        version: null,
        purchase: expect.objectContaining({ price: 35, start: 100, days: 30 }),
      }),
    ]),
  )
})

test('停用账号只填价格即可保存，追加两笔费用后读回，冲突不自动重试', async ({ page }) => {
  await openDelivery(page)
  await page.getByRole('combobox', { name: '查找采购账号' }).click()
  await page.getByRole('option', { name: 'Example', exact: true }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('修改价格', { exact: true }).click()
  await dialog.getByLabel('实付采购价', { exact: true }).fill('70')
  await dialog.getByText('保存账号周期').click()
  await expect(dialog).toContainText('持续统计中')
  await expect(dialog).toContainText('¥7.00')
  expect(await page.evaluate(() => (window as any).writes[0])).toMatchObject({
    price: 70,
    last: null,
    days: 30,
  })
  await dialog.getByText('追加续费').click()
  await dialog.getByLabel('追加金额 1', { exact: true }).fill('12')
  await dialog.getByText('追加重置卡').click()
  await dialog.getByLabel('追加金额 2', { exact: true }).fill('8')
  await dialog.getByText('保存账号周期').click()
  await expect(dialog).toContainText('¥90.00')
  await expect(dialog).toContainText('¥9.00')
  await expect(dialog.locator('.timeline-life .event')).toHaveCount(3)
  await expect(dialog.locator('input')).toHaveCount(0)
  await page.screenshot({ path: '../.runtime/purchase27.png', fullPage: true })
  await dialog.getByText('编辑周期').click()
  await dialog.getByText('保存账号周期').click()
  await expect(dialog).toContainText('未确认保存')
  await expect(dialog.getByRole('button', { name: '保存账号周期' })).toBeDisabled()
  expect(await page.evaluate(() => (window as any).writes.length)).toBe(3)
})

test('窄屏账号侧栏可直接登记，切换技术信息再返回保留输入', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 840 })
  await openDelivery(page)
  await page.getByRole('radio', { name: '总览', exact: true }).click()
  await page.getByRole('button', { name: /停用 1/ }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('Example')
  await expect(dialog).not.toContainText('账号 ID')
  await dialog.getByRole('radio', { name: '采购与交付' }).click()
  await dialog.getByText('修改价格', { exact: true }).click()
  await dialog.getByLabel('实付采购价', { exact: true }).fill('88')
  await dialog.getByRole('radio', { name: '技术信息' }).click()
  await expect(dialog).toContainText('账号 ID')
  await dialog.getByRole('radio', { name: '采购与交付' }).click()
  await dialog.getByText('保存账号周期').click()
  await expect(dialog).toContainText('¥88.00')
  expect(await dialog.evaluate((n) => n.scrollWidth <= n.clientWidth + 1)).toBe(true)
  expect(await page.evaluate(() => (window as any).writes)).toMatchObject([{ price: 88, days: 30 }])
  await page.setViewportSize({ width: 1440, height: 900 })
  await expect(dialog.locator('input')).toHaveCount(0)
  await page.screenshot({ path: '../.runtime/delivery39.png', animations: 'disabled' })
})

test('实测延长时长不预填，补号与原号合并，迟到退款只抵一次', () => {
  const p = { ...newPurchase(base), start: 50, last: 82 }
  const first = {
    ...base,
    id: 'a',
    purchase: { ...p, charges: [{ day: 94, kind: 'refund' as const, amount: 20 }] },
    tokens: 1,
    input: 900,
    output: 100,
    usage: 1,
    cycles: [{ reset: 0, plan: 'plus', points: 60 }],
  }
  const replacement = {
    ...first,
    id: 'b',
    purchase: { ...p, start: 83, last: null, replaces: 'a', price: 0 },
    cycles: [{ reset: 1, plan: 'plus', points: 40 }],
  }
  expect(lifeStats(first).days).toBe(3)
  expect(lifeStats({ ...first, purchase: { ...p, last: 88 } }).days).toBe(9)
  const groups = purchaseGroups([replacement, first])
  expect(groups).toHaveLength(1)
  expect(groups[0].stats).toMatchObject({
    paid: 60,
    returned: 20,
    net: 40,
    replacements: 1,
    unit: 40,
    input: 1800,
    output: 200,
    million: 20000,
  })
  expect(purchaseTotals([first, { ...replacement, partial: true }]).million).toBeNull()
  expect(
    survival([first, replacement, { ...first, purchase: { ...p, last: null } }], 30),
  ).toMatchObject({ eligible: 1, reached: 1 })
})
test('提前变化只合并同档重叠观测，恢复量不加进消耗', () => {
  const event = { from: 100, at: 200, expected: 500, next: 700, plan: 'plus', restored: 50 }
  const groups = resetGroups([
    base,
    { ...base, id: 'a', resets: [event] },
    { ...base, id: 'b', resets: [{ ...event, at: 210 }] },
    { ...base, id: 'c', resets: [{ ...event, restored: null }] },
  ])
  expect(groups).toHaveLength(2)
  expect(groups.find((g) => g.events.length === 2)?.restored).toBe(100)
  const daily = dailyCosts([
    {
      ...base,
      asOf: 100 * dayMs,
      daily: Array.from({ length: 30 }, (_, i) => [2, i === 29 ? -20 : 0]),
    },
  ])
  expect(daily[0].total).toBe(-18)
  expect(daily.reduce((n, d) => n + d.total, 0)).toBe(40)
})
test('采购账本在窄屏展示历史登记、逐日摊销、退款和补录入口', async ({ page }) => {
  await openDelivery(page)
  await page.evaluate((base) => {
    const bridge = (window as any).codexProxyPlugin
    const request = bridge.request
    const row = {
      ...base,
      archived: true,
      id: 'history-000001',
      input: 100,
      output: 80,
      active: 8,
      usage: 1,
      tokens: 1,
      version: 1,
      asOf: Date.now(),
      purchase: {
        price: 60,
        days: 30,
        start: 60,
        last: 95,
        offset: 0,
        grace: 0,
        cards: 0,
        cardCost: 0,
        charges: [{ kind: 'refund', day: 99, amount: 10 }],
      },
      daily: Array.from({ length: 30 }, () => [2, 0]),
      periods: [2, 14, 60],
    }
    bridge.request = (arg: any) =>
      arg.path === 'api/purchases'
        ? { status: 200, body: new TextEncoder().encode(JSON.stringify({ rows: [row] })).buffer }
        : request(arg)
  }, base)
  await page.setViewportSize({ width: 320, height: 800 })
  await page.getByRole('radio', { name: '成本与额度' }).click()
  await page.getByRole('button', { name: '重新计算', exact: true }).click()
  await page.getByRole('radio', { name: '账号交付' }).click()
  const book = page.locator('.book')
  await expect(book).toContainText('实付 ¥60.00 · 退款 ¥10.00')
  await expect(book).toContainText('交付 180 Token')
  await book.getByText(/近 30 天逐日花销/).click()
  await expect(book.locator('.day.entry')).toHaveCount(10)
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await expect(book.getByText('手动补记采购')).toHaveCount(0)
  await book.getByLabel('查找采购', { exact: true }).fill('不存在的旧账')
  await book.getByText('手动补记采购').click()
  const dialog = page.getByRole('dialog', { name: '手动补记采购' })
  await expect(dialog.getByText('确认封禁')).toHaveCount(0)
  await expect(dialog.getByText('登记退款')).toHaveCount(0)
  const paid = dialog.getByLabel('实付采购价', { exact: true })
  await paid.fill('1')
  await paid.blur()
  await dialog.getByText('登记退款').click()
  await dialog.getByLabel('追加金额 1', { exact: true }).fill('10')
  await dialog.getByLabel('追加金额 1', { exact: true }).blur()
  await expect(dialog).toContainText('退款不能超过当日累计实付')
  await dialog.getByLabel('实付采购价', { exact: true }).fill('60')
  await dialog.getByLabel('实付采购价', { exact: true }).blur()
  await expect(dialog).toContainText('累计投入 ¥50.00')
  const start = dialog.getByRole('textbox', { name: '开始使用日', exact: true })
  await start.fill(new Date(60 * 86400000).toISOString().slice(0, 10))
  await start.press('Enter')
  await dialog.getByText('补记一笔历史采购').click()
  await expect(dialog).toContainText('疑似重复采购')
  await expect(dialog.getByText('保存账号周期')).toBeDisabled()
  await dialog.getByText('核对过了，这是另一笔采购').click()
  await expect(dialog.getByText('保存账号周期')).toBeEnabled()
  await dialog.getByLabel('移除费用 1').click()
  await dialog.getByText('取消', { exact: true }).click()
  await dialog.getByText('关联补号', { exact: true }).click()
  await dialog.getByRole('combobox', { name: '补号关联' }).click()
  await page.getByRole('option', { name: /历史账号/ }).click()
  await expect(dialog).toContainText('免费补号填 0')
  await expect(dialog).toContainText('累计投入 ¥0.00')
  await dialog.getByRole('button', { name: '保存账号周期' }).click()
  expect(await page.evaluate(() => (window as any).writes[0])).toMatchObject({
    replaces: 'history-000001',
    price: 0,
    days: 30,
  })
})

test('设置价格和首次成功自动估算，超期保留原价，实付覆盖且不修改原记录', () => {
  const t = 100 * dayMs
  const r = { ...base, first: 65 * dayMs, last: 99 * dayMs, defaults: [35, 30] as [number, number] }
  const est = projectedPurchase(r, t)
  expect(est.purchase).toMatchObject({ price: 35, start: 65, days: 30 })
  expect(est.periods?.[0]).toBe(0)
  expect(est.periods?.[2]).toBeCloseTo((35 * 25) / 30)
  expect(lifeStats(r).dailyRate).toBe(1)
  expect(r.purchase).toBeNull()
  expect(projectedPurchase({ ...r, partial: true }, t).purchase).toBeNull()
  expect(projectedPurchase({ ...r, defaults: null }, t).purchase).toBeNull()
  const paid = { ...r, purchase: { ...newPurchase(r), price: 48 } }
  expect(projectedPurchase(paid, t)).toBe(paid)
})
test('14 号批量失败保留重试入口，不自动串行重放；按需模式不预读重报表', async ({ page }) => {
  await page.clock.install()
  await page.addInitScript(() => {
    const w = window as any
    const t = Date.now()
    const rows = Array.from({ length: 14 }, (_, i) => ({
      id: 'test' + i,
      name: 'test' + i,
      enabled: true,
      groups: [],
      profile: { auth: 'oauth', plan: 'plus', state: 'active' },
      quota: null,
    }))
    w.paths = []
    w.codexProxyPlugin = {
      request: async (q: any) => {
        const b = JSON.parse(new TextDecoder().decode(q.body))
        w.paths.push(q.path)
        const send = (data: any, status = 200) => ({
          status,
          body: new TextEncoder().encode(JSON.stringify(data)).buffer,
        })
        switch (q.path) {
          case 'api/snapshot':
            return send({ rows, end: t, instance: 'fixture', next: null, keys: [] })
          case 'api/history':
            return send({
              rows: b.ids.map((id: string) => ({
                id,
                week: { increases: [], ends: [] },
                short: { increases: [], ends: [] },
              })),
            })
          case 'api/views':
            return send({ items: [], version: null })
          case 'api/journal':
            return send({ data: { days: {}, enabled: false } })
          case 'api/purchases':
            return send({ rows: [] })
          default:
            return send({}, 502)
        }
      },
    }
  })
  await page.goto('/')
  await page.getByRole('radio', { name: '订阅', exact: true }).click()
  await page.getByRole('radio', { name: '账号交付' }).click()
  await expect(page.getByText('重试 14 个失败账号')).toBeVisible()
  await page.clock.fastForward(8000)
  const paths: string[] = await page.evaluate(() => (window as any).paths)
  expect(paths.filter((p) => p === 'api/lifespan')).toHaveLength(1)
  expect(paths.filter((p) => p === 'api/research' || p === 'api/trends')).toHaveLength(0)
})

test('旧账号按原 ID 改名和查找用量，不自动写入实付或新增账号', async ({ page }) => {
  await openDelivery(page)
  await page.evaluate((base) => {
    const w = window as any
    const bridge = w.codexProxyPlugin,
      request = bridge.request
    const row = {
      ...base,
      id: 'former-ab0019',
      archived: true,
      partial: true,
      quotaPartial: true,
      end: 0,
      defaults: [35, 28],
      formerPrice: { first: 1000, last: 2000, price: 35, days: 28, individual: true },
    }
    w.repairs = []
    bridge.request = (arg: any) => {
      const q = JSON.parse(new TextDecoder().decode(arg.body))
      const send = (value: any) => ({
        status: 200,
        body: new TextEncoder().encode(JSON.stringify(value)).buffer,
      })
      if (arg.path === 'api/purchases') return send({ rows: [row] })
      if (arg.path === 'api/archive-note') {
        w.repairs.push(q)
        Object.assign(row, { alias: q.alias, note: q.note, noteVersion: 1 })
        return send(row)
      }
      if (arg.path === 'api/lifespan' && q.recover) {
        w.repairs.push(q)
        return send({
          ...row,
          partial: false,
          first: 80 * 86400000,
          last: 90 * 86400000,
          end: 100 * 86400000,
          success: 2,
          active: 2,
          usage: 2,
          tokens: 2,
          input: 900,
          output: 100,
          recovery: 'found',
          recovered: true,
        })
      }
      return request(arg)
    }
  }, base)
  await page.getByRole('radio', { name: '成本与额度' }).click()
  await page.getByRole('button', { name: '重新计算', exact: true }).click()
  await page.getByRole('radio', { name: '账号交付' }).click()
  await page.getByText('查找与补全').click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('former-ab0019')
  await expect(dialog).toContainText('历史单号价 ¥35.00 / 28 天')
  await dialog.getByText('补录采购', { exact: true }).click()
  await expect(dialog.getByRole('textbox', { name: '开始使用日', exact: true })).toHaveValue('')
  await dialog.getByText('取消', { exact: true }).click()
  await dialog.getByText('编辑名称与备注').click()
  await dialog.getByLabel('历史账号名称').fill('十二月原号')
  await dialog.getByLabel('历史账号备注').fill('售后核对')
  await dialog.getByText('保存名称与备注').click()
  await expect(dialog).toContainText('十二月原号 · ab0019')
  await dialog.getByText('查找 CPR 历史').click()
  await expect(dialog).toContainText('已找回 CPR')
  await expect(dialog).toContainText('1,000')
  await dialog.getByText('结束周期').click()
  await dialog.getByText('确认封禁').click()
  await expect(dialog.getByLabel('实付采购价', { exact: true })).toHaveValue('35')
  await expect(dialog.getByRole('textbox', { name: '开始使用日', exact: true })).toHaveValue(
    '1970-03-22',
  )
  await expect(dialog.getByRole('textbox', { name: '最后有效日', exact: true })).toHaveValue(
    '1970-04-01',
  )
  expect(await page.evaluate(() => (window as any).repairs)).toMatchObject([
    { id: 'former-ab0019', alias: '十二月原号' },
    { id: 'former-ab0019', recover: true },
  ])
  expect(await page.evaluate(() => (window as any).writes)).toHaveLength(0)
})

test('补号优先异常原号，排除在册、已被接替和链上后继，原号无采购时只计一次估算', () => {
  const p = { ...newPurchase(base), start: 65, last: 90 }
  const gone: LifeReport = {
    ...base,
    id: 'gone',
    archived: true,
    partial: true,
    defaults: [35, 30],
  }
  const rows: LifeReport[] = [
    gone,
    { ...base, id: 'active' },
    { ...base, id: 'expired', purchase: { ...p, reason: 'expired' } },
    { ...base, id: 'ban', purchase: { ...p, reason: 'banned' } },
    { ...base, id: 'taken', purchase: p },
    { ...base, id: 'next', purchase: { ...p, replaces: 'taken' } },
    { ...base, id: 'end', purchase: { ...p, replaces: 'next' } },
  ]
  const options = replacementOptions(rows, 'active', (id) => id)
  expect(options.map((o) => o.value)).toEqual(['ban', 'end', 'gone', 'expired'])
  expect(replacementOptions(rows, 'taken', (id) => id).map((o) => o.value)).toEqual([
    'ban',
    'gone',
    'expired',
  ])
  const original: LifeReport = { ...gone, closure: { reason: 'early', last: 90, offset: 0 } }
  const child = {
    ...base,
    id: 'new',
    purchase: { ...p, last: null, start: 90, replaces: 'gone', price: 5 },
  }
  const groups = purchaseGroups([original, child])
  expect(groups).toHaveLength(1)
  expect(groups[0].stats).toMatchObject({ net: 40, undated: 1, replacements: 1 })
  expect(purchaseTotals([{ ...original, defaults: null }, child])).toMatchObject({
    net: 5,
    unknownPrice: 1,
    million: null,
  })
  const dated = projectedPurchase(
    { ...original, partial: false, first: 81 * dayMs, last: 89 * dayMs },
    101 * dayMs,
  )
  expect(dated.periods?.[2]).toBeCloseTo(35)
  expect(dated.purchase?.last).toBe(90)
})
test('正常到期默认隐藏，未登记历史账号可从新账号直接结束并关联', async ({ page }) => {
  await openDelivery(page)
  await page.evaluate((base) => {
    const bridge = (window as any).codexProxyPlugin,
      request = bridge.request
    const t = Date.now(),
      today = Math.floor((t - new Date().getTimezoneOffset() * 60000) / 86400000)
    const gone = {
      ...base,
      id: 'former-000123',
      version: null,
      today,
      archived: true,
      partial: true,
      end: 0,
      defaults: [35, 30],
    }
    const expired = {
      ...gone,
      id: 'former-000456',
      version: 1,
      purchase: {
        last: today - 10,
        start: today - 39,
        reason: 'expired',
        price: 60,
        offset: 0,
        days: 30,
        grace: 0,
        cards: 0,
        cardCost: 0,
      },
    }
    let saved: any
    const send = (v: any) => ({
      status: 200,
      body: new TextEncoder().encode(JSON.stringify(v)).buffer,
    })
    bridge.request = async (arg: any) => {
      const body = JSON.parse(new TextDecoder().decode(arg.body))
      if (arg.path === 'api/purchases') return send({ rows: [gone, expired] })
      if (arg.path === 'api/lifespan' && body.purchase) {
        saved = body.purchase
        ;(window as any).linkRequest = body
        return send({
          saved: 1,
          closedVersion: 1,
          origin: { ...gone, version: 1, closure: body.origin },
        })
      }
      if (arg.path === 'api/lifespan' && saved)
        return send({ ...base, today, purchase: saved, version: 1 })
      return request(arg)
    }
  }, base)
  await page.getByRole('radio', { name: '成本与额度' }).click()
  await page.getByRole('button', { name: '重新计算', exact: true }).click()
  await page.getByRole('radio', { name: '账号交付' }).click()
  await page.getByRole('combobox', { name: '查找采购账号' }).click()
  await page.getByRole('option', { name: 'Example', exact: true }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('关联补号', { exact: true }).click()
  const combo = dialog.getByRole('combobox', { name: '补号关联' })
  await combo.click()
  await expect(page.getByRole('option', { name: /000123/ })).toBeVisible()
  await expect(page.getByRole('option', { name: /000456/ })).toHaveCount(0)
  await page.getByRole('option', { name: /000123/ }).click()
  await expect(dialog).toContainText('历史价 ¥35.00 估算')
  await dialog.getByText('显示正常到期').click()
  await combo.click()
  await expect(page.getByRole('option', { name: /000456.*正常到期/ })).toBeVisible()
  await page.getByRole('option', { name: /000123/ }).click()
  await dialog.getByRole('combobox', { name: '原号结束原因' }).click()
  await page.getByRole('option', { name: '提前失效' }).click()
  await expect(dialog.getByRole('button', { name: '确认结束并关联补号' })).toBeDisabled()
  await dialog.getByText('与补号开始日相同').click()
  await dialog.getByText('确认结束并关联补号').click()
  await expect(dialog).toContainText('已确认原号结束并关联补号')
  const req = await page.evaluate(() => (window as any).linkRequest)
  expect(req).toMatchObject({
    id: 'sample',
    purchase: { price: 0, replaces: 'former-000123' },
    origin: { id: 'former-000123', version: null, last: req.purchase.start, reason: 'early' },
  })
  await dialog.getByRole('button', { name: '关闭', exact: true }).click()
  await expect(page.locator('.book')).toContainText('1 个补号')
  await expect(page.locator('.book')).toContainText('历史价估算 ¥35.00')
})

test('封禁原号按有效跨度结算，滚动窗口与本地日使用同一时点', () => {
  const at = 101 * dayMs + 265 * 60000
  const closed: LifeReport = {
    ...base,
    today: 101,
    offset: 480,
    first: 97 * dayMs,
    last: 100 * dayMs,
    active: 4,
    closure: { last: 100, offset: 480, reason: 'banned' },
    defaults: [32, 24],
    input: 234080065,
    usage: 1414,
    tokens: 1394,
    priced: 1336,
  }
  expect(lifeStats(closed)).toMatchObject({ dailyRate: 8, elapsed: 4, days: -20, ended: true })
  const projected = projectedPurchase(closed, at)
  expect(projected.periods?.[0]).toBeCloseTo(0.6435185)
  expect(projected.periods?.[1]).toBe(32)
  expect(purchaseTotals([projected])).toMatchObject({ net: 32, million: null, hundred: null })
  const calendar = dailyCosts([projected], 480)
  expect(calendar[1].total).toBeCloseTo(28)
  const child: LifeReport = {
    ...base,
    purchase: { ...newPurchase(base), start: 101, price: 0, replaces: closed.id },
    id: 'new',
    asOf: at - 100000,
    schedule: {
      start: 101 * dayMs,
      end: 102 * dayMs,
      terms: [],
      events: [[at - 50000, -10]],
      loss: 0,
    },
  }
  const aligned = projectedPurchase(child, at)
  expect(aligned.asOf).toBe(at)
  expect(dailyCosts([aligned, projected])[0].total).toBeCloseTo(-9.3564815)
  expect(closed.purchase).toBeNull()
})

test('已封禁的历史单号显示结算日均和原计划，不再提示重复登记', async ({ page }) => {
  await openDelivery(page)
  await page.evaluate((b) => {
    const bridge = (window as any).codexProxyPlugin
    const request = bridge.request
    bridge.request = async (arg: any) => {
      if (arg.path !== 'api/purchases') return request(arg)
      const row = {
        ...b,
        id: 'fixture-ab0019',
        defaults: [32, 24],
        first: 96 * 86400000,
        last: 99 * 86400000,
        archived: true,
        closure: { last: 99, reason: 'banned', offset: 0 },
        active: 4,
        quotaDeferred: true,
        quotaPartial: true,
        formerPrice: {
          individual: true,
          price: 32,
          days: 24,
          first: 96 * 86400000,
          last: 96 * 86400000,
        },
      }
      return { status: 200, body: new TextEncoder().encode(JSON.stringify({ rows: [row] })).buffer }
    }
  }, base)
  await page.getByRole('radio', { name: '成本与额度' }).click()
  await page.getByRole('button', { name: '重新计算', exact: true }).click()
  await page.getByRole('radio', { name: '账号交付' }).click()
  await page.getByRole('button', { name: /历史账号 · ab0019/ }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('结算日均净投入')
  await expect(dialog).toContainText('¥8.00')
  await expect(dialog).toContainText('原计划至')
  await expect(dialog).not.toContainText('尚未登记实付')
  await expect(dialog).not.toContainText('额度历史未读完')
  expect(await page.evaluate(() => (window as any).writes)).toHaveLength(0)
})

test('账号详情按需查找异常原号，保留在册与到期筛选', async ({ page }) => {
  await openDelivery(page)
  await page.getByRole('radio', { name: '账号', exact: true }).click()
  await page.evaluate((base) => {
    const bridge = (window as any).codexProxyPlugin
    const request = bridge.request
    ;(window as any).originReads = 0
    bridge.request = async (req: any) => {
      if (req.path === 'api/purchases') (window as any).originReads++
      return req.path === 'api/purchases'
        ? {
            status: 200,
            body: new TextEncoder().encode(
              JSON.stringify({
                rows: [
                  {
                    ...base,
                    archived: true,
                    id: 'former-4c53b4',
                    closure: { last: 95, reason: 'banned', offset: 0 },
                  },
                  {
                    ...base,
                    archived: true,
                    id: 'former-ea6d82',
                    closure: { last: 95, reason: 'expired', offset: 0 },
                  },
                ],
              }),
            ).buffer,
          }
        : request(req)
    }
  }, base)
  await page.locator('.profiles .account-link').first().click()
  await page.getByRole('radio', { name: '采购与交付' }).click()
  await expect(page.getByRole('button', { name: '关联补号', exact: true })).toBeVisible()
  await page.getByRole('button', { name: '修改价格', exact: true }).click()
  await page.getByRole('button', { name: '取消', exact: true }).click()
  expect(await page.evaluate(() => (window as any).originReads)).toBe(0)
  await page.getByRole('button', { name: '关联补号', exact: true }).click()
  await page.getByRole('combobox', { name: '补号关联' }).click()
  await expect(page.getByRole('option', { name: /4c53b4/ })).toBeVisible()
  expect(await page.evaluate(() => (window as any).originReads)).toBe(1)
  await expect(page.getByRole('option', { name: /ea6d82/ })).toHaveCount(0)
})

test('重置发现相隔七小时，按共同新期限合并，排除不重叠账号', () => {
  const e = { from: 100, at: 1000, expected: dayMs, next: 7 * dayMs, plan: 'plus', restored: 70 }
  const groups = resetGroups(
    [0, 1, 2].map((i) => ({
      ...base,
      id: String(i),
      resets: [
        { ...e, at: e.at + i * 7 * 3600000, from: i === 2 ? 5000 : 100, next: e.next + i * 30000 },
      ],
    })),
  )
  expect(groups.map((g) => g.events.length)).toEqual([1, 2])
})

test('四个降级与一个暂时停用分开，冲突保留待核对且不写实付', async ({ page }) => {
  await openDelivery(page, false, true)
  await expect(page.getByText(/停用 5 个/)).toBeVisible()
  await page.getByText('全选候选').click()
  await page.getByText('核对 4 个账号的最后有效日').click()
  const field = page.getByRole('textbox', { name: '共同最后有效日' })
  await field.fill(new Date(Date.now() - 86400000).toISOString().slice(0, 10))
  await field.press('Enter')
  await page.getByText('应用到已选账号').click()
  await page.getByText('确认 4 个账号正常到期').click()
  await expect(page.getByText(/old2 · 未确认/)).toBeVisible()
  await expect(page.getByText(/付费转 Free · 1 个待核对/)).toBeVisible()
  const writes = await page.evaluate(() => (window as any).writes)
  expect(writes.map((v: any) => v.id)).toEqual(['old0', 'old1', 'old2', 'old3'])
  expect(writes.every((v: any) => v.expireFree && !v.purchase)).toBeTruthy()
  await page.getByText('安排接续').first().click()
  await page.getByRole('combobox', { name: '选择接替账号' }).click()
  await page.getByRole('option', { name: 'Example', exact: true }).click()
  await expect(page.getByRole('dialog')).toContainText('原号为正常到期')
  await expect(page.getByRole('dialog')).toContainText('核对接续日期和差价')
})
test('站点按结束请求算成功率，分担率包含未分类，单账号规则可保存', async ({ page }) => {
  await openDelivery(page)
  await page.getByRole('radio', { name: '总览', exact: true }).click()
  await page.getByText('公益站分担与成功率').click()
  await expect(page.locator('.sites')).toContainText('50.0%')
  await page.getByText('公益站 · 站点甲').click()
  await expect(page.getByText(/Example.*Fixture/)).toBeVisible()
  await expect(page.locator('.sites')).toContainText('80.0%')
  await page.getByText('来源归类', { exact: true }).click()
  await page.locator('.sites').getByRole('radio', { name: '账号' }).click()
  await page.getByRole('combobox', { name: '归类对象' }).click()
  await page.getByRole('option', { name: /Example/ }).click()
  await page.getByLabel('站点名称').fill('站点甲')
  await page.getByText('添加或替换').click()
  await page.getByText('保存 1 条规则').click()
  await expect
    .poll(() => page.evaluate(() => (window as any).savedRules))
    .toEqual([{ site: '站点甲', group: false, id: 'sample', paid: false }])
  await page.setViewportSize({ width: 320, height: 800 })
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy()
})
