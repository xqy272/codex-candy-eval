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
export function clearReports() {
  generation++
  pending.clear()
}
export function readReport<T>(
  route: 'economics' | 'trends' | 'lifespan',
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
