import { computed, shallowRef, watch, type ComputedRef } from 'vue'
import { readReport, recomputation } from './reports'
import { num, type Account, type Period } from './metrics'

type Sample = { reset: number | null; used: number; missing: number; points: number; value: number }
export type Balances = {
  plans: Record<string, string>
  balances: Record<string, Record<Period, Sample | null>>
  partial: boolean
  unmatched: number
}
export function limits(accounts: Account[], data?: Balances) {
  const result = new Map<string, Limit>()
  if (!data?.balances || data.partial) return result
  const pools = new Map<string, { points: number; value: number }>()
  for (const [id, pair] of Object.entries(data.balances)) {
    for (const k of ['short', 'week'] as const) {
      const s = pair[k]
      if (!s) continue
      const key = data.plans[id] + '/' + k
      const pool = pools.get(key) ?? { points: 0, value: 0 }
      pool.points += s.points
      pool.value += s.value
      pools.set(key, pool)
    }
  }
  for (const a of accounts) {
    const id = a.row.id
    if (!a.classified || data.plans[id] !== a.plan) continue
    function estimate(k: Period) {
      const sample = data!.balances[id]?.[k]
      const own = sample && sample.points >= 5 && sample.value > 0
      const basis = own ? sample : pools.get(a.plan + '/' + k)
      const full =
        basis && basis.points >= 5 && basis.value > 0 ? (100 * basis.value) / basis.points : null
      const used =
        sample?.reset && sample.reset === a[k].reset
          ? sample.used
          : !data!.balances[id] && !data!.unmatched && a[k].reset
            ? 0
            : null
      return {
        full,
        used,
        missing: !!sample?.missing || !!data!.unmatched,
        source: full
          ? (own ? '本账号' : '同套餐') + '近 7 天匹配 ' + num(basis!.points) + ' 个百分点'
          : '有效样本不足',
      }
    }
    const short = estimate('short'),
      week = estimate('week')
    const remaining = (k: Period, full: number | null) =>
      a[k].limited || a[k].left === 0
        ? 0
        : a[k].left != null && full
          ? (full * a[k].left) / 100
          : null
    const w = remaining('week', week.full),
      h = remaining('short', short.full)
    const available =
      !a.row.enabled || a.state === '受限' || w === 0 || h === 0
        ? 0
        : a.short.applies === false
          ? w
          : w == null || h == null
            ? null
            : Math.min(w, h)
    const effective =
      a.short.applies === false || available === null
        ? null
        : available === 0
          ? 0
          : short.full
            ? available / short.full
            : null
    const reason = !a.row.enabled
      ? '停用'
      : available === null
        ? '估值不足'
        : a.anonymous
          ? '受限'
          : w === available && (h !== w || a.short.applies === false)
            ? '周窗限制'
            : h === available
              ? '5H 限制'
              : a.state
    result.set(id, { short, week, available, effective, reason, weekly: w })
  }
  return result
}
type Estimate = { full: number | null; used: number | null; missing: boolean; source: string }
export type Limit = Record<Period, Estimate> & {
  available: number | null
  effective: number | null
  reason: string
  weekly: number | null
}
export type Limits = Map<string, Limit>

export function useLimits(rows: ComputedRef<Account[]>, snapshot: ComputedRef<number>) {
  const report = shallowRef<Balances>()
  const issue = shallowRef('')
  const ids = computed(() => JSON.stringify(rows.value.map((a) => a.row.id).sort()))
  watch(
    [ids, snapshot, recomputation],
    async ([list, end], _, cleanup) => {
      let stale = false
      cleanup(() => {
        stale = true
      })
      report.value = undefined
      issue.value = ''
      if (!end || !rows.value.length) return
      if (rows.value.length > 1000) {
        issue.value = '请筛选至 1,000 个账号以内估算额度'
        return
      }
      issue.value = '正在匹配近 7 天的额度与用量…'
      try {
        const data = await readReport<Balances>(
          'economics',
          { ids: JSON.parse(list), days: 7, window: 'capacity', end, estimate: true },
          end,
        )
        if (stale) return
        if (!data.balances || data.partial) throw new Error()
        report.value = data
        issue.value = ''
      } catch {
        if (!stale) issue.value = '额度估算数据不全，可重新计算'
      }
    },
    { immediate: true },
  )
  return { estimates: computed(() => limits(rows.value, report.value)), issue }
}

export function effectiveTotals(rows: Account[], estimates: Limits) {
  const enabled = rows.filter((a) => a.row.enabled)
  const values = enabled.map((a) => estimates.get(a.row.id))
  const sum = (k: 'available' | 'effective' | 'weekly') => {
    const numbers = values.flatMap((v) => (v?.[k] == null ? [] : [v[k]]))
    return {
      value: numbers.length ? numbers.reduce((x, y) => x + y, 0) : null,
      count: numbers.length,
    }
  }
  return {
    usd: sum('available'),
    shares: sum('effective'),
    week: sum('weekly'),
    total: enabled.length,
    capped: enabled
      .filter((a) => estimates.get(a.row.id)?.reason === '周窗限制')
      .map((a) => a.row.id),
  }
}
