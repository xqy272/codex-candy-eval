import { observedRate, hour, type Account, type Period } from './metrics'
import type { Usage, Counts } from './data'

export type View = {
  name: string
  key: string
  group: string
  plan: string
  activity: string
  ids: string[]
}
export type Series = Period | 'requests'
export type Cell = { value: number | null; reset: boolean }
export function series(a: Account, k: Series, end: number, usage?: Usage) {
  const cells: Cell[] = Array.from({ length: 24 }, () => ({ value: null, reset: false }))
  const index = (t: number) => Math.floor((t - end) / hour) + 24
  if (k === 'requests') {
    const counts = usage?.activity?.[a.row.id]?.hours
    cells.forEach((cell, i) => {
      cell.value = counts?.[i] ?? (usage && !usage.partial ? 0 : null)
    })
  } else {
    const h = a[k].history
    for (const [t, delta] of h?.increases ?? []) {
      const c = cells[index(t)]
      if (c) c.value = (c.value ?? 0) + delta
    }
    for (const [reset, , , , reason] of h?.ends ?? []) {
      const c = cells[index(reset)]
      if (c && !reason) c.reset = true
    }
  }
  return cells
}
function sum(groups: Usage['groups']) {
  const result: Counts = {
    requests: 0,
    counted: 0,
    comparable: 0,
    unknown: 0,
    invalid: 0,
    failed: 0,
    recovered: 0,
    knownInput: 0,
    input: 0,
    cached: 0,
  }
  for (const { counts } of groups)
    for (const k of Object.keys(result) as (keyof Counts)[]) result[k] += counts[k]
  return result
}
export function subset(usage: Usage, ids: Set<string>): Usage {
  const groups = usage.groups.filter((g) => ids.has(g.account))
  const anomalies = usage.anomalies.filter((g) => ids.has(g.account))
  return { ...usage, groups, total: sum(groups), anomalies, hours: {}, nativeRequests: null }
}
export function profiles(accounts: Account[], usage?: Usage) {
  const groups = new Map<string, Usage['groups']>()
  for (const g of usage?.groups ?? []) {
    if (!groups.has(g.account)) groups.set(g.account, [])
    groups.get(g.account)!.push(g)
  }
  const names = new Set<string>(),
    repeated = new Set<string>()
  for (const a of accounts) {
    if (names.has(a.row.name)) repeated.add(a.row.name)
    names.add(a.row.name)
  }
  return accounts.map((a) => {
    const id = a.row.id
    const list = groups.get(id) ?? []
    const totals = sum(list)
    const activity = usage?.activity?.[id]
    const requests = usage && (list.length || !usage.partial) ? totals.requests : null
    const cycles = a.week.history?.ends.filter((v) => v[2] !== null) ?? []
    const deltas = a.week.history?.increases ?? []
    const left = a.week.left
    const delta = deltas.length ? deltas.reduce((n, d) => n + d[1], 0) : null
    const rate = observedRate(a)
    return {
      id,
      name: a.row.name + (repeated.has(a.row.name) ? ' · ' + id.slice(-6) : ''),
      a,
      requests,
      last: activity?.last ?? null,
      keys: [...new Set(list.map((g) => g.key))],
      share:
        requests !== null && usage?.total.requests ? (100 * requests) / usage.total.requests : null,
      success: requests && activity ? (100 * activity.succeeded) / requests : null,
      hit: totals.input ? (100 * totals.cached) / totals.input : null,
      input: totals.input,
      cached: totals.cached,
      week: left,
      short: a.short.left,
      reset: a.week.reset ?? null,
      delta,
      rate,
      seven: a.week.history?.observed7d ?? null,
      utilization: cycles.length
        ? Math.floor(10000 - (100 * cycles.reduce((n, c) => n + c[2]!, 0)) / cycles.length) / 100
        : null,
      cycles: cycles.length,
    }
  })
}
export type Profile = ReturnType<typeof profiles>[number]
export function compare(rows: Profile[]) {
  const sum = rows.reduce(
    (s, p) => ({
      requests: s.requests + (p.requests ?? 0),
      input: s.input + p.input,
      cached: s.cached + p.cached,
    }),
    { requests: 0, input: 0, cached: 0 },
  )
  const known = rows.filter((p) => p.a.row.enabled && p.week !== null)
  return {
    size: rows.length,
    active: rows.filter((p) => p.requests).length,
    requests: rows.some((p) => p.requests !== null) ? sum.requests : null,
    hit: sum.input ? (100 * sum.cached) / sum.input : null,
    average: known.length ? known.reduce((n, p) => n + p.week!, 0) / known.length : null,
    known: known.length,
  }
}
