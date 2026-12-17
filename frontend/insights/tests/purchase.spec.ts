import { test, expect, type Page } from '@playwright/test'
import { dayMs, lifeStats, newPurchase, invested, type LifeReport } from '../lifespan'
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

test('未填期限不推断到期，首次成功日按账号时区取值', () => {
  const p = newPurchase(base)
  expect(p).toMatchObject({ start: 100, price: 60, days: null, last: null })
  expect(lifeStats({ ...base, purchase: p })).toMatchObject({
    deadline: null,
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
    deadline: null,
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

async function openDelivery(page: Page, batch = false) {
  await page.addInitScript(
    ({ base, batch }) => {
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
            case 'api/lifespan': {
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
    { base, batch },
  )
  await page.goto('/')
  await page.getByRole('radio', { name: '订阅', exact: true }).click()
  await page.getByRole('radio', { name: '账号交付', exact: true }).click()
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
  await expect(page.getByRole('button', { name: 'Beta', exact: true })).toBeVisible()
  const writes = await page.evaluate(() => (window as any).writes)
  expect(writes).toHaveLength(2)
  expect(writes).toEqual(
    expect.arrayContaining([
      expect.objectContaining({
        id: 'Alpha',
        version: null,
        purchase: expect.objectContaining({ price: 35, start: 95, days: null }),
      }),
      expect.objectContaining({
        id: 'Beta',
        version: null,
        purchase: expect.objectContaining({ price: 35, start: 100, days: null }),
      }),
    ]),
  )
})

test('停用账号只填价格即可保存，追加两笔费用后读回，冲突不自动重试', async ({ page }) => {
  await openDelivery(page)
  await page.getByRole('button', { name: 'Example', exact: true }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('登记周期', { exact: true }).click()
  await dialog.getByLabel('实付采购价', { exact: true }).fill('70')
  await dialog.getByText('保存账号周期').click()
  await expect(dialog).toContainText('持续统计中')
  await expect(dialog).toContainText('¥7.00')
  expect(await page.evaluate(() => (window as any).writes[0])).toMatchObject({
    price: 70,
    last: null,
    days: null,
  })
  await dialog.getByText('追加续费').click()
  await dialog.getByLabel('追加金额 1', { exact: true }).fill('12')
  await dialog.getByText('追加重置卡').click()
  await dialog.getByLabel('追加金额 2', { exact: true }).fill('8')
  await dialog.getByText('保存账号周期').click()
  await expect(dialog).toContainText('¥90.00')
  await expect(dialog).toContainText('¥9.00')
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
  await dialog.getByText('登记周期', { exact: true }).click()
  await dialog.getByLabel('实付采购价', { exact: true }).fill('88')
  await dialog.getByRole('radio', { name: '技术信息' }).click()
  await expect(dialog).toContainText('账号 ID')
  await dialog.getByRole('radio', { name: '采购与交付' }).click()
  await dialog.getByText('保存账号周期').click()
  await expect(dialog).toContainText('¥88.00')
  expect(await dialog.evaluate((n) => n.scrollWidth <= n.clientWidth + 1)).toBe(true)
  expect(await page.evaluate(() => (window as any).writes)).toMatchObject([
    { price: 88, days: null },
  ])
})
