import type { LifeReport } from './lifespan'
import { ref } from 'vue'
import { post } from './data'
import type { Report } from './economics'
// Share only read-only aggregates within a single CPR snapshot. Writes never enter the cache.
const pending = new Map<string, Promise<unknown>>()
let generation = 0
export const recomputation = ref(0)
export const activeReports = ref(0)
export function recompute() {
  clearReports()
  recomputation.value++
}
export function clearReports(keepDelivery = false) {
  if (!keepDelivery) {
    deliveries.clear()
    deliveryReads.clear()
    deliveryGeneration++
  }
  generation++
  pending.clear()
}
export function readReport<T>(
  route: 'economics' | 'trends',
  body: Record<string, unknown>,
  end: number,
  force = false,
): Promise<T> {
  const key = JSON.stringify([generation, route, end, body])
  const existing = pending.get(key)
  if (existing && !force) return existing as Promise<T>
  activeReports.value++
  const result = post<T>(route, body).finally(() => {
    activeReports.value--
  })
  pending.set(key, result)
  if (pending.size > 32) pending.delete(pending.keys().next().value!)
  result.catch(() => {
    if (pending.get(key) === result) pending.delete(key)
  })
  return result
}
export function costs(
  ids: string[],
  key: string,
  end: number,
  days = 1,
  estimate = true,
  window = 'summary',
  force = false,
  current = false,
) {
  return readReport<Report>(
    'economics',
    { ids, clientKeyId: key || null, days, estimate, window, end, current },
    end,
    force,
  )
}

type Delivery = { report: LifeReport; at: number; offset: number }
const deliveries = new Map<string, Delivery>()
const deliveryReads = new Map<string, Promise<LifeReport[]>>()
let deliveryGeneration = 0
export function previousDelivery(id: string, offset: number) {
  const item = deliveries.get(id)
  return item?.offset === offset ? item : undefined
}
export function updateDelivery(id: string, offset: number, report?: LifeReport) {
  deliveries.delete(id)
  if (report) {
    deliveries.set(id, { report, offset, at: Date.now() })
    if (deliveries.size > 1000) deliveries.delete(deliveries.keys().next().value!)
  }
}
export function readDelivery(ids: string[], offset: number) {
  const key = JSON.stringify([ids, offset])
  const existing = deliveryReads.get(key)
  if (existing) return existing
  const gen = deliveryGeneration
  activeReports.value++
  const body = ids.length === 1 ? { id: ids[0], offset } : { ids, offset }
  const result = post<LifeReport | { rows: LifeReport[] }>('lifespan', body)
    .then((response) => {
      const rows = 'rows' in response ? response.rows : [response]
      const expected = new Set(ids)
      for (const r of rows) if (!expected.delete(r.id) || !Array.isArray(r.cycles)) throw Error()
      if (expected.size || gen !== deliveryGeneration) throw Error()
      for (const r of rows) updateDelivery(r.id, offset, r)
      return rows
    })
    .finally(() => {
      activeReports.value--
      if (deliveryReads.get(key) === result) deliveryReads.delete(key)
    })
  deliveryReads.set(key, result)
  return result
}
