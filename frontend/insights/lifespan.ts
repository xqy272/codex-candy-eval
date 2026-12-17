export const dayMs = 86400000
export type Charge = { day: number; amount: number; kind: 'renewal' | 'card' }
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
  early: number
  rollbacks: number
}
export const dateText = (day: number) => new Date(day * dayMs).toISOString().slice(0, 10)
export const ordinal = (date: string) => Date.parse(date + 'T00:00:00Z') / dayMs
export const localDay = (t: number, offset: number) => Math.floor((t + offset * 60000) / dayMs)
export function newPurchase(r: LifeReport): Purchase {
  if (r.purchase)
    return { ...r.purchase, charges: r.purchase.charges?.map((c) => ({ ...c })) ?? [] }
  return {
    start: r.first == null ? r.today : localDay(r.first, r.offset),
    offset: r.offset,
    price: r.defaults?.[0] ?? 0,
    days: null,
    last: null,
    grace: 0,
    cards: 0,
    cardCost: 0,
    charges: [],
  }
}
export function invested(p: Purchase) {
  return p.price + p.cardCost + (p.charges ?? []).reduce((total, c) => total + c.amount, 0)
}
export function lifeStats(r: LifeReport) {
  const p = r.purchase
  const start = r.first != null ? localDay(r.first, r.offset) : null
  const observed = start !== null && r.last != null ? localDay(r.last, r.offset) - start + 1 : null
  const elapsed = p ? (p.last ?? r.today) - p.start + 1 : observed
  const work = p
    ? invested(p)
    : r.defaults &&
        r.defaults[0] > 0 &&
        elapsed &&
        r.defaults[1] &&
        elapsed <= r.defaults[1] &&
        !r.partial
      ? r.defaults[0]
      : null
  const days = elapsed !== null && p?.days ? elapsed - p.days : null
  const deadline = p?.days ? p.start + p.days + p.grace - 1 : null
  const plans = new Set(r.cycles.map((c) => c.plan))
  const same = plans.size === 1 && !plans.has('') && !plans.has('unknown')
  const shares = same ? r.cycles.reduce((s, c) => s + c.points, 0) / 100 : null
  const reliable = !r.partial && !r.truncated
  return {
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
    shares,
    activeCost: reliable && work !== null && r.active ? work / r.active : null,
    calendarCost: work !== null && elapsed ? work / elapsed : null,
    shareCost: !r.truncated && !r.quotaPartial && work !== null && shares ? work / shares : null,
    perUSD: reliable && work !== null && r.known === r.usage && r.usd > 0 ? work / r.usd : null,
  }
}
