import { request } from './api'

export const HOUR = 3_600_000
export const DAY = 24 * HOUR

export const statusLabel = {
  ready: '有周余量', weekLimited: '周额度用尽', shortLimited: '短窗口受限', limited: '额度受限',
  resetPending: '重置待确认', stale: '观测过期', unknown: '周额度未知', readFailed: '读取失败', disabled: '已停用',
} as const

export interface QuotaWindow {
  used: number | null
  resetAtMs: number | null
  reached: boolean
}

export interface PoolAccount {
  id: string
  name: string
  email: string | null
  enabled: boolean
  quota: {
    status: keyof typeof statusLabel
    weekly: QuotaWindow | null
    short: QuotaWindow | null
    observedAtMs: number | null
  }
  history: {
    plan: string | null
    planInferred: boolean
    usedDay: number | null
    perDay: number | null
    busyDay: number | null
    sampleHours: number
    partial: boolean
  }
}

export interface RotationSettings {
  enabled: boolean
  sourceAccountIds: string[] | null
  strategy: 'resetFirst' | 'mostRemaining'
  activeCount: number
  minimumRemaining: number
}

export interface Rotation {
  record: {
    revision: number
    settings: RotationSettings | null
    group: { id: string; name: string; enabled: boolean } | null
    members: string[]
    checkedAtMs: number | null
    changedAtMs: number | null
    outcome: 'applied' | 'waiting' | 'groupDisabled' | 'failed' | null
  }
}

export interface PoolScope { id: string; name: string }
export interface PoolDirectoryEntry { id: string; name: string; enabled: boolean }
export interface PoolOverview {
  nowMs: number
  accounts: PoolAccount[]
  scopes: PoolScope[]
  directory: PoolDirectoryEntry[]
  rotation: Rotation
  historyLoaded: boolean
  warmup: { enabled: boolean; cron: string; model: string | null } | null
}

export const poolApi = {
  overview: (clientKeyId: string | null, history = true) =>
    request<PoolOverview>('api/pool/overview', { clientKeyId, history }),
  refresh: (clientKeyId: string | null, accountIds: string[]) =>
    request<{ results: Record<string, 'updated' | 'unobserved' | 'failed' | 'unsupported'> }>('api/pool/refresh', { clientKeyId, accountIds }),
  saveRotation: (settings: RotationSettings, expectedRevision: number) =>
    request<Rotation>('api/pool/rotation', { settings, expectedRevision }),
  reconcile: () => request<Rotation>('api/pool/reconcile', {}),
}

const plans: Record<string, string> = { free: 'Free', plus: 'Plus', pro: 'Pro', team: 'Team', business: 'Business', enterprise: 'Enterprise', edu: 'Edu', pro_lite: 'Pro Lite', go: 'Go' }
export const planLabel = (value: string | null) => value ? plans[value] ?? value : '套餐未知'

export function weeklyRemaining(account: PoolAccount): number | null {
  const { status, weekly } = account.quota
  if (status === 'weekLimited') return 0
  if (status !== 'ready' && status !== 'shortLimited' && status !== 'limited') return null
  return weekly?.used == null ? null : 100 - weekly.used
}

const amountFormatter = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 2 })
export const amount = (value: number) => value > 0 && value < 0.01 ? '<0.01' : amountFormatter.format(value)
export const percent = (value: number | null | undefined) => value == null ? '—' : `${amount(value)}%`

const timeFormatter = new Intl.DateTimeFormat('zh-CN', { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })
export const dateTime = (at: number | null | undefined) => at == null ? '—' : timeFormatter.format(at)

export function timeUntil(at: number, now: number) {
  const minutes = Math.max(1, Math.ceil((at - now) / 60_000))
  const hours = Math.floor(minutes / 60)
  if (hours >= 24) return `${Math.floor(hours / 24)} 天${hours % 24 ? ` ${hours % 24} 小时` : ''}后`
  if (hours) return `${hours} 小时${minutes % 60 ? ` ${minutes % 60} 分钟` : ''}后`
  return `${minutes} 分钟后`
}

export function cohorts(accounts: PoolAccount[]) {
  const groups = new Map<string, PoolAccount[]>()
  for (const account of accounts) {
    const plan = account.history.plan
    if (!account.enabled || !plan) continue
    const members = groups.get(plan) ?? []
    members.push(account)
    groups.set(plan, members)
  }
  return [...groups.entries()].sort(([planA, a], [planB, b]) => b.length - a.length || planA.localeCompare(planB))
    .map(([plan, accounts]) => {
      const covered = accounts.filter(account => weeklyRemaining(account) != null)
      const sampled = covered.filter(account => account.history.perDay != null)
      const usedDay = covered.filter(account => account.history.usedDay != null)
      const knownUsage = covered.filter(account => account.quota.weekly?.used != null)
      return {
        plan, accounts, covered: covered.length, sampled: sampled.length, usedDayCount: usedDay.length,
        remaining: covered.reduce((sum, account) => sum + (weeklyRemaining(account) ?? 0) / 100, 0),
        used: knownUsage.length ? knownUsage.reduce((sum, account) => sum + (account.quota.weekly?.used ?? 0) / 100, 0) : null,
        usedDay: usedDay.reduce((sum, account) => sum + (account.history.usedDay ?? 0) / 100, 0),
        normal: sampled.length ? sampled.reduce((sum, account) => sum + (account.history.perDay ?? 0) / 100, 0) : null,
        busy: sampled.length ? sampled.reduce((sum, account) => sum + (account.history.busyDay ?? 0) / 100, 0) : null,
        partial: accounts.length !== covered.length || accounts.length !== sampled.length || sampled.some(account => account.history.partial || account.history.sampleHours < 24),
      }
    })
}

export interface Point { at: number; remaining: number }
export interface Reset { at: number; id: string; name: string; recovered: number }
export interface Forecast {
  points: Point[]
  resets: Reset[]
  gaps: { start: number; end: number }[]
  minimum: number
}

/** Apply only the first observed reset for each account. Expired windows supply no current balance. */
export function forecast(accounts: PoolAccount[], now: number, hours: number, dailyDemand: number): Forecast {
  const end = now + hours * HOUR
  const buckets = accounts.flatMap(account => {
    const left = weeklyRemaining(account)
    return left == null ? [] : [{ account, left: left / 100, reset: account.quota.weekly?.resetAtMs ?? Infinity }]
  }).sort((a, b) => a.reset - b.reset || a.account.id.localeCompare(b.account.id))
  const dated = buckets.filter(bucket => bucket.reset > now && bucket.reset <= end)
  const spendOrder = new Map(buckets.filter(bucket => bucket.left > 0).map(bucket => [bucket.account.id, bucket]))
  const resets: Reset[] = []
  const gaps: Forecast['gaps'] = []
  let balance = buckets.reduce((total, bucket) => total + bucket.left, 0)
  const points: Point[] = [{ at: now, remaining: balance }]
  const rate = Math.max(0, dailyDemand) / DAY
  let at = now
  const record = (time: number, remaining: number) => { points.push({ at: time, remaining }) }
  const drain = (until: number) => {
    if (until <= at) return
    const before = balance
    let demand = (until - at) * rate
    if (rate > 0 && demand > before + 1e-9) {
      const start = Math.min(until, at + before / rate)
      const previous = gaps.at(-1)
      if (previous?.end === start) previous.end = until
      else gaps.push({ start, end: until })
      record(start, 0)
    }
    // Spending the balance that expires first is the stated forecast assumption.
    for (const [id, bucket] of spendOrder) {
      if (demand <= 0) break
      const use = Math.min(bucket.left, demand)
      bucket.left -= use
      demand -= use
      balance = Math.max(0, balance - use)
      if (bucket.left === 0) spendOrder.delete(id)
    }
    record(until, balance)
    at = until
  }
  for (const bucket of dated) {
    drain(bucket.reset)
    const recovered = 1 - bucket.left
    resets.push({ at: bucket.reset, id: bucket.account.id, name: bucket.account.name, recovered })
    balance += recovered
    bucket.left = 1
    spendOrder.delete(bucket.account.id)
    spendOrder.set(bucket.account.id, bucket)
    record(at, balance)
  }
  drain(end)
  return { points, resets, gaps, minimum: points.reduce((min, point) => Math.min(min, point.remaining), points[0].remaining) }
}
