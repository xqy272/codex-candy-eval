import { dayMs, newPurchase, gross, refunds, lifeStats, type LifeReport } from './lifespan'
import { byGroup } from './economics'

export function purchaseGroups(rows: LifeReport[]) {
  const known = new Map(rows.map((r) => [r.id, r]))
  function original(r: LifeReport) {
    const seen = new Set<string>()
    while (r.purchase?.replaces && !seen.has(r.id)) {
      seen.add(r.id)
      const original = known.get(r.purchase.replaces)
      if (!original) break
      r = original
    }
    return r
  }
  return [
    ...byGroup(
      rows.filter((r) => r.purchase || r.closure),
      (r) => original(r).id,
    ),
  ].map(([id, items]) => {
    const root = known.get(id)!
    return { id, root, items, stats: purchaseTotals(items) }
  })
}
export function purchaseTotals(rows: LifeReport[]) {
  let unknownPrice = 0,
    undated = 0,
    input = 0,
    output = 0,
    tokenRecords = 0,
    usage = 0,
    missingUsage = 0,
    paid = 0,
    returned = 0,
    loss = 0,
    replacements = 0,
    ended = 0,
    banned = 0,
    extra = 0,
    missing = 0,
    points = 0,
    value = 0,
    unpriced = 0,
    active = 0
  const periods = [0, 0, 0],
    plans = new Set<string>()
  for (const r of rows) {
    const p = r.purchase
    if (!p && !r.closure) continue
    if (p) {
      paid += gross(p)
      returned += refunds(p)
      loss += r.loss ?? 0
      if (p.replaces) replacements++
    } else {
      if (r.defaults?.[0]) paid += r.defaults[0]
      else unknownPrice++
      undated++
    }
    if (p?.last != null || r.closure) ended++
    if ((p?.reason ?? r.closure?.reason) === 'banned') banned++
    const stats = lifeStats(r)
    extra += Math.max(0, (p?.last != null ? stats.days : stats.extraActive) ?? 0)
    periods.forEach((_, i) => (periods[i] += r.periods?.[i] ?? 0))
    if (r.partial || r.truncated || r.archiveError) missingUsage++
    else {
      active += r.active
      input += r.input
      output += r.output
      tokenRecords += r.tokens
      usage += r.usage
      value += r.reference ?? 0
      unpriced += r.usage - (r.priced ?? 0)
    }
    if (r.quotaPartial || r.truncated || r.archiveError || !r.cycles.length) {
      missing++
      continue
    }
    for (const c of r.cycles) {
      plans.add(c.plan)
      points += c.points
    }
  }
  const net = paid - returned
  const comparable =
    !missing && plans.size === 1 && !plans.has('') && !plans.has('unknown') && points > 0
  return {
    unknownPrice,
    undated,
    input,
    output,
    usage,
    tokenRecords,
    missingUsage,
    paid,
    returned,
    net,
    loss,
    ended,
    banned,
    extra,
    periods,
    replacements,
    missing,
    active,
    shares: comparable ? points / 100 : null,
    unit: comparable && !unknownPrice ? (net * 100) / points : null,
    million:
      !unknownPrice && !missingUsage && usage === tokenRecords && input + output > 0
        ? (net * 1e6) / (input + output)
        : null,
    hundred: !unknownPrice && !missingUsage && !unpriced && value > 0 ? (net * 100) / value : null,
  }
}

// Only cluster events with overlapping observation intervals and the same plan.
// An isolated schedule correction is never treated as a free or paid refill.
export function resetGroups(rows: LifeReport[]) {
  const events = rows
    .flatMap((r) => (r.resets ?? []).map((e) => ({ ...e, id: r.id })))
    .sort((a, b) => a.at - b.at)
  const groups: { plan: string; at: number; events: typeof events; restored: number }[] = []
  for (const e of events) {
    const group = groups.find(
      (g) =>
        g.plan === e.plan &&
        e.restored != null &&
        g.events[0].restored != null &&
        (e.at - g.at <= 30 * 60000 ||
          (e.at - g.at <= 24 * 3600000 &&
            e.next > e.at &&
            g.events.every((x) => Math.abs(x.next - e.next) <= 120000))) &&
        e.from < g.at &&
        !g.events.some((x) => x.id === e.id),
    )
    if (group) {
      group.events.push(e)
      group.restored += e.restored ?? 0
    } else groups.push({ at: e.at, plan: e.plan, events: [e], restored: e.restored ?? 0 })
  }
  return groups.reverse()
}
export function survival(rows: LifeReport[], days: number) {
  let eligible = 0,
    reached = 0
  for (const r of rows) {
    const p = r.purchase
    if (!p || p.replaces || r.today - p.start + 1 < days) continue
    const observed =
      p.last ?? (r.last == null ? null : Math.floor((r.last + r.offset * 60000) / 86400000))
    if (observed === null || (p.last == null && observed - p.start + 1 < days)) continue
    eligible++
    if (observed - p.start + 1 >= days) reached++
  }
  return { days, reached, eligible }
}

function split(
  schedule: NonNullable<LifeReport['schedule']>,
  start: number,
  end: number,
): [number, number] {
  let regular = 0,
    adjustment = 0
  for (const [a, b, daily] of schedule.terms) {
    regular += (daily * Math.max(0, Math.min(b, end, schedule.end) - Math.max(a, start))) / dayMs
  }
  for (const [at, value] of schedule.events) if (start <= at && at < end) adjustment += value
  return [regular, adjustment]
}

export function dailyCosts(rows: LifeReport[], localOffset?: number) {
  const cutoff = rows.find((r) => r.asOf)?.asOf
  if (!cutoff) return []
  return Array.from({ length: 30 }, (_, i) => {
    const today =
      localOffset == null
        ? cutoff - dayMs
        : Math.floor((cutoff + localOffset * 60000) / dayMs) * dayMs - localOffset * 60000
    const start = today - i * dayMs
    const end = Math.min(cutoff, start + dayMs)
    let base = 0,
      adjustment = 0,
      covered = 0
    for (const r of rows) {
      const pair = r.schedule
        ? split(r.schedule, start, end)
        : localOffset == null && r.asOf === cutoff
          ? r.daily?.[29 - i]
          : undefined
      if (!pair) continue
      base += pair[0]
      adjustment += pair[1]
      if (
        r.purchase &&
        (r.purchase.start - r.offset / 1440) * 86400000 < end &&
        (r.purchase.last === null || (r.purchase.last + 1 - r.offset / 1440) * 86400000 > start)
      )
        covered++
    }
    return { start, end, base, adjustment, covered, total: base + adjustment }
  })
}

// This projection never enters the write API. A later explicit receipt replaces it.
export function projectedPurchase(r: LifeReport, asOf: number): LifeReport {
  if (r.schedule && (r.purchase || lifeStats(r).work !== null)) {
    const schedule = r.schedule
    const periods = [1, 7, 30].map((n) => {
      const [base, adjustment] = split(schedule, asOf - n * dayMs, asOf)
      return base + adjustment
    })
    return {
      ...r,
      purchase: r.purchase ?? newPurchase(r),
      estimated: !r.purchase,
      periods,
      asOf,
      loss: schedule.loss,
    }
  }
  if (r.purchase || lifeStats(r).work === null || r.first == null) return r
  const purchase = newPurchase(r)
  if (purchase.last != null && purchase.start > purchase.last) return r
  const start = purchase.start * dayMs - r.offset * 60000
  const days = purchase.days || 30
  const paidEnd = start + days * dayMs
  const stop = Math.min(
    paidEnd,
    purchase.last == null ? Infinity : (purchase.last + 1) * dayMs - r.offset * 60000,
  )
  const loss = (Math.max(0, paidEnd - stop) * purchase.price) / (days * dayMs)
  const adjustment = (a: number, b: number) => (a <= stop - dayMs && stop - dayMs < b ? loss : 0)
  const amount = (a: number, b: number) =>
    (Math.max(0, Math.min(stop, b) - Math.max(start, a)) * purchase.price) / (days * dayMs)
  return {
    ...r,
    estimated: true,
    schedule: {
      start,
      end: stop,
      terms: [[start, paidEnd, purchase.price / days]],
      events: loss ? [[stop - dayMs, loss]] : [],
      loss,
    },
    purchase,
    asOf,
    loss,
    periods: [1, 7, 30].map(
      (n) => amount(asOf - n * dayMs, asOf) + adjustment(asOf - n * dayMs, asOf),
    ),
    daily: Array.from({ length: 30 }, (_, i) => [
      amount(asOf - (30 - i) * dayMs, asOf - (29 - i) * dayMs),
      adjustment(asOf - (30 - i) * dayMs, asOf - (29 - i) * dayMs),
    ]),
  }
}
