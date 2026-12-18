import { expect, test } from '@playwright/test'
import { forecast, hour, inspect, type History, type Row } from '../metrics'
import type { Limit } from '../limits'

const now = 200 * 24 * hour
function account(id: string, paired: boolean, short: number, week = 100, resetHours = 120) {
  const history = (delta: number): History => ({
    partial: false,
    gaps: 0,
    rollbacks: 0,
    ends: [],
    latest: { plan_type: 'plus', observed_at_ms: now },
    increases: [1, 2, 3].map((i) => [now - hour * i, delta, hour, 'plus', 1, paired ? 1 : 0]),
  })
  const row: Row = {
    id,
    name: id,
    enabled: true,
    week: history(1),
    short: history(10),
    quota: {
      observed: now,
      limited: false,
      windows: [
        [18000, short, 2],
        [604800, week, resetHours],
      ].map(([seconds, left, h]) => ({
        key: 'codex:' + seconds + 's',
        window_seconds: seconds,
        used_percent: 100 - left,
        reset_at_ms: now + h * hour,
        limit_reached: left === 0,
      })),
    },
  }
  return inspect(row, now)
}
test('单号独立检查短窗，未配对账号也不能在短窗重置前供给', () => {
  const q = forecast([account('a', true, 5), account('b', false, 0)], now, 5, 'custom', 0.24)
  expect(q.dualCount).toBe(2)
  expect(q.unmatched).toEqual(['b'])
  expect(q.gaps[0]).toMatchObject({
    short: ['a', 'b'],
    start: now + hour / 2,
    recovered: now + 2 * hour,
    estimatedReset: false,
  })
  expect(q.points.at(-1)!.gap).toBeCloseTo(0.015)
})
test('两窗均受限，先恢复短窗不等于账号可用', () => {
  const q = forecast([account('a', true, 0, 0, 4)], now, 5, 'custom', 0.24)
  expect(q.gaps).toHaveLength(1)
  expect(q.gaps[0]).toMatchObject({
    week: ['a'],
    short: ['a'],
    recovered: now + 4 * hour,
    restored: ['a'],
  })
  expect(q.gaps[0].missing).toBeCloseTo(0.04)
})
test('连续推演区分首次已知和后续假设重置，缺口不冲抵', () => {
  for (const horizon of [24, 168]) {
    const q = forecast([account('a', true, 0)], now, horizon, 'custom', 0.72)
    expect(q.inferred).toBe(Math.floor((horizon - 2) / 5))
    expect(q.points.flatMap((p) => p.shortResets)).toEqual(['a'])
    expect(q.gaps[1].estimatedReset).toBe(true)
    expect(q.gaps[1].recovered).toBe(now + 7 * hour)
    expect(q.gaps.reduce((n, g) => n + g.missing, 0)).toBeCloseTo(q.points.at(-1)!.gap)
    expect(q.demand).toBeCloseTo(0.03 * horizon)
  }
})
test('基准负载不随 API 价格变化，指定模型按两个实测消耗因子扣除', () => {
  const rows = [account('a', true, 100)]
  const data = new Map([
    [
      'a',
      {
        week: { full: 1 },
        short: { full: 999 },
        scenario: { model: 'test', weekFactor: 2, shortFactor: 0.5 },
      } as Limit,
    ],
  ])
  const normal = forecast(rows, now, 5, 'custom', 0.24)
  expect(forecast(rows, now, 5, 'custom', 0.24, undefined, data)).toEqual(normal)
  const model = forecast(rows, now, 5, 'custom', 0.24, undefined, data, 'test')
  expect(model.points.at(-1)!.left).toBeCloseTo(0.9)
  expect(model.points.at(-1)!.short).toBeCloseTo(0.85)
  expect(forecast(rows, now, 5, 'custom', 0.24, undefined, data, 'other').points).toHaveLength(0)
})

test('14 个短窗全部用尽，单号缺配对时三个预测范围都识别立即阻塞', () => {
  for (const paired of [true, false]) {
    const pool = Array.from({ length: 14 }, (_, i) => account(String(i), i !== 13 || paired, 0, 80))
    for (const hours of [5, 24, 168]) {
      const f = forecast(pool, now, hours, 'normal', 1)
      expect(f.gaps[0].start).toBe(now)
      expect(f.gaps[0].recovered).toBe(now + 2 * hour)
      expect(f.gaps[0].short.length).toBe(14)
    }
  }
})

test('直接观测的有效余量不受价格变动或缺价影响', async () => {
  const { limits } = await import('../limits')
  const row = account('a', true, 100, 3)
  for (const value of [0, 60, 600]) {
    const sample = { points: 10, value, used: 0, missing: 0, reset: null }
    const data = {
      plans: { a: 'plus' },
      balances: { a: { week: sample, short: { ...sample, value: 5 } } },
      partial: false,
      unmatched: 0,
    }
    const limit = limits([row], data, '', undefined, now).get('a')
    expect(limit?.effective).toBeCloseTo(0.3)
    if (!value) expect(limit?.available).toBeNull()
  }
})

test('单 Key 一段明确消耗可用于有限样本推演，微小波动仍不外推', () => {
  const a = account('G', true, 60, 25)
  a.week.history!.increases = [[now - hour, 10, hour, 'plus', 1, 1]]
  a.short.history!.increases = [[now - hour, 20, hour, 'plus', 1, 1]]
  const q = forecast([a], now, 24, 'custom', 2.4)
  expect(q.dualCount).toBe(1)
  expect(q.unmatched).toEqual(['G'])
  expect(q.gaps[0].start).toBe(now + 2.5 * hour)
  a.week.history!.increases[0][1] = 1
  expect(forecast([a], now, 24, 'custom', 2.4).included).toBe(0)
})
