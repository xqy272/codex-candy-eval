import type { LifeReport } from './lifespan'
import { ref, watch, nextTick, onUnmounted, type Ref } from 'vue'
import { post } from './data'
import type { Report } from './economics'
// Share only read-only aggregates within a single CPR snapshot. Writes never enter the cache.
export const purchaseRevision = ref(0)
export const lastReport = ref(0)
const pending = new Map<string, Promise<unknown>>()
let generation = 0
export const recomputation = ref(0)
export const activeReports = ref(0)
export function recompute() {
  clearReports()
  recomputation.value++
}
export function clearReports() {
  archive = undefined
  deliveries.clear()
  deliveryReads.clear()
  deliveryGeneration++
  invalidateReports()
}
function invalidateReports() {
  generation++
  pending.clear()
  lastReport.value = 0
}
function validReport(route: string, body: Record<string, unknown>, d: Record<string, unknown>) {
  if (!d) return false
  if (route === 'research')
    return (
      d.partial ||
      (Array.isArray(d.rows) &&
        Array.isArray(d.groups) &&
        Array.isArray(d.cycles) &&
        d.window === body.window &&
        d.days === body.days &&
        d.end === body.end)
    )
  if (route === 'trends') return !!d.lines
  if (body.window === 'capacity') return !!d.balances && !d.partial
  return Array.isArray(d.groups) && Array.isArray(d.samples) && !!d.plans
}
export function readReport<T>(
  route: 'economics' | 'trends' | 'research',
  body: Record<string, unknown>,
  end: number,
  force = false,
  silent = false,
): Promise<T> {
  const key = JSON.stringify([generation, route, end, body])
  const existing = pending.get(key)
  if (existing && !force) return existing as Promise<T>
  const gen = generation
  if (!silent) activeReports.value++
  const result = post<T>(
    route,
    route === 'economics' && !force && !recomputation.value && !purchaseRevision.value
      ? { ...body, preferCache: true }
      : body,
  )
    .then((data) => {
      const d = data as Record<string, unknown>
      if (!validReport(route, body, d)) throw Error()
      if (gen === generation && pending.get(key) === result) lastReport.value = Date.now()
      return data
    })
    .finally(() => {
      if (!silent) activeReports.value--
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
  days: number | '5h' = 1,
  estimate = true,
  window = 'summary',
  force = false,
  current = false,
  silent = false,
) {
  return readReport<Report>(
    'economics',
    {
      ids,
      clientKeyId: key || null,
      ...(days === '5h' ? { days: 1, hours: 5 } : { days }),
      estimate,
      offset: -new Date().getTimezoneOffset(),
      window,
      end,
      current,
    },
    end,
    force,
    silent,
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
  if (!report) {
    archive = undefined
    invalidateReports()
    purchaseRevision.value++
    deliveryGeneration++
    deliveryReads.clear()
  }
  deliveries.delete(id)
  if (report) {
    deliveries.set(id, { report, offset, at: Date.now() })
    if (deliveries.size > 1000) deliveries.delete(deliveries.keys().next().value!)
  }
}
let archive: { key: string; at: number; rows: LifeReport[] } | undefined
export async function historyRows(exclude: string[], offset: number) {
  const key = JSON.stringify([exclude, offset])
  if (
    archive?.key === key &&
    Date.now() - archive.at < 600000 &&
    Date.now() >= archive.at &&
    archive.rows.every((r) => Math.floor((Date.now() + r.offset * 60000) / 86400000) === r.today)
  )
    return archive.rows
  const gen = deliveryGeneration
  const { rows } = await post<{ rows: LifeReport[] }>('purchases', { offset, exclude })
  if (!Array.isArray(rows) || gen !== deliveryGeneration) throw Error()
  const live = new Set(exclude)
  const result = rows.filter((r) => !live.has(r.id))
  archive = { key, at: Date.now(), rows: result }
  return result
}
export function patchHistory(row: LifeReport) {
  if (archive) archive.rows = [row, ...archive.rows.filter((r) => r.id !== row.id)]
}
export function readDelivery(ids: string[], offset: number, summary = true, force = false) {
  if (!force) {
    const cached = ids.map((id) => previousDelivery(id, offset))
    const now = Date.now()
    if (
      cached.every(
        (r) =>
          r &&
          (summary || !r.report.quotaDeferred) &&
          now >= r.at &&
          now - r.at < 600000 &&
          Math.floor((now + r.report.offset * 60000) / 86400000) === r.report.today,
      )
    )
      return Promise.resolve(cached.map((r) => r!.report))
  }
  const key = JSON.stringify([ids, offset, summary])
  const existing = deliveryReads.get(key)
  if (existing) return existing
  const gen = deliveryGeneration
  activeReports.value++
  const body = ids.length === 1 ? { id: ids[0], offset, summary } : { ids, offset, summary }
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

// Precompute only default, read-only views for the current snapshot. Serial
// requests keep the management bridge available for interactive work.
export function useBackgroundReports(
  ids: Ref<string[]>,
  end: Ref<number>,
  key: Ref<string>,
  scope: Ref<string>,
  loadUsage: () => Promise<void>,
  blocked: Ref<boolean>,
) {
  const cadence = ref('off'),
    preparing = ref(false),
    preparationError = ref(''),
    preparedAt = ref(0)
  let ticket = 0,
    timer = 0,
    due = 0
  const eligible = () =>
    !blocked.value && !!end.value && ids.value.length > 0 && ids.value.length <= 1000
  const interacting = () =>
    document.hidden ||
    document.querySelector('[aria-modal="true"],[role="combobox"][aria-expanded="true"]') ||
    document.activeElement?.matches('input,textarea,[contenteditable="true"]')
  function schedule(delay: number) {
    clearTimeout(timer)
    if (cadence.value !== 'off' && eligible())
      timer = window.setTimeout(() => void prepare(), delay)
  }
  async function prepare(manual = false) {
    if (!eligible() || (!manual && cadence.value === 'off')) return
    if (!manual && interacting()) {
      schedule(5000)
      return
    }
    const at = end.value,
      list = ids.value,
      client = key.value
    if (!manual && Date.now() - at > 3600000) {
      preparationError.value = '快照超过 1 小时，请重新读取。'
      return
    }
    const fixed = !['auto', 'off'].includes(cadence.value)
    clearTimeout(timer)
    const t = ++ticket
    preparing.value = true
    preparationError.value = ''
    try {
      if (!manual && fixed && due && Date.now() >= due) {
        due = 0
        invalidateReports()
        recomputation.value++
        await nextTick()
      }
      const gen = generation
      const jobs: (() => Promise<unknown>)[] = [
        () => costs(list, client, at, 1, true, 'summary', false, false, true),
        () =>
          readReport(
            'trends',
            {
              ids: list,
              clientKeyId: client || null,
              window: client ? 'traffic' : 'week',
              days: 7,
              end: at,
              model: null,
            },
            at,
            false,
            true,
          ),
      ]
      if (!manual) jobs.push(loadUsage)
      if (!client)
        jobs.push(
          () =>
            readReport(
              'economics',
              { ids: list, days: 7, window: 'capacity', end: at, estimate: true },
              at,
              false,
              true,
            ),
          () => costs(list, '', at, 1, true, 'week', false, false, true),
          () =>
            readReport(
              'research',
              { ids: list, end: at, days: 14, window: 'week' },
              at,
              false,
              true,
            ),
        )
      for (const run of jobs) {
        if (t !== ticket || gen !== generation) return
        if (!manual && interacting()) {
          schedule(5000)
          return
        }
        try {
          await run()
        } catch {
          if (t === ticket && gen === generation)
            preparationError.value = '部分报表未完成，打开时会重试。'
        }
      }
      if (t !== ticket || gen !== generation) return
      if (!preparationError.value) preparedAt.value = Date.now()
      if (fixed) {
        const delay = Number(cadence.value) * 60000
        due = Date.now() + delay
        schedule(delay)
      }
    } finally {
      if (t === ticket && fixed && !due && cadence.value !== 'off') schedule(5000)
      if (t === ticket) preparing.value = false
    }
  }
  function stop() {
    ticket++
    clearTimeout(timer)
    preparing.value = false
  }
  watch(
    [() => JSON.stringify(ids.value), scope, key, cadence, end, blocked, purchaseRevision],
    (values, prev) => {
      stop()
      if (values.slice(0, 4).some((v, i) => v !== prev?.[i]) || values[6] !== prev?.[6]) due = 0
      preparedAt.value = 0
      preparationError.value = ''
      schedule(due ? Math.max(500, due - Date.now()) : 4500)
    },
    { immediate: true },
  )
  onUnmounted(stop)
  return { cadence, preparing, preparationError, preparedAt, prepare }
}
