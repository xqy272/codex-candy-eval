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
  observed7d?: number | null
  partial: boolean
  readIncomplete?: boolean
  omittedEnds?: number
  omittedIncreases?: number
  mergedResets?: number
  planConflict?: number | null
  gaps: number
  rollbacks: number
  latest?: { plan_type: string; observed_at_ms: number } | null
  increases: [number, number, number, string][]
  ends: [number, number, number | null, string, string][]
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
  groups?: string[]
  profile?: { plan: string | null; state: string } | null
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
  const previous =
    reason === '观测过期' && reset && reset > now && used != null && used >= 0 && used <= 100
      ? 100 - used
      : null
  const left = !reason && used != null ? 100 - used : null
  const limited = !!(
    w &&
    fresh &&
    matches.length === 1 &&
    w.window_seconds === seconds &&
    (!reset || reset > now) &&
    (w.limit_reached || used === 100)
  )
  return { left, previous, applies, limited, reset, raw: matches, key, reason, history: row[k] }
}
export function inspect(row: Row, now: number) {
  const evidence = windows
    .flatMap((k) => row[k]?.latest ?? [])
    .sort((a, b) => b.observed_at_ms - a.observed_at_ms)
  const last = evidence[0],
    at = last?.observed_at_ms
  const recorded = last?.plan_type.trim().toLowerCase() ?? ''
  const raw = row.profile?.plan?.trim().toLowerCase() ?? ''
  const profile = raw === 'unknown' ? '' : raw
  const recent = !!at && at <= now && now - at <= 7 * 24 * hour
  const concrete = (v: string) => !!v && !['unknown', 'pro'].includes(v)
  const useProfile = concrete(profile)
  const plan = useProfile ? profile : recorded || profile
  const conflict = recent && concrete(recorded) && useProfile && recorded !== profile
  const origin = useProfile ? '宿主资料' : '额度历史'
  const planReason = (() => {
    if (
      conflict ||
      windows.some((k) => (row[k]?.planConflict ?? -1) >= Math.max(at ?? 0, now - 7 * 24 * hour))
    )
      return '套餐记录冲突'
    if (
      recent &&
      evidence.some((s) => s.observed_at_ms === at && s.plan_type.trim().toLowerCase() !== recorded)
    )
      return '套餐记录冲突'
    if (useProfile) return ''
    if (!plan || plan === 'unknown' || !at) return '缺少套餐记录'
    if (plan === 'pro') return 'Pro 档位未知'
    if (at > now) return '观测时间异常'
    if (now - at > 7 * 24 * hour) return '套餐记录超过 7 天'

    return ''
  })()
  const classified = !planReason
  // Inferred plans can group observed percentages, but cannot exempt a missing 5H window.
  const current =
    classified &&
    recent &&
    recorded === plan &&
    !!at &&
    now - at <= hour / 2 &&
    !!row.quota?.observed &&
    row.quota.observed <= now &&
    Math.abs(at - row.quota.observed) <= hour / 2 &&
    !row.retained &&
    windows.every((k) => row[k] && !row[k]?.readIncomplete)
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
  return {
    row,
    plan,
    at,
    origin,
    recorded,
    current,
    classified,
    planReason,
    week,
    short,
    state,
    recovery,
    anonymous,
  }
}
export type Account = ReturnType<typeof inspect>
export function summarize(rows: Account[], k: Period, end: number) {
  const enabled = rows.filter((a) => a.row.enabled)
  const known = enabled.filter((a) => a[k].left != null)
  const shares = known.reduce((s, a) => s + a[k].left! / 100, 0)
  const frozen = known.reduce((s, a) => s + (a.state === '受限' ? a[k].left! / 100 : 0), 0)
  const bins = Array.from({ length: 24 }, () => ({ points: 0, ids: new Set<string>() }))
  let samples = 0,
    total = 0
  const covered = new Set<string>()
  const exclusions = new Map<string, string>()
  for (const a of enabled) {
    const history = a[k].history
    if (!history || a[k].applies !== true) {
      exclusions.set(a.row.id, history ? '窗口不适用或未知' : '无历史')
      continue
    }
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
    const reason = !a.classified
      ? '套餐不明'
      : a[k].left === null
        ? a[k].reason || '余量未知'
        : a.anonymous
          ? '受限窗口未知'
          : history.readIncomplete
            ? '历史读取不完整'
            : history.omittedIncreases
              ? '增量截断'
              : count < 3
                ? '不足 3 段'
                : elapsed < 12 * hour
                  ? '覆盖不足 12 小时'
                  : ''
    if (reason) exclusions.set(a.row.id, reason)
    else covered.add(a.row.id)
  }
  const applicable = enabled.filter((a) => a[k].applies === true).length
  const unknown = enabled.filter((a) => a[k].applies == null).length
  const reliable = covered.size > 0 && covered.size === enabled.length
  return {
    covered,
    exclusions,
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

// Extrapolate only paired observation intervals, without treating gaps as idle time.
export function observedRate(a: Account) {
  const h = a.week.history
  if (
    !a.classified ||
    !h ||
    h.readIncomplete ||
    h.omittedIncreases ||
    h.increases.some((d) => d[3] !== a.plan)
  )
    return null
  const duration = h.increases.reduce((n, d) => n + d[2], 0)
  return duration >= hour ? (h.increases.reduce((n, d) => n + d[1], 0) * hour) / duration : null
}

// Both rates stay in their own units. Simulate the same workload fraction on each account.
export function forecast(
  rows: Account[],
  end: number,
  horizon: number,
  mode: string,
  custom: number,
) {
  const enabled = rows.filter((a) => a.row.enabled)
  const eligible = summarize(enabled, 'week', end)
  const recent = mode === 'observed'
  if (recent) {
    eligible.covered.clear()
    for (const a of enabled) {
      if (a.classified && a.week.left !== null && !a.anonymous) {
        if (observedRate(a) !== null) {
          eligible.covered.add(a.row.id)
          eligible.exclusions.delete(a.row.id)
        } else if (!a.week.history?.readIncomplete && !a.week.history?.omittedIncreases)
          eligible.exclusions.set(a.row.id, '同套餐观测不足 1 小时')
      }
    }
  }
  // Rate and available capacity must describe exactly the same accounts.
  const cohort = enabled.filter((a) =>
    mode === 'custom'
      ? a.classified && a.week.left !== null && !a.anonymous
      : eligible.covered.has(a.row.id),
  )
  const excluded = new Map<string, string[]>()
  if (mode !== 'custom')
    for (const [id, reason] of eligible.exclusions) {
      if (!excluded.has(reason)) excluded.set(reason, [])
      excluded.get(reason)!.push(id)
    }
  const coverage = { included: cohort.length, total: enabled.length, excluded }
  const w = summarize(cohort, 'week', end),
    s = summarize(cohort, 'short', end)
  const weekly = recent
    ? cohort.reduce((s, a) => s + observedRate(a)!, 0) / 100
    : mode === 'custom'
      ? custom / 24
      : mode === 'busy'
        ? w.busy
        : w.normal
  const short = mode === 'busy' ? s.busy : s.normal
  const paired = cohort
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
    !recent &&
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
  const pool = cohort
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
    return { points, dual, ...coverage }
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
  return { points, dual, ...coverage }
}
