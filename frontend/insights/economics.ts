export type Rates = [number, number, number, number]
export type Book = Record<string, Record<string, Rates>>
export type Purchase = { price: number; days: number }
export type Config = {
  purchase: Purchase
  fixed: number
  risk: number
  sale: number
  overrides: Record<string, Purchase>
  billed: string[]
  manual: { model: string; standard: Rates; long: Rates | null }[]
}
export type Settings = {
  version: number | null
  versions: { at: number; saved: number; config: Config; members: string[]; book: number }[]
  books: Book[]
  catalog: Book | null
  blocked?: string
  full?: boolean
}
export type Amounts = {
  count: number
  priced: number
  reference: number
  base: number
  billed: number
  revenue: number
  hosted: number
  known: number
  resolved: number
  fallback: number
  substitute: number
  input: number
  cached: number
  output: number
  long: number
}
export type ModelUsage = Pick<
  Amounts,
  'count' | 'reference' | 'base' | 'input' | 'cached' | 'output'
>
export type Sample = {
  id: string
  plan: string
  model: string | null
  day: number
  stats: {
    points: number
    reference: number
    base: number
    records: number
    cost?: number
    costGap?: boolean
    parts?: Record<string, ModelUsage>
    intervals: number
    duration: number
  }
}
export type Performance = {
  requests: number
  success: number
  speed: number | null
  p50: number | null
  p95: number | null
  cache: number | null
}
export type Report = {
  adjustments?: number
  retiredCost?: number
  retiredCount?: number
  retiredGap?: boolean
  retiredRevenueGap?: boolean
  retiredUsageGap?: boolean
  past?: Amounts
  gaps?: {
    suffix: string
    cost: number
    missing: boolean
    shared: boolean
    linked?: boolean
    from: number
    to: number
  }[]
  calendar?: {
    day: number
    regular: number
    adjustment: number
    fixed: number
    credit: number | null
    estimatedNet?: number | null
    net: number | null
  }[]
  commonCost?: number
  inferred?: number
  freeCount?: number
  historicalInferred?: number
  visibleHistory?: boolean
  registered?: number
  traffic?: Performance
  hourly?: Record<number, Performance>
  start: number
  end: number
  days: number
  window: 'week' | 'short' | 'summary'
  version: number | null
  partial: boolean
  missingProfiles: number
  current?: boolean
  estimatedBefore?: number | null
  reasons?: Record<string, number>
  duplicates: number
  plans: Record<string, string>
  groups: { id: string; model: string; key: string; stats: Amounts }[]
  participation?: Record<string, [number, number]>
  purchases?: Record<
    string,
    {
      amount: number
      elapsed: number
      term: number
      estimated: boolean
      replacement?: 'free' | 'paid'
      closed?: boolean
    }
  >
  costs: Record<string, number | null>
  samples: Sample[]
  coverage: {
    unmatched: number
    unpriced: number
    empty: number
    incomplete: number
    unallocated: number
  }
}

export function amount(n: number | null, unit = '$', digits = 2) {
  if (n === null || !Number.isFinite(n)) return '—'
  if (n !== 0 && Math.abs(n) < 10 ** -digits) digits = 6
  return (
    (n < 0 ? '−' : '') +
    unit +
    Math.abs(n).toLocaleString('zh-CN', {
      minimumFractionDigits: digits,
      maximumFractionDigits: digits,
    })
  )
}
export function total(list: Amounts[]): Amounts {
  const result: Amounts = {
    count: 0,
    priced: 0,
    reference: 0,
    base: 0,
    billed: 0,
    revenue: 0,
    hosted: 0,
    known: 0,
    resolved: 0,
    fallback: 0,
    substitute: 0,
    input: 0,
    cached: 0,
    output: 0,
    long: 0,
  }
  for (const a of list)
    for (const k of Object.keys(result) as (keyof Amounts)[]) result[k] += a[k] ?? 0
  return result
}
export function byGroup<T>(list: T[], field: (r: T) => string) {
  const groups = new Map<string, T[]>()
  for (const row of list) {
    const key = field(row)
    if (!groups.has(key)) groups.set(key, [])
    groups.get(key)!.push(row)
  }
  return groups
}
export function personal(a: Amounts, cost: number | null, configured: boolean, full = true) {
  const valued = full && configured && (a.priced > 0 || a.count === 0)
  const credited = full && configured && a.priced + a.resolved === a.count
  const own = valued ? Math.max(0, a.reference - a.billed) : null
  const net = credited && cost !== null ? cost - a.revenue : null
  return {
    own,
    pricedOnly: valued && a.priced < a.count,
    net,
    rate: net !== null && own ? net / own : null,
    grossRate: valued && cost !== null && a.reference ? cost / a.reference : null,
    shared: valued && a.reference ? (100 * a.billed) / a.reference : null,
    recovery: credited && cost !== null && cost > 0 ? (100 * a.revenue) / cost : null,
  }
}
export const factor = (n: number | null) =>
  n === null
    ? '—'
    : Number(n.toFixed(4)).toLocaleString('zh-CN', { maximumFractionDigits: 4 }) + '×'
export const pct = (n: number | null) => (n === null ? '—' : Number(n.toFixed(1)) + '%')
// Each amount is the same all-in spend over a different denominator.
export function unitCosts(cost: number | null, stats: Amounts, complete: boolean) {
  const valid = complete && cost !== null && stats.count > 0
  const input = stats.input - stats.cached
  return {
    input: valid && input > 0 ? (cost * 1e6) / input : null,
    output: valid && stats.output > 0 ? (cost * 1e6) / stats.output : null,
    hundred: valid && stats.reference > 0 ? (cost * 100) / stats.reference : null,
    value: valid && cost > 0 ? stats.reference / cost : null,
  }
}
export function accountTotals(r: Report, scoped: boolean) {
  const byAccount = byGroup(r.groups, (g) => g.id)
  return Object.keys(r.plans).map((id) => {
    const stats = total((byAccount.get(id) ?? []).map((g) => g.stats))
    const cost = scoped || r.partial ? null : (r.costs[id] ?? null)
    return { id, stats, cost }
  })
}
export function economics(r: Report, scoped: boolean) {
  const all = total([...r.groups.map((g) => g.stats), ...(r.past && !scoped ? [r.past] : [])])
  const revenueGap = r.retiredRevenueGap ?? r.retiredGap
  const usageGap = r.retiredUsageGap ?? r.retiredGap
  const complete =
    !r.visibleHistory &&
    !usageGap &&
    !r.retiredGap &&
    !r.partial &&
    !r.missingProfiles &&
    all.count === all.priced
  const retired = scoped || r.partial ? 0 : (r.retiredCost ?? 0) + (r.commonCost ?? 0)
  const accounts = accountTotals(r, scoped)
  const ready =
    accounts.length > 0 && !r.past?.count && complete && accounts.every((a) => a.cost !== null)
  const cost =
    !scoped &&
    !r.partial &&
    (accounts.length || r.retiredCount || retired) &&
    !r.retiredGap &&
    !r.missingProfiles &&
    accounts.every((a) => a.cost !== null)
      ? accounts.reduce((s, a) => s + a.cost!, retired)
      : null
  const recorded = accounts.flatMap((a) => {
    const part = r.participation?.[a.id]
    return scoped || r.partial
      ? []
      : part && part[1] > 0
        ? [part[0]]
        : a.cost === null
          ? []
          : [a.cost]
  })
  const knownCost =
    recorded.length || retired || (r.retiredCount && !r.retiredGap && !scoped && !r.partial)
      ? recorded.reduce((s, n) => s + n, retired)
      : null
  const visibleCreditReady =
    r.version !== null &&
    !r.partial &&
    !r.missingProfiles &&
    all.priced + all.resolved === all.count
  const revenueReady = !revenueGap && visibleCreditReady
  // Calculate on the visible records once. Only suppress uncertain figures in
  // the confirmed fields, never feed estimated figures into allocations.
  const visible = personal(all, cost, r.version !== null, !r.partial && !r.missingProfiles)
  const estimatedNet = revenueGap ? visible.net : null
  const pricedOnly = !!(usageGap || revenueGap || r.visibleHistory || visible.pricedOnly)
  const estimatedRate = pricedOnly || all.fallback > 0
  const knownCredit = !!(revenueGap || r.visibleHistory)
  const profit = revenueReady && cost !== null ? all.revenue - cost : null
  const accountMap = new Map(accounts.map((a) => [a.id, a]))
  // Allocate only within a subscription, including self use. Idle cost stays in the pool.
  const allocated = (field: 'key' | 'model') =>
    [...byGroup(r.groups, (g) => g[field])].map(([id, list]) => {
      const stats = total(list.map((g) => g.stats))
      let share: number | null = ready ? 0 : null
      for (const g of list) {
        const a = accountMap.get(g.id)
        if (share === null || !a || !a.stats.base) {
          share = null
          break
        }
        share += (a.cost! * g.stats.base) / a.stats.base
      }
      return { id, stats, cost: share }
    })
  const idle = ready ? accounts.reduce((s, a) => s + (a.stats.base ? 0 : a.cost!), retired) : null
  const keys = allocated('key')
  const models = allocated('model')
  const units = unitCosts(cost, all, complete)
  return {
    ...visible,
    ...(revenueGap ? { net: null, recovery: null } : {}),
    ...(usageGap || revenueGap ? { own: null, rate: null, grossRate: null, shared: null } : {}),
    visible,
    pricedOnly,
    estimatedRate,
    knownCredit,
    all,
    complete,
    knownCost,
    estimatedNet,
    revenueReady,
    units,
    cost,
    profit,
    idle,
    accounts,
    keys,
    models,
  }
}
export function distribution(r: Report, mixedPlan?: string) {
  const independent = new Map<string, number>()
  const models = new Map<string, ModelUsage & { priced: number }>()
  function add(model: string, v: ModelUsage, priced: number) {
    const a = models.get(model) ?? {
      count: 0,
      priced: 0,
      input: 0,
      cached: 0,
      output: 0,
      reference: 0,
      base: 0,
    }
    for (const k of ['count', 'input', 'cached', 'output', 'reference', 'base'] as const)
      a[k] += v[k]
    a.priced += priced
    models.set(model, a)
  }
  for (const s of r.samples) {
    if (s.model !== null)
      independent.set(s.model, (independent.get(s.model) ?? 0) + s.stats.records)
    else if (s.plan === mixedPlan)
      for (const [model, v] of Object.entries(s.stats.parts ?? {})) add(model, v, v.count)
  }
  if (mixedPlan === undefined) for (const g of r.groups) add(g.model, g.stats, g.stats.priced)
  const rows = [...models]
  const sum = rows.reduce((v, [, m]) => v + m.reference, 0)
  const count = rows.reduce((v, [, m]) => v + m.count, 0)
  return rows
    .map(([model, m]) => ({
      ...m,
      model,
      share: sum && m.priced ? (100 * m.reference) / sum : null,
      records: count ? (100 * m.count) / count : null,
      cache: m.input ? (100 * m.cached) / m.input : null,
      coverage:
        m.count && !r.partial && mixedPlan === undefined
          ? (100 * (independent.get(model) ?? 0)) / m.count
          : null,
    }))
    .sort((a, b) => b.reference - a.reference || b.count - a.count)
}

export function efficiency(r: Report, utilization: number) {
  const usage = byGroup(r.groups, (g) => JSON.stringify([r.plans[g.id], g.model]))
  const groups = byGroup(r.samples, (s) => JSON.stringify([s.plan, s.model]))
  return [...groups.values()]
    .map((samples) => {
      const { plan, model } = samples[0]
      const ids = [...new Set(samples.map((s) => s.id))]
      const sum = (list: Sample[]) =>
        list.reduce(
          (a, s) => {
            const v = s.stats
            a.points += v.points
            a.reference += v.reference
            a.base += v.base
            a.records += v.records
            a.intervals += v.intervals
            a.duration += v.duration
            return a
          },
          { points: 0, reference: 0, base: 0, records: 0, intervals: 0, duration: 0 },
        )
      const stats = sum(samples)
      // Sum zero-delta and positive observations together before dividing.
      const equivalent = (s: typeof stats, key: 'base' | 'reference') =>
        !r.partial && s.points >= 5 ? (100 * s[key]) / s.points : null
      const ref = equivalent(stats, 'reference')
      const base = equivalent(stats, 'base')
      const recent = equivalent(sum(samples.filter((s) => s.day === r.days - 1)), 'base')
      const prior = equivalent(sum(samples.filter((s) => s.day < r.days - 1)), 'base')
      const change = prior && recent !== null ? (recent / prior - 1) * 100 : null
      const consumed =
        r.window === 'week' && ids.every((id) => r.costs[id] != null)
          ? samples.reduce<number | null>((n, s) => {
              if (n === null || s.stats.costGap) return null
              // Prefer interval pricing. Older reports only have the participation total.
              if (s.stats.cost != null) return n + s.stats.cost
              const days = (r.participation?.[s.id]?.[1] ?? r.days * 86400000) / 86400000
              return days > 0 ? n + (r.costs[s.id]! * 7 * s.stats.points) / (days * 100) : null
            }, 0)
          : null
      const unit =
        consumed !== null && ref !== null && stats.reference > 0 && utilization > 0
          ? ((consumed / stats.reference) * 100) / utilization
          : null
      const daily = Array.from({ length: r.days }, (_, day) => {
        const s = sum(samples.filter((v) => v.day === day))
        return { ...s, ref: equivalent(s, 'reference'), normalized: equivalent(s, 'base'), day }
      })
      const records = usage.get(JSON.stringify([plan, model]))
      const traffic = model !== null && records?.length ? total(records.map((g) => g.stats)) : null
      return { plan, model, ids, traffic, stats, ref, base, change, unit, consumed, daily }
    })
    .sort((a, b) => b.stats.points - a.stats.points)
}

export const reasonLabels: Record<string, string> = {
  history: '早于首版价格',
  catalog: '价格目录为空',
  model: '型号缺价或未知',
  tier: '服务档或长输入档缺价',
  tokens: 'Token 缺失或不一致',
  image: '包含图像用量',
}
