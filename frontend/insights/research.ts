export type Sample = {
  points: number
  records: number
  blocks: number
  tokens: [number, number, number, number]
  current: number
  historical: number
  priced: number
  archived: number
}
type Group = { index: number; plan: string; model: string; tier: string; count: number }
export type ResearchReport = {
  start: number
  end: number
  window: 'week' | 'short'
  days: number
  version: number | null
  partial: boolean
  groups: Group[]
  rows: [group: number, account: number, week: number, stats: Sample][]
  cycles: [group: number, stats: Sample][]
  total: number
  mixed: number
  invalid: number
  missing: number
  skipped: number
}

export const dimensions = {
  current: '基准价 · 满窗',
  historical: '历史价 · 满窗',
  input: '普通输入 / 点',
  read: '缓存读取 / 点',
  write: '缓存写入 / 点',
  output: '输出 / 点',
} as const
export type Dimension = keyof typeof dimensions

function blank(): Sample {
  return {
    points: 0,
    records: 0,
    blocks: 0,
    tokens: [0, 0, 0, 0],
    current: 0,
    historical: 0,
    priced: 0,
    archived: 0,
  }
}
function add(result: Sample, v: Sample) {
  for (const k of [
    'points',
    'records',
    'blocks',
    'current',
    'historical',
    'priced',
    'archived',
  ] as const)
    result[k] += v[k]
  v.tokens.forEach((n, i) => {
    result.tokens[i] += n
  })
}

export function measured(s: Sample, metric: Dimension) {
  if (s.points < 5 || !s.records) return null
  if (metric === 'current' || metric === 'historical') {
    const priced = metric === 'current' ? s.priced : s.archived
    return priced === s.records ? (100 * s[metric]) / s.points : null
  }
  const index = { input: 0, read: 1, write: 2, output: 3 }[metric]
  return s.tokens[index] / s.points
}

function distribution(values: number[]) {
  values.sort((a, b) => a - b)
  function quantile(q: number) {
    if (!values.length) return null
    const position = (values.length - 1) * q
    const low = Math.floor(position)
    return values[low] + (values[Math.ceil(position)] - values[low]) * (position - low)
  }
  return { count: values.length, median: quantile(0.5), low: quantile(0.25), high: quantile(0.75) }
}

export function compareModels(r: ResearchReport, metric: Dimension) {
  const size = r.days / 7
  const groups = new Map(
    r.groups.map((g) => [
      g.index,
      {
        ...g,
        key: JSON.stringify([g.plan, g.model, g.tier]),
        stats: blank(),
        weeks: Array.from({ length: size }, blank),
        accounts: new Map<number, Map<number, Sample>>(),
        values: [] as number[],
      },
    ]),
  )
  for (const [group, account, week, sample] of r.rows) {
    const line = groups.get(group)
    if (!line || !line.weeks[week]) continue
    add(line.stats, sample)
    add(line.weeks[week], sample)
    if (!line.accounts.has(account)) line.accounts.set(account, new Map())
    line.accounts.get(account)!.set(week, sample)
  }
  for (const [group, sample] of r.cycles) {
    const value = measured(sample, metric)
    if (value !== null) groups.get(group)?.values.push(value)
  }
  return Array.from(groups.values(), (g) => {
    const before = blank(),
      now = blank()
    let pairs = 0
    for (const records of g.accounts.values()) {
      const a = records.get(size - 2),
        b = records.get(size - 1)
      if (!a || !b || measured(a, metric) === null || measured(b, metric) === null) continue
      add(before, a)
      add(now, b)
      pairs++
    }
    const old = measured(before, metric),
      recent = measured(now, metric)
    const change = old && recent !== null ? 100 * (recent / old - 1) : null
    return {
      key: g.key,
      plan: g.plan,
      model: g.model,
      tier: g.tier,
      count: g.count,
      accounts: g.accounts.size,
      stats: g.stats,
      weeks: g.weeks.map((w) => ({ value: measured(w, metric), stats: w })),
      amount: measured(g.stats, metric),
      cycles: distribution(g.values),
      pairs,
      change,
      old,
      recent,
    }
  }).sort(
    (a, b) => b.stats.points - a.stats.points || b.count - a.count || a.key.localeCompare(b.key),
  )
}
