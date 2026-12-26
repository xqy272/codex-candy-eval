import { ref, shallowRef, onMounted, onUnmounted } from 'vue'
import type { Row, History } from './metrics'
import { reconcile, type Attempt, type Result, type RefreshResponse } from './refresh'
export type Counts = {
  requests: number
  counted: number
  comparable: number
  unknown: number
  invalid: number
  failed: number
  recovered: number
  knownInput: number
  input: number
  cached: number
}
export type Activity = {
  last: number
  succeeded: number
  hours: number[]
  issues?: Record<number, [failed: number, pending: number]>
}
export type Usage = {
  activity?: Record<string, Activity>
  total: Counts
  end: number
  unique: number
  partial: boolean
  duplicates: number
  nativeRequests: number | null
  hours: Record<string, Counts>
  groups: {
    key: string
    model: string
    account: string
    transport: string
    size: number
    counts: Counts
  }[]
  anomalyCount: number
  anomalies: {
    time: number
    key: string
    model: string
    account: string
    transport: string
    input: number
    cached: number
    recovered: boolean
  }[]
}
type Snapshot = {
  monitor?: {
    risks?: string[]
    removed?: import('./metrics').Removed
    error?: boolean
    trimmed?: boolean
  } | null
  identityWarning?: boolean
  cached?: boolean
  bindings?: string[] | null
  instance: string
  end: number
  rows: Row[]
  next: string | null
  keys: { id: string; name: string }[]
}
export class ScopeError extends Error {}
export async function post<T>(path: string, data: unknown): Promise<T> {
  const bridge = (
    window as unknown as {
      codexProxyPlugin: {
        request: (arg: unknown) => Promise<{ status: number; body: ArrayBuffer }>
      }
    }
  ).codexProxyPlugin
  if (!bridge) throw Error('请从 CPR 管理页打开')
  const res = await bridge.request({
    method: 'POST',
    path: 'api/' + path,
    contentType: 'application/json',
    body: new TextEncoder().encode(JSON.stringify(data)).buffer,
  })
  if ([401, 403, 409].includes(res.status)) throw new ScopeError()
  const value = JSON.parse(new TextDecoder().decode(res.body))
  if (res.status !== 200) throw Error(value.error || '读取失败')
  return value
}
export function usePool() {
  const rows = shallowRef<Row[]>([]),
    instance = ref(''),
    keys = ref<Snapshot['keys']>([]),
    key = ref(''),
    end = ref(0),
    bindings = ref<string[] | null>(null)
  const monitor = shallowRef<Snapshot['monitor']>()
  const interval = ref('adaptive')
  const background = ref(false)
  const syncNumber = ref(0)
  const warning = ref('')
  const status = ref(''),
    error = ref(''),
    busy = ref(false),
    failed = ref<string[]>([]),
    lastResults = shallowRef(new Map<string, Result>()),
    report = shallowRef(new Map<string, Result>()),
    usage = shallowRef<Usage>(),
    usageError = ref('')
  let revision = 0,
    deferred = false,
    loadingUsage = false
  async function loadUsage() {
    if (loadingUsage || !end.value || usage.value || document.hidden || error.value) return
    const id = revision
    loadingUsage = true
    usageError.value = ''
    try {
      const result = await post<Usage>('usage', { clientKeyId: key.value || null, end: end.value })
      if (id === revision) usage.value = result
    } catch {
      if (id === revision) usageError.value = '用量读取失败'
    } finally {
      if (id === revision) loadingUsage = false
    }
  }
  async function load(reset = false, automatic = false) {
    lastRead = Date.now()
    const id = ++revision,
      clientKeyId = key.value || null
    deferred = false
    loadingUsage = false
    background.value = !!end.value && !reset && !busy.value && !error.value
    warning.value = ''
    if (!background.value) {
      usage.value = undefined
      usageError.value = ''
    }
    error.value = ''
    status.value = '读取范围…'
    if (reset) {
      rows.value = []
      failed.value = []
      report.value = new Map()
      lastResults.value = new Map()
      bindings.value = null
      end.value = 0
    }
    const old = new Map(rows.value.map((a) => [a.id, a]))
    try {
      let after: string | null = null,
        at: number | undefined
      let snapshot: Snapshot | undefined
      const cursors = new Set<string>()
      const next = new Map<string, Row>()
      do {
        if (document.hidden) {
          deferred = true
          return
        }
        const page: Snapshot = await post<Snapshot>('snapshot', {
          clientKeyId,
          after,
          end: at,
          preferCache: id === 1 && !clientKeyId,
        })
        if (id !== revision) return
        if (snapshot && (page.end !== at || page.instance !== snapshot.instance))
          throw new ScopeError()
        if (instance.value && page.instance !== instance.value) {
          old.clear()
          if (background.value) throw new ScopeError()
        }
        if (page.identityWarning) warning.value = '未能保存历史账号名称，请稍后重新读取。'
        snapshot ??= page
        at = page.end
        for (const row of page.rows) {
          const prior = old.get(row.id)
          if ((!row.quota || (!row.quota.observed && prior?.quota?.observed)) && prior?.quota) {
            row.quota = prior.quota
            row.retained = true
          }
          next.set(row.id, row)
        }
        if (page.next && cursors.has(page.next)) throw Error('重复页')
        after = page.next
        if (after) cursors.add(after)
        status.value = '已读 ' + next.size + ' 个账号'
      } while (after)
      const results = [...next.values()]
      for (let i = 0; i < results.length; i += 8) {
        if (document.hidden) {
          deferred = true
          return
        }
        status.value = '读取历史 ' + i + ' / ' + results.length
        const batch = results.slice(i, i + 8)
        const data = await post<{ rows: { id: string; week: History; short: History }[] }>(
          'history',
          {
            clientKeyId,
            end: at,
            preferCache: !!snapshot.cached,
            ids: batch.map((r) => r.id),
          },
        )
        if (id !== revision) return
        const expected = new Set(batch.map((row) => row.id))
        for (const h of data.rows) {
          if (!expected.delete(h.id)) throw new ScopeError()
          Object.assign(next.get(h.id)!, h)
        }
        if (expected.size) throw Error('历史读取不完整')
      }
      // Commit the snapshot, histories and any active usage filter together.
      const fresh = usage.value ? await post<Usage>('usage', { clientKeyId, end: at }) : undefined
      if (id !== revision) return
      if (fresh && fresh.end !== at) throw Error('用量时间不匹配')
      if (instance.value !== snapshot.instance) {
        failed.value = []
        lastResults.value = new Map()
        report.value = new Map()
      }
      instance.value = snapshot.instance
      keys.value = snapshot.keys
      bindings.value = snapshot.bindings ?? null
      failed.value = failed.value.filter(
        (id) =>
          next.has(id) &&
          (!lastResults.value.has(id) ||
            lastResults.value.get(id)?.observed === next.get(id)?.quota?.observed),
      )
      usage.value = fresh
      usageError.value = ''
      monitor.value = snapshot.monitor
      if (snapshot.monitor?.error) warning.value = '本次运行记录未保存，历史可能不完整'
      else if (snapshot.monitor?.trimmed)
        warning.value = '运行记录已按容量裁剪，移除账号的历史需求可能不完整'
      rows.value = results
      end.value = at
      syncNumber.value++
    } catch (e) {
      if (id !== revision) return
      if (e instanceof ScopeError) {
        rows.value = []
        usage.value = undefined
        instance.value = ''
        keys.value = []
        bindings.value = null
        end.value = 0
        failed.value = []
        report.value = new Map()
        lastResults.value = new Map()
        error.value = '账号范围已变化，请重新读取。'
      } else if (background.value && automatic) {
        warning.value = '本次同步失败，仍显示上次成功的数据'
      } else {
        rows.value = rows.value.map((r) => ({ ...r, retained: true }))
        error.value = '读取未完成，保留同一范围的已有观测。请检查权限并重新读取。'
      }
    } finally {
      if (id === revision) {
        status.value = ''
        background.value = false
      }
    }
  }
  async function refresh(ids: string[]) {
    if (busy.value || status.value || !ids.length) return
    busy.value = true
    const wanted = new Set(ids)
    failed.value = failed.value.filter((id) => !wanted.has(id))
    revision++
    const clientKeyId = key.value || null
    const prior = new Map(rows.value.map((r) => [r.id, r.quota]))
    const attempts = new Map<string, Attempt>()
    const latest = new Map(lastResults.value)
    wanted.forEach((id) => latest.delete(id))
    lastResults.value = latest
    report.value = new Map()
    try {
      for (let i = 0; i < ids.length; i += 12) {
        const batch = ids.slice(i, i + 12)
        status.value = '查询额度 ' + i + ' / ' + ids.length
        let reply: RefreshResponse | undefined
        try {
          reply = await post<RefreshResponse>('refresh', { clientKeyId, accountIds: batch })
        } catch {
          // No automatic replay. The request may have reached the host.
        }
        const at = Date.now()
        for (const id of batch) {
          const status = reply?.results?.[id] ?? 'failed'
          attempts.set(id, {
            status,
            receipt: reply?.receipts?.[id],
            previous: prior.get(id) ?? null,
            at,
          })
          if (['failed', 'invalid', 'unsupported'].includes(status)) failed.value.push(id)
        }
      }
      await load()
      const snapshots = new Map(rows.value.map((row) => [row.id, row]))
      const output = new Map<string, Result>()
      for (const [id, attempt] of attempts) {
        const row = snapshots.get(id)
        if (!row) continue
        const result = reconcile(attempt, deferred ? undefined : row)
        output.set(id, result)
      }
      lastResults.value = new Map([...lastResults.value, ...output])
      report.value = output
    } finally {
      busy.value = false
    }
  }
  let lastRead = 0
  function refreshDelay() {
    if (interval.value !== 'adaptive') return Number(interval.value) * 60000
    const nearReset = rows.value.some(
      (row) =>
        row.enabled &&
        row.quota?.windows.some(
          (w) => w.reset_at_ms && w.reset_at_ms > end.value && w.reset_at_ms <= Date.now() + 60000,
        ),
    )
    return nearReset ? 60000 : 180000
  }
  function updateVisible() {
    if (
      !document.hidden &&
      !status.value &&
      !busy.value &&
      interval.value !== 'manual' &&
      !document.querySelector(
        '[aria-modal="true"],[role="combobox"][aria-expanded="true"],[role="menu"]:not([hidden])',
      ) &&
      !document.activeElement?.matches('input,textarea,[contenteditable="true"]') &&
      Date.now() - lastRead >= refreshDelay()
    )
      void load(false, true)
  }
  const timer = setInterval(updateVisible, 30000)
  function resume() {
    if (!document.hidden && deferred) void load()
    else updateVisible()
  }
  onMounted(() => {
    document.addEventListener('visibilitychange', resume)
    void load()
  })
  onUnmounted(() => {
    revision++
    clearInterval(timer)
    document.removeEventListener('visibilitychange', resume)
  })
  return {
    rows,
    monitor,
    syncNumber,
    background,
    warning,
    interval,
    instance,
    keys,
    key,
    end,
    bindings,
    status,
    error,
    busy,
    failed,
    lastResults,
    report,
    usage,
    usageError,
    load,
    loadUsage,
    refresh,
  }
}
