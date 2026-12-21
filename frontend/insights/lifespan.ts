export const dayMs = 86400000
export type Charge = { day: number; amount: number; kind: 'renewal' | 'card' | 'refund' }
export type Purchase = {
  start: number
  last: number | null
  offset: number
  days: number | null
  price: number
  grace: number
  cards: number
  cardCost: number
  charges?: Charge[]
  source?: string
  batch?: string
  replaces?: string
  reason?: 'expired' | 'banned' | 'removed' | 'other'
}
export type LifeReport = {
  id: string
  version: number | null
  purchase: Purchase | null
  defaults: [number, number | null] | null
  start: number
  end: number
  today: number
  offset: number
  partial: boolean
  quotaPartial: boolean
  truncated: boolean
  first: number | null
  last: number | null
  active: number
  requests: number
  success: number
  input: number
  output: number
  tokens: number
  known: number
  usd: number
  priced?: number
  reference?: number
  usage: number
  finished?: [string, number][]
  cycles: { reset: number; plan: string; points: number }[]
  gaps: number
  identity?: { label: string; plan: string; seen: number } | null
  formerPrice?: {
    first: number
    last: number
    price: number
    days: number
    individual: boolean
  } | null
  alias?: string | null
  note?: string | null
  noteVersion?: number | null
  recovered?: boolean
  recovery?: 'found' | 'partial' | 'missing' | 'existing'
  archived?: boolean
  archiveError?: boolean
  estimated?: boolean
  quotaDeferred?: boolean
  cacheError?: boolean
  periods?: number[]
  daily?: [number, number][]
  asOf?: number
  loss?: number
  resets?: {
    from: number
    at: number
    expected: number
    next: number
    plan: string
    restored: number | null
  }[]
  early: number
  rollbacks: number
}
export const dateText = (day: number) => new Date(day * dayMs).toISOString().slice(0, 10)
export const ordinal = (date: string) => Date.parse(date + 'T00:00:00Z') / dayMs
export const localDay = (t: number, offset: number) => Math.floor((t + offset * 60000) / dayMs)
export function historicalName(r: LifeReport) {
  const label = r.alias || r.identity?.label || (r.id.startsWith('manual-') ? '补录' : '历史账号')
  return label + ' · ' + r.id.slice(-6)
}
export function newPurchase(r: LifeReport): Purchase {
  if (r.purchase)
    return { ...r.purchase, charges: r.purchase.charges?.map((c) => ({ ...c })) ?? [] }
  return {
    start: r.first == null ? r.today : localDay(r.first, r.offset),
    offset: r.offset,
    price: r.defaults?.[0] ?? 0,
    days: r.defaults?.[1] || 30,
    last: null,
    grace: 0,
    cards: 0,
    cardCost: 0,
    charges: [],
  }
}
export const reasons = { expired: '正常到期', banned: '封禁', removed: '主动移除', other: '其他' }
export const chargeNames = { renewal: '续费', card: '重置卡', refund: '退款' }
export function refunds(p: Purchase) {
  return (p.charges ?? []).reduce((n, c) => (c.kind === 'refund' ? n + c.amount : n), 0)
}
export function gross(p: Purchase) {
  return (
    p.price +
    p.cardCost +
    (p.charges ?? []).reduce((total, c) => (c.kind === 'refund' ? total : total + c.amount), 0)
  )
}
export function invested(p: Purchase) {
  return Math.max(0, gross(p) - refunds(p))
}
export function termEnd(p: Purchase) {
  const days = p.days ?? 30
  let next = p.start + days
  for (const c of (p.charges ?? [])
    .filter((c) => c.kind === 'renewal')
    .sort((a, b) => a.day - b.day))
    next = Math.max(c.day, next) + days
  return next - 1
}
export function lifeStats(r: LifeReport) {
  const p = r.purchase
  const start = r.first != null ? localDay(r.first, r.offset) : null
  const observed = start !== null && r.last != null ? localDay(r.last, r.offset) - start + 1 : null
  const elapsed = p ? (p.last ?? r.today) - p.start + 1 : observed
  const work = p
    ? invested(p)
    : r.defaults && r.defaults[0] > 0 && elapsed && r.defaults[1] && !r.truncated && !r.partial
      ? r.defaults[0]
      : null
  const agreed = p
    ? termEnd(p)
    : work !== null && start !== null
      ? start + (r.defaults?.[1] || 30) - 1
      : null
  const days = agreed !== null ? (p?.last ?? r.today) - agreed : null
  const deadline = agreed !== null ? agreed + (p?.grace || 0) : null
  const extraActive =
    agreed !== null && r.last != null ? Math.max(0, localDay(r.last, r.offset) - agreed) : null
  const plans = new Set(r.cycles.map((c) => c.plan))
  const same = plans.size === 1 && !plans.has('') && !plans.has('unknown')
  const shares = same ? r.cycles.reduce((s, c) => s + c.points, 0) / 100 : null
  const reliable = !r.partial && !r.truncated
  const budgetDays = p?.days ?? (p ? 30 : r.defaults?.[1] || 30)
  const estimatedDays =
    p?.last != null
      ? elapsed
      : p
        ? Math.max(elapsed ?? 0, termEnd(p) - p.start + 1)
        : Math.max(observed ?? 0, budgetDays)
  return {
    dailyRate: work !== null && estimatedDays ? work / estimatedDays : null,
    start,
    observed,
    utilization:
      !r.quotaPartial && r.finished?.length && new Set(r.finished.map(([plan]) => plan)).size === 1
        ? r.finished.reduce((sum, [, used]) => sum + used, 0) / r.finished.length
        : null,
    elapsed,
    work,
    days,
    deadline,
    agreed,
    extraActive,
    shares,
    activeCost: reliable && work !== null && r.active ? work / r.active : null,
    calendarCost: work !== null && elapsed ? work / elapsed : null,
    shareCost: !r.truncated && !r.quotaPartial && work !== null && shares ? work / shares : null,
    perUSD: reliable && work !== null && r.known === r.usage && r.usd > 0 ? work / r.usd : null,
  }
}
