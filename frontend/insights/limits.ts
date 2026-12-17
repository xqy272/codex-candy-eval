import { computed, shallowRef, watch, type ComputedRef } from 'vue'
import { ScopeError } from './data'
import { readReport, recomputation } from './reports'
import { num, shortPerWeek, type Account, type Period } from './metrics'

type Rate = { points: number; value: number; work?: number; workPoints?: number }
type Sample = Rate & {
  reset: number | null
  used: number
  missing: number
  models?: Record<string, Rate>
}
function workRate(s?: Rate | null) {
  return s?.work && s.workPoints && s.workPoints >= 5 ? s.work / s.workPoints : null
}
function combine(samples: Rate[]) {
  return samples.reduce<Required<Rate>>(
    (a, s) => ({
      points: a.points + s.points,
      value: a.value + s.value,
      work: a.work + (s.work ?? 0),
      workPoints: a.workPoints + (s.workPoints ?? 0),
    }),
    { points: 0, value: 0, work: 0, workPoints: 0 },
  )
}
export type Balances = {
  plans: Record<string, string>
  balances: Record<string, Record<Period, Sample | null>>
  partial: boolean
  unmatched: number
}
export type Blend = { first: string; second: string; weight: number }
export function limits(
  accounts: Account[],
  data?: Balances,
  model = '',
  blend?: Blend,
  end?: number,
) {
  const result = new Map<string, Limit>()
  if (!data?.balances || data.partial) return result
  const groups = new Map<string, Sample[]>()
  for (const [id, pair] of Object.entries(data.balances)) {
    for (const k of ['short', 'week'] as const) {
      const sample = pair[k]
      if (!sample) continue
      const key = data.plans[id] + '/' + k
      if (!groups.has(key)) groups.set(key, [])
      groups.get(key)!.push(sample)
    }
  }
  const first = blend?.first ?? model
  const second = blend?.second
  const pools = new Map(
    [...groups].map(([key, samples]) => [
      key,
      {
        actual: combine(samples),
        selected: combine(first ? samples.flatMap((s) => s.models?.[first] ?? []) : samples),
        second: second ? combine(samples.flatMap((s) => s.models?.[second] ?? [])) : undefined,
      },
    ]),
  )
  for (const a of accounts) {
    const id = a.row.id
    if (!a.classified || data.plans[id] !== a.plan) continue
    function estimate(k: Period) {
      const sample = data!.balances[id]?.[k]
      const pool = pools.get(a.plan + '/' + k)
      const selected = first ? sample?.models?.[first] : sample
      const other = second ? sample?.models?.[second] : undefined
      const enough = (v?: Rate | null) => !!v && v.points >= 5 && v.value > 0
      const own =
        enough(selected) && (!blend || (enough(other) && !!workRate(selected) && !!workRate(other)))
      const basis = own ? selected : pool?.selected
      const local = workRate(sample) && workRate(selected) && (!blend || workRate(other))
      const actualWork = workRate(local ? sample : pool?.actual)
      const selectedWork = workRate(local ? selected : pool?.selected)
      const otherWork = workRate(local ? other : pool?.second)
      const weight = blend?.weight ?? 1
      // Workload shares add in points per token. Dollar values are then
      // averaged by their shares of consumed points, not shares of requests.
      const aPoints = selectedWork ? weight / selectedWork : 0
      const bPoints = otherWork ? (1 - weight) / otherWork : 0
      const factor =
        actualWork && aPoints && (!blend || bPoints) ? actualWork * (aPoints + bPoints) : null
      const alternate = own ? other : pool?.second
      let full = basis && enough(basis) ? (100 * basis.value) / basis.points : null
      if (blend) {
        const aRate = workRate(basis),
          bRate = workRate(alternate)
        const x = aRate ? weight / aRate : 0,
          y = bRate ? (1 - weight) / bRate : 0
        full =
          full && alternate && enough(alternate) && x && y
            ? (x * full + (y * 100 * alternate.value) / alternate.points) / (x + y)
            : null
      }
      const used =
        sample?.reset && sample.reset === a[k].reset
          ? sample.used
          : !data!.balances[id] && !data!.unmatched && a[k].reset
            ? 0
            : null
      return {
        full,
        factor,
        used,
        missing: !!sample?.missing || !!data!.unmatched,
        source: full
          ? (model ? model + ' · ' : '') +
            (own ? '本账号' : '同套餐') +
            '近 7 天匹配 ' +
            num(basis!.points) +
            ' 个百分点'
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
    // A measured percentage ratio is independent of pricing. Retain the
    // legacy monetary conversion only where paired evidence is insufficient.
    const measured = end && a.short.applies !== false ? shortPerWeek(a, end) : null
    const ratio =
      measured && (!model || (week.factor && short.factor))
        ? measured * (model ? short.factor! / week.factor! : 1)
        : null
    const effective =
      ratio && a.short.left !== null && a.week.left !== null
        ? !a.row.enabled || a.state === '受限'
          ? 0
          : Math.min(a.short.left, a.week.left * ratio) / 100
        : a.short.applies === false || available === null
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
    result.set(id, {
      short,
      week,
      available,
      effective,
      paired: !!ratio,
      reason,
      weekly: w,
      scenario: model ? { model, weekFactor: week.factor, shortFactor: short.factor } : undefined,
    })
  }
  return result
}
type Estimate = { full: number | null; used: number | null; missing: boolean; source: string }
export type Limit = Record<Period, Estimate> & {
  available: number | null
  scenario?: { model: string; weekFactor: number | null; shortFactor: number | null }
  effective: number | null
  paired?: boolean
  reason: string
  weekly: number | null
}
export type Limits = Map<string, Limit>

export function useLimits(
  rows: ComputedRef<Account[]>,
  snapshot: ComputedRef<number>,
  scope: ComputedRef<string>,
  model: ComputedRef<string>,
  blend: ComputedRef<Blend | undefined>,
) {
  const report = shallowRef<Balances>()
  const issue = shallowRef('')
  let signature = ''
  const ids = computed(() => JSON.stringify(rows.value.map((a) => a.row.id).sort()))
  watch(
    [ids, snapshot, recomputation, scope],
    async ([list, end], _, cleanup) => {
      let stale = false
      cleanup(() => {
        stale = true
      })
      const next = JSON.stringify([list, scope.value])
      if (signature !== next || !end) report.value = undefined
      signature = next
      issue.value = ''
      if (!end || !rows.value.length) return
      if (rows.value.length > 1000) {
        issue.value = '请筛选至 1,000 个账号以内估算额度'
        return
      }
      if (!report.value) issue.value = '正在匹配近 7 天的额度与用量…'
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
      } catch (e) {
        if (!stale && e instanceof ScopeError) report.value = undefined
        if (!stale && report.value) issue.value = '估值更新失败，沿用上次的换算依据'
        else if (!stale) issue.value = '额度估算数据不全，可重新计算'
      }
    },
    { immediate: true },
  )
  const models = computed(() =>
    [
      ...new Set(
        Object.values(report.value?.balances ?? {}).flatMap((pair) =>
          Object.values(pair).flatMap((s) => Object.keys(s?.models ?? {})),
        ),
      ),
    ].sort(),
  )
  return {
    estimates: computed(() =>
      limits(rows.value, report.value, model.value, blend.value, snapshot.value),
    ),
    issue,
    models,
  }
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
    fallback: values.filter((v) => v?.effective != null && v.effective > 0 && !v.paired).length,
    week: sum('weekly'),
    total: enabled.length,
    capped: enabled
      .filter((a) => estimates.get(a.row.id)?.reason === '周窗限制')
      .map((a) => a.row.id),
  }
}
