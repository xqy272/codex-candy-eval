export const hour = 3600000
export const windows = ['week', 'short'] as const
export type Period = (typeof windows)[number]
export const label = { week: '周额度', short: '5H' }
export const num = (n: number) => Number(n.toFixed(2)).toLocaleString()
export const time = (t?: number | null) =>
  t
    ? new Date(t).toLocaleString('zh-CN', {
        month: 'numeric',
        day: 'numeric',
        hour: '2-digit',
        minute: '2-digit',
      })
    : '未知'
export const planName = (v: string) =>
  v === 'plus'
    ? 'Plus'
    : v.startsWith('pro_')
      ? 'Pro ' + v.slice(4)
      : v === 'pro'
        ? 'Pro · 档位未知'
        : v || '套餐未知'
export type History = {
  partial: boolean
  gaps: number
  rollbacks: number
  latest?: { plan_type: string; observed_at_ms: number } | null
  increases: [number, number, number, string][]
  ends: [number, number, number | null, string, boolean][]
}
type Raw = {
  key: string
  window_seconds: number | null
  used_percent: number | null
  reset_at_ms: number | null
  limit_reached: boolean
}
export type Row = {
  id: string
  name: string
  enabled: boolean
  quota: { observed: number | null; limited: boolean; windows: Raw[] } | null
  short?: History
  week?: History
  retained?: boolean
}

function read(row: Row, k: Period, now: number, plan: string, current: boolean) {
  const seconds = k === 'week' ? 604800 : 18000
  const key = 'codex:' + seconds + 's'
  const q = row.quota,
    at = q?.observed
  const matches = q?.windows.filter((w) => w.key === key) ?? []
  const w = matches[0],
    used = w?.used_percent,
    reset = w?.reset_at_ms
  const exempt = k === 'short' && current && /^pro_(100|200|500)$/.test(plan)
  const conflict = exempt && !!w
  const applies = conflict
    ? null
    : w
      ? true
      : exempt
        ? false
        : k === 'week' || (current && plan === 'plus')
          ? true
          : null
  const fresh = at && at <= now && now - at <= (k === 'week' ? 24 : 0.5) * hour
  function quality() {
    if (!q) return '读取失败'
    if (row.retained) return '读取失败 · 旧值'
    if (matches.length > 1) return '重复窗口'
    if (conflict) return '套餐与观测冲突'
    if (exempt) return '不适用'
    if (!w) return '未知'
    if (w.window_seconds !== seconds) return '时长冲突'
    if (!at || at <= 0) return '未观测'
    if (at > now) return '未来观测'
    if (reset && reset <= now) return '重置待确认'
    if (!fresh) return '观测过期'
    if (!reset && used === 0) return '未启动'
    if (used == null || !Number.isFinite(used) || used < 0 || used > 100) return '读数未知'
    return reset ? '' : '重置未知'
  }
  const reason = quality()
  const left = !reason && used != null ? 100 - used : null
  const limited = !!(
    w &&
    fresh &&
    matches.length === 1 &&
    w.window_seconds === seconds &&
    (!reset || reset > now) &&
    (w.limit_reached || used === 100)
  )
  return { left, applies, limited, reset, raw: matches, key, reason, history: row[k] }
}
export function inspect(row: Row, now: number) {
  const evidence = windows
    .flatMap((k) => row[k]?.latest ?? [])
    .sort((a, b) => b.observed_at_ms - a.observed_at_ms)
  const last = evidence[0],
    at = last?.observed_at_ms
  const plan = last?.plan_type.trim().toLowerCase() ?? ''
  const planReason = (() => {
    if (row.retained) return '沿用旧快照'
    if (!row.week || !row.short) return '缺少窗口历史'
    if (row.week.partial || row.short.partial) return '历史不完整'
    if (!plan || plan === 'unknown' || !at) return '缺少套餐记录'
    if (plan === 'pro') return 'Pro 档位未知'
    if (!row.quota?.observed) return '缺少快照时间'
    if (at > now || row.quota.observed > now) return '观测时间异常'
    if (now - at > hour / 2) return '套餐记录超过 30 分钟'
    if (Math.abs(at - row.quota.observed) > hour / 2) return '快照与套餐记录相差超过 30 分钟'
    if (evidence.some((s) => s.observed_at_ms === at && s.plan_type.trim().toLowerCase() !== plan))
      return '套餐记录冲突'
    return ''
  })()
  const current = !planReason
  const week = read(row, 'week', now, plan, current),
    short = read(row, 'short', now, plan, current)
  const required = [week, short].filter((w) => w.applies !== false)
  const blockers = required.filter((w) => w.limited)
  const anonymous =
    row.quota?.limited &&
    !blockers.length &&
    !required.some((w) => w.reason === '重置待确认') &&
    !!row.quota.observed &&
    row.quota.observed <= now &&
    now - row.quota.observed <= hour / 2
  const state = !row.enabled
    ? '停用'
    : row.retained
      ? '待确认'
      : anonymous || blockers.length
        ? '受限'
        : required.every((w) => w.left != null && w.left > 0)
          ? '有余量'
          : '待确认'
  const recovery =
    state === '受限' &&
    blockers.length &&
    required.every((w) => w.reset && w.reset > now && !w.reason && (w.limited || w.left! > 0))
      ? Math.max(...blockers.map((w) => w.reset!))
      : null
  return { row, plan, at, current, planReason, week, short, state, recovery, anonymous }
}
export type Account = ReturnType<typeof inspect>
export function summarize(rows: Account[], k: Period, end: number) {
  const enabled = rows.filter((a) => a.row.enabled)
  const known = enabled.filter((a) => a[k].left != null)
  const shares = known.reduce((s, a) => s + a[k].left! / 100, 0)
  const frozen = known.reduce((s, a) => s + (a.state === '受限' ? a[k].left! / 100 : 0), 0)
  const bins = Array.from({ length: 24 }, () => ({ points: 0, ids: new Set<string>() }))
  let samples = 0,
    total = 0,
    covered = 0
  for (const a of enabled) {
    const history = a[k].history
    if (!history || a[k].applies !== true) continue
    let count = 0,
      elapsed = 0
    for (const [t, delta, duration, plan] of history.increases) {
      if (plan !== a.plan || t - duration < end - 24 * hour || t >= end) continue
      const bin = bins[24 + Math.floor((t - end) / hour)]
      bin.points += delta
      bin.ids.add(a.row.id)
      total += delta
      count++
      elapsed += duration
    }
    if (count) samples++
    if (count >= 3 && elapsed >= 12 * hour && !history.partial && !history.rollbacks) covered++
  }
  const applicable = enabled.filter((a) => a[k].applies === true).length
  const unknown = enabled.filter((a) => a[k].applies == null).length
  const reliable =
    covered > 0 &&
    covered === applicable &&
    known.length === applicable &&
    !unknown &&
    known.every((a) => a.current)
  return {
    average: known.length ? (shares * 100) / known.length : null,
    shares,
    frozen,
    known: known.length,
    applicable,
    unknown,
    bins,
    total,
    samples,
    normal: reliable ? total / 2400 : null,
    busy: reliable ? Math.max(...bins.map((b) => b.points)) / 100 : null,
  }
}

// Both rates stay in their own units. Simulate the same workload fraction on each account.
export function forecast(rows: Account[], end: number, horizon: number, mode: string, custom: number) {
  const w = summarize(rows, 'week', end),
    s = summarize(rows, 'short', end)
  const weekly = mode === 'custom' ? custom / 24 : mode === 'busy' ? w.busy : w.normal
  const short = mode === 'busy' ? s.busy : s.normal
  const paired = rows
    .filter((a) => a.row.enabled && a.short.applies === true)
    .every((a) => {
      const set = new Set(
        a.week.history?.increases
          .filter((v) => v[1] > 0 && v[3] === a.plan)
          .map((v) => v[0] + ':' + v[2]),
      )
      return (
        (a.short.history?.increases.filter(
          (v) => v[1] > 0 && v[3] === a.plan && set.has(v[0] + ':' + v[2]),
        ).length ?? 0) >= 3
      )
    })
  const dual = !!(
    horizon <= 24 &&
    paired &&
    s.applicable === w.applicable &&
    s.applicable &&
    short &&
    w.normal &&
    weekly &&
    w.normal > 0
  )
  const ratio = dual ? s.normal! / w.normal! : 0
  const pool = rows
    .filter((a) => a.row.enabled && a.week.left !== null && (!dual || a.short.left !== null))
    .map((a) => ({
      week: a.week.limited ? 0 : a.week.left! / 100,
      short: a.short.limited ? 0 : (a.short.left ?? 0) / 100,
      wr: a.week.reset!,
      sr: a.short.reset!,
      id: a.row.id,
      unknown: a.anonymous,
    }))
    .sort((a, b) => a.wr - b.wr)
  const points = [] as { time: number; left: number; gap: number; ids: string[] }[]
  if (!Number.isFinite(weekly) || !weekly || weekly < 0 || !pool.length || !rows[0]?.plan)
    return { points, dual }
  let gap = 0
  const steps = horizon === 5 ? 20 : horizon === 24 ? 24 : 28
  const dt = horizon / steps
  for (let i = 0; i <= steps; i++) {
    const t = end + hour * i * dt
    let demand = i ? weekly * dt : 0
    const ids = []
    for (const a of pool) {
      if (a.unknown) continue
      if (!i && a.week) ids.push(a.id)
      const take = Math.max(0, Math.min(demand, a.week, dual ? a.short / ratio : Infinity))
      a.week -= take
      a.short -= take * ratio
      demand -= take
      if (take > 0) ids.push(a.id)
      if (a.wr <= t) {
        a.week = 1
        a.wr = Infinity
        ids.push(a.id)
      }
      if (dual && a.sr <= t) {
        a.short = 1
        a.sr = Infinity
        ids.push(a.id)
      }
    }
    gap += demand
    points.push({ time: t, left: pool.reduce((n, a) => n + (a.unknown ? 0 : a.week), 0), gap, ids })
  }
  return { points, dual }
}
