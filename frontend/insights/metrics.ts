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
  pairs?: [number, number, number]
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
  daily?: [number, string, number][]
  recent?: [number, string, number][]
  increases: [number, number, number, string, number?, number?][]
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
  profile?: { auth?: string; plan: string | null; state: string } | null
  enabled: boolean
  quota: { observed: number | null; limited: boolean; windows: Raw[] } | null
  short?: History
  week?: History
  retained?: boolean
  activity?: Partial<Record<Period, { unknown: boolean; work: Record<string, number> }>> | null
  checkedAt?: number
}

export function ageText(ms: number) {
  if (ms < 60000) return '刚刚'
  if (ms < 2 * hour) return Math.floor(ms / 60000) + ' 分钟前'
  if (ms < 24 * hour) return Math.floor(ms / hour) + ' 小时前'
  return Math.floor(ms / (24 * hour)) + ' 天前'
}

export type Deduct = (
  id: string,
  plan: string,
  k: Period,
  work: Record<string, number>,
) => { points: number; source: string; error: number | null } | null

function read(row: Row, k: Period, now: number, plan: string, current: boolean, deduct?: Deduct) {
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
  let reason = quality()
  const age = at && at <= now ? ageText(now - at) : ''
  const valid = used != null && Number.isFinite(used) && used >= 0 && used <= 100
  const previous = valid && (reason === '观测过期' || reason === '重置待确认') ? 100 - used : null
  const checked = row.checkedAt
  const activity = row.activity?.[k]
  const verified = !!(
    activity &&
    !activity.unknown &&
    checked &&
    at &&
    at <= checked &&
    checked <= now
  )
  const rolled = !!(verified && reset && at && reset > at && reset <= checked! && valid)
  const duration = seconds * 1000
  const next = rolled ? reset! + (1 + Math.floor((checked! - reset!) / duration)) * duration : reset
  const limited = !!(
    w &&
    at &&
    at <= now &&
    !row.retained &&
    matches.length === 1 &&
    w.window_seconds === seconds &&
    (reset ? reset > now : fresh) &&
    (w.limit_reached || used === 100)
  )
  let left = !reason && valid ? 100 - used : null
  let basis = ''
  let deduction: ReturnType<Deduct> = null
  if (limited) {
    left = 0
    reason = ''
  } else if (
    verified &&
    next &&
    next > now &&
    valid &&
    (!reason || reason === '观测过期' || (rolled && reason === '重置待确认'))
  ) {
    const work = activity!.work
    const active = Object.keys(work).length > 0
    if (active) deduction = deduct?.(row.id, plan, k, work) ?? null
    if (!active || deduction) {
      const base = rolled ? 100 : 100 - used
      left = Math.max(0, base - (deduction?.points ?? 0))
      basis = rolled ? '预计重置' : active ? '用量推算' : reason ? '闲置推算' : ''
      reason = ''
    } else if (!reason && at && now - at <= hour / 2) {
      basis = '近期观测'
    } else {
      left = null
      reason = '消耗样本不足'
    }
  } else if (activity?.unknown && !reason) {
    if (at && now - at <= hour / 2 && valid) {
      if (Object.keys(activity.work).length)
        deduction = deduct?.(row.id, plan, k, activity.work) ?? null
      left = Math.max(0, 100 - used - (deduction?.points ?? 0))
      basis = '近期观测'
    } else {
      left = null
      reason = '消耗待确认'
    }
  }
  const reference = !!basis
  return {
    left,
    previous: left !== null ? null : previous,
    observedLeft: valid ? 100 - used : null,
    basis,
    deduction,
    applies,
    limited,
    reset: reference ? next : reset,
    raw: matches,
    key,
    reason,
    reference,
    age,
    history: row[k],
  }
}
export function inspect(row: Row, now: number, deduct?: Deduct) {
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
  const week = read(row, 'week', now, plan, current, classified ? deduct : undefined),
    short = read(row, 'short', now, plan, current, classified ? deduct : undefined)
  const required = [week, short].filter((w) => w.applies !== false)
  const blockers = required.filter((w) => w.limited)
  const anonymous =
    row.quota?.limited &&
    !blockers.length &&
    !required.some(
      (w) => w.basis === '预计重置' && (w.raw[0]?.limit_reached || w.observedLeft === 0),
    ) &&
    !!row.quota.observed &&
    row.quota.observed <= now
  const state = !row.enabled
    ? '停用'
    : row.retained
      ? '待确认'
      : anonymous || blockers.length
        ? '受限'
        : required.every((w) => w.left != null && w.left > 0)
          ? '有余量'
          : required.some((w) => w.reference && w.left === 0)
            ? '预计耗尽'
            : '待确认'
  const exhausted = required.filter((w) => w.limited || w.left === 0)
  const recovery =
    (state === '受限' || state === '预计耗尽') &&
    !anonymous &&
    exhausted.length &&
    required.every((w) => w.reset && w.reset > now && !w.reason && w.left !== null)
      ? Math.max(...exhausted.map((w) => w.reset!))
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
  const usable = enabled.filter((a) => a[k].left != null)
  const known = usable.filter((a) => !a[k].reference)
  const references = enabled.filter((a) => a[k].reference)
  const referenceShares = references.reduce((s, a) => s + a[k].left! / 100, 0)
  const shares = known.reduce((s, a) => s + a[k].left! / 100, 0)
  const frozen = usable.reduce((s, a) => s + (a.state === '受限' ? a[k].left! / 100 : 0), 0)
  const bins = Array.from({ length: 24 }, () => ({ points: 0, ids: new Set<string>() }))
  let sparse = 0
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
    for (const [t, delta, duration, plan, segments = 1] of history.increases) {
      if (plan !== a.plan || t - duration < end - 24 * hour || t >= end) continue
      const bin = bins[24 + Math.floor((t - end) / hour)]
      bin.points += delta
      bin.ids.add(a.row.id)
      total += delta
      count += segments
      elapsed += duration
    }
    if (count) samples++
    if (count && elapsed < 12 * hour) sparse++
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
                : ''
    if (reason) exclusions.set(a.row.id, reason)
    else covered.add(a.row.id)
  }
  const applicable = enabled.filter((a) => a[k].applies === true).length
  const unknown = enabled.filter((a) => a[k].applies == null).length
  const reliable = covered.size > 0 && covered.size === enabled.length
  return {
    sparse,
    covered,
    exclusions,
    average: usable.length ? ((shares + referenceShares) * 100) / usable.length : null,
    shares,
    references: references.length,
    breakdown: ['闲置推算', '用量推算', '预计重置', '近期观测']
      .flatMap((basis) => {
        const n = references.filter((a) => a[k].basis === basis).length
        return n ? [basis + ' ' + n + ' 个'] : []
      })
      .join(' · '),
    referenceShares,
    estimatedShares: shares + referenceShares,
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

// Estimate the conversion between quota percentages directly from simultaneous
// activity. API list prices may change without a change in either allowance.
export function shortPerWeek(a: Account, end: number, allowSparse = false) {
  const h = a.short.history
  if (
    !h ||
    h.readIncomplete ||
    h.omittedIncreases ||
    a.short.left === null ||
    a.week.history?.readIncomplete ||
    a.week.history?.omittedIncreases
  )
    return null
  if (h.pairs) {
    const [n, s, w] = h.pairs
    if (h.latest?.plan_type?.trim().toLowerCase() !== a.plan) return null
    return (n >= 3 || (allowSparse && n > 0 && s >= 5 && w >= 5)) && s > 0 && w > 0 ? s / w : null
  }
  const bins = new Map<number, number>()
  for (const [at, delta, duration, plan] of a.week.history?.increases ?? []) {
    if (plan !== a.plan || at - duration < end - 24 * hour || at >= end) continue
    const bin = Math.floor((at - end) / hour)
    bins.set(bin, (bins.get(bin) ?? 0) + delta)
  }
  let paired = 0,
    short = 0,
    week = 0
  const counted = new Set<number>()
  for (const [at, delta, duration, plan, , matches] of h.increases) {
    if (!matches || plan !== a.plan || at - duration < end - 24 * hour || at >= end) continue
    const bin = Math.floor((at - end) / hour)
    const weekly = bins.get(bin)
    if (!weekly) continue
    if (!counted.has(bin)) week += weekly
    counted.add(bin)
    paired += matches
    short += delta
  }
  const enough = paired >= 3 || (allowSparse && paired > 0 && short >= 5 && week >= 5)
  return enough && short > 0 && week > 0 ? short / week : null
}

type Gap = {
  start: number
  recovered: number | null
  estimatedReset: boolean
  missing: number
  short: string[]
  week: string[]
  restored: string[]
}
// A missing short-window conversion must not turn into unlimited supply.
export function pairedRates(rows: Account[], end: number) {
  const byPlan = new Map<string, number[]>()
  const sparse = new Map<string, number[]>()
  const own = new Map<string, number>()
  for (const a of rows) {
    if (!a.classified || !a.row.enabled || a.short.applies !== true) continue
    const ratio = shortPerWeek(a, end)
    const value = ratio ?? shortPerWeek(a, end, true)
    if (!value) continue
    const groups = ratio ? byPlan : sparse
    if (ratio) own.set(a.row.id, ratio)
    if (!groups.has(a.plan)) groups.set(a.plan, [])
    groups.get(a.plan)!.push(value)
  }
  for (const groups of [byPlan, sparse]) {
    for (const list of groups.values()) list.sort((a, b) => a - b)
  }
  return (a: Account) => {
    const list = byPlan.get(a.plan) ?? sparse.get(a.plan)
    return own.get(a.row.id) ?? (list ? list[Math.floor(list.length / 2)] : null)
  }
}

type Point = {
  time: number
  left: number
  short: number
  gap: number
  ids: string[]
  resets: string[]
  shortResets: string[]
  inferredWeek: string[]
  inferred: string[]
  before: number
  beforeShort: number
  gapAt: number | null
}
const eps = 1e-8
export type Removed = [number, string, string, number][]
export type DemandScope = {
  history: Account[]
  removed?: Removed
  constrained?: boolean
  plan: string
}
export type Simulation = { extra: number; retire: string[]; after: number }

// The observed load belongs to the historical plan, even when the account has since left.
export function workload(scope: DemandScope, end: number) {
  const bins = Array<number>(24).fill(0),
    daily = Array<number>(7).fill(0),
    seen = new Set<number>()
  let samples = 0,
    sparse = 0,
    former = 0,
    rate = 0,
    partial = !!scope.constrained
  const ids = new Set<string>()
  for (const a of scope.history) {
    const h = a.week.history
    if (!h || h.readIncomplete || h.omittedIncreases) {
      if (a.plan === scope.plan) partial = true
      continue
    }
    let count = 0,
      points = 0,
      duration = 0
    for (const [t, d, ms, p, n = 1] of h.increases) {
      if (p !== scope.plan || t - ms < end - 24 * hour || t >= end) continue
      bins[24 + Math.floor((t - end) / hour)] += d / 100
      count += n
      points += d
      duration += ms
    }
    for (const [i, p, d] of h.daily ?? [])
      if (p === scope.plan && i >= 0 && i < 7) {
        daily[i] += d / 100
        seen.add(i)
      }
    if (!count) continue
    ids.add(a.row.id)
    if (count >= 3) samples++
    if (duration < 12 * hour) sparse++
    if (!a.row.enabled || a.plan !== scope.plan) former += points / 100
    if (duration >= hour) rate += (points * hour) / duration / 100
  }
  for (const [t, id, p, d] of scope.removed ?? []) {
    if (p !== scope.plan || t < end - 168 * hour || t >= end) continue
    const day = 7 + Math.floor((t - end) / (24 * hour))
    daily[day] += d / 100
    seen.add(day)
    partial = true
    if (day === 6) {
      bins[24 + Math.floor((t - end) / hour)] += d / 100
      former += d / 100
      ids.add(id)
    }
  }
  // Walk forward without looking at the target day. Missing days cannot stand for zero demand.
  const replay = []
  for (let i = 3; i < 7; i++) {
    if (!seen.has(i)) continue
    const past = daily
      .slice(0, i)
      .filter((_, j) => seen.has(j))
      .sort((a, b) => a - b)
    if (past.length < 3) continue
    const expected =
      (past[Math.floor(past.length / 2)] + past[Math.floor((past.length - 1) / 2)]) / 2
    replay.push({ day: i, expected, observed: daily[i] })
  }
  const days = [...seen].map((i) => daily[i]).sort((a, b) => a - b)
  const total = bins.reduce((n, d) => n + d, 0)
  const median =
    days.length >= 3
      ? (days[Math.floor(days.length / 2)] + days[Math.floor((days.length - 1) / 2)]) / 2
      : null
  return {
    ids,
    former,
    samples,
    sparse,
    partial,
    rate,
    total,
    peak: Math.max(...bins),
    daily,
    replay,
    days: days.length,
    median,
    high: days.length >= 3 ? days[Math.ceil(days.length * 0.9) - 1] : null,
  }
}

export function forecast(
  rows: Account[],
  end: number,
  horizon: number,
  mode: string,
  custom: number,
  requests?: Record<string, { hours: number[] }>,
  estimates?: import('./limits').Limits,
  scenario = '',
  scope?: DemandScope,
  simulation?: Simulation,
) {
  const enabled = rows.filter((a) => a.row.enabled)
  const eligible = summarize(enabled, 'week', end)
  const recent = mode === 'observed'
  const excluded = new Map<string, string[]>()
  const unmatched: string[] = []
  const demandSource = workload(scope ?? { history: rows, plan: enabled[0]?.plan ?? '' }, end)
  const reserves: string[] = []
  const pool = []
  const rate = pairedRates(enabled, end)
  for (const a of enabled) {
    const id = a.row.id
    const relevant = a.short.applies !== false
    const limit = estimates?.get(id)
    const paired = relevant ? rate(a) : null
    const ratio =
      paired ??
      (relevant ? limit?.workloadRatio : null) ??
      (relevant && !scenario && limit?.short.full && limit.week.full
        ? limit.week.full / limit.short.full
        : null)
    const selected = limit?.scenario
    const model = selected?.model === scenario ? selected : undefined
    const weekFactor = scenario ? model?.weekFactor : 1
    const shortFactor = scenario ? model?.shortFactor : 1
    let reason = !a.classified
      ? '套餐不明'
      : a.anonymous
        ? '受限窗口未知'
        : a.week.left === null
          ? a.week.reason || '周余量未知'
          : !a.week.reset
            ? '周重置未知'
            : relevant && a.short.left === null
              ? '5H 余量未知'
              : relevant && !a.short.reset
                ? '5H 重置未知'
                : ''
    let reserve = false
    if (!reason && mode !== 'custom') {
      reason = recent
        ? observedRate(a) === null
          ? '同套餐观测不足 1 小时'
          : ''
        : (eligible.exclusions.get(id) ?? '')
      // A confirmed idle window can supply demand even without enough
      // increments to estimate its own consumption rate.
      if (
        reason &&
        ((a.short.reference && !a.short.deduction && !a.week.deduction) ||
          (a.row.checkedAt === end &&
            a.row.activity?.week?.unknown === false &&
            (!relevant || a.row.activity?.short?.unknown === false))) &&
        (reason === '不足 3 段' || reason === '同套餐观测不足 1 小时' || reason === '无历史')
      ) {
        reserve = !demandSource.ids.has(id)
        reason = ''
      }
    }
    if (
      !reason &&
      scenario &&
      (!weekFactor ||
        !Number.isFinite(weekFactor) ||
        weekFactor < 0 ||
        (relevant && (!shortFactor || !Number.isFinite(shortFactor) || shortFactor < 0 || !ratio)))
    )
      reason = '模型或配对样本不足'
    if (!reason && relevant && !ratio) reason = '5H 换算样本不足'
    if (reason) {
      const list = excluded.get(reason) ?? []
      list.push(id)
      excluded.set(reason, list)
      continue
    }
    if (relevant && !shortPerWeek(a, end)) unmatched.push(id)
    if (reserve) reserves.push(id)

    pool.push({
      id,
      week: a.week.limited ? 0 : a.week.left! / 100,
      short: a.short.limited ? 0 : (a.short.left ?? 0) / 100,
      weekFactor: weekFactor!,
      shortFactor: (ratio ?? 0) * (shortFactor ?? 0),
      blocked: a.short.limited,
      wr: a.week.reset!,
      sr: ratio || a.short.limited ? a.short.reset! : Infinity,
      initial: a.short.basis === '预计重置' ? null : a.short.reset,
      simulatedWeek: a.week.basis === '预计重置',
    })
  }
  const retired = new Set(simulation?.retire)
  const retireAt = end + (simulation?.after ?? Infinity) * hour
  if (simulation?.extra && pool.length) {
    const ref = [...pool].sort((a, b) => a.shortFactor - b.shortFactor)[Math.floor(pool.length / 2)]
    for (let i = 0; i < Math.min(100, simulation.extra); i++)
      pool.push({
        ...ref,
        id: 'sim-' + i,
        week: 1,
        short: 1,
        blocked: false,
        wr: end + 168 * hour,
        sr: ref.shortFactor ? end + 5 * hour : Infinity,
        initial: null,
        simulatedWeek: true,
      })
  }
  // Allocate work to the account that loses its current week first.
  pool.sort((a, b) => a.wr - b.wr)
  const dualCount = pool.filter((a) => a.shortFactor > 0).length
  const dual = dualCount > 0
  const weekly = recent
    ? demandSource.rate
    : mode === 'custom'
      ? custom / 24
      : mode === 'median'
        ? (demandSource.median ?? 0) / 24
        : mode === 'high'
          ? (demandSource.high ?? 0) / 24
          : !demandSource.samples
            ? null
            : mode === 'busy'
              ? demandSource.peak
              : demandSource.total / 24
  const hourlyRequests = Array<number>(24).fill(0)
  if (requests)
    for (const id of demandSource.ids) {
      requests[id]?.hours.forEach((n, i) => {
        hourlyRequests[i] += n
      })
    }
  const requestCount = hourlyRequests.reduce((n, v) => n + v, 0)
  const rhythmic = mode === 'rhythm'
  const points: Point[] = []
  const gaps: Gap[] = []
  const report = {
    points,
    dual,
    dualCount,
    unmatched,
    reserves,
    included: pool.length,
    total: enabled.length,
    excluded,
    sparse: demandSource.sparse,
    demandSource,
    requestCount,
    weekly,
    gaps,
    demand: 0,
    inferred: 0,
  }
  if (
    !weekly ||
    !Number.isFinite(weekly) ||
    weekly < 0 ||
    !pool.length ||
    (rhythmic && !requestCount)
  )
    return report

  const step = horizon === 5 ? hour / 4 : hour
  const until = end + horizon * hour
  const events = new Set<number>([end, until])
  for (let t = end + step; t < until; t += step) events.add(t)
  // Round late in very large pools. Never grant capacity before the reset.
  const schedule = (t: number) => {
    if (t > end && t <= until)
      events.add(pool.length > 64 ? end + Math.ceil((t - end) / (step / 4)) * (step / 4) : t)
  }
  if (retireAt > end && retireAt <= until) events.add(retireAt)
  for (const a of pool) {
    schedule(a.wr)
    schedule(a.sr)
    if (a.shortFactor > 0) for (let t = a.sr + 5 * hour; t <= until; t += 5 * hour) schedule(t)
  }
  let prev = end,
    gap = 0
  let outage: Gap | null = null
  for (const t of [...events].sort((a, b) => a - b)) {
    const segment = Math.floor((prev - end) / hour) % 24
    const due =
      ((weekly * (t - prev)) / hour) *
      (rhythmic ? (hourlyRequests[segment] * 24) / requestCount : 1)
    report.demand += due
    let demand = due
    const p: Point = {
      time: t,
      ids: [],
      resets: [],
      shortResets: [],
      inferredWeek: [],
      inferred: [],
      gap: 0,
      gapAt: null,
      left: 0,
      short: 0,
      before: 0,
      beforeShort: 0,
    }
    const restored: string[] = []
    const short: string[] = [],
      week: string[] = []
    for (const a of pool) {
      if (retired.has(a.id) && prev >= retireAt) continue
      const capacity = a.blocked
        ? 0
        : Math.min(a.week / a.weekFactor, a.shortFactor ? a.short / a.shortFactor : Infinity)
      const take = Math.min(demand, capacity)
      a.week = Math.max(0, a.week - take * a.weekFactor)
      a.short = Math.max(0, a.short - take * a.shortFactor)
      demand -= take
      if (take > 0 || (!due && capacity > eps)) p.ids.push(a.id)
      p.before += a.week
      if (a.shortFactor) p.beforeShort += Math.min(a.short, (a.week * a.shortFactor) / a.weekFactor)
      const blockedWeek = a.week <= eps
      const blockedShort = a.blocked || (!!a.shortFactor && a.short <= eps)
      if (blockedWeek) week.push(a.id)
      if (blockedShort) short.push(a.id)
      if (retired.has(a.id) && t >= retireAt) continue
      if (a.wr <= t) {
        if (a.simulatedWeek) {
          p.inferredWeek.push(a.id)
          report.inferred++
        } else p.resets.push(a.id)
        a.week = 1
        a.wr = Infinity
      }
      if (a.sr <= t) {
        if (a.sr === a.initial) p.shortResets.push(a.id)
        else {
          p.inferred.push(a.id)
          report.inferred++
        }
        a.short = 1
        a.blocked = false
        a.sr = a.shortFactor ? a.sr + 5 * hour : Infinity
      }
      if (
        (blockedWeek || blockedShort) &&
        a.week > eps &&
        !a.blocked &&
        (!a.shortFactor || a.short > eps)
      )
        restored.push(a.id)
      p.left += a.week
      if (a.shortFactor) p.short += Math.min(a.short, (a.week * a.shortFactor) / a.weekFactor)
    }
    if (demand > eps) {
      p.gapAt = prev + (t - prev) * (1 - demand / due)
      if (!outage) {
        outage = {
          start: p.gapAt,
          recovered: null,
          estimatedReset: false,
          missing: 0,
          short,
          week,
          restored: [],
        }
        gaps.push(outage)
      }
      gap += demand
      outage.missing += demand
      if (!p.ids.length) p.ids = [...new Set([...short, ...week])]
    }
    if (outage && restored.length) {
      outage.recovered = t
      outage.restored = restored
      outage.estimatedReset = restored.some(
        (id) => p.inferred.includes(id) || p.inferredWeek.includes(id),
      )
      outage = null
    }
    p.gap = gap
    points.push(p)
    prev = t
  }
  return report
}
