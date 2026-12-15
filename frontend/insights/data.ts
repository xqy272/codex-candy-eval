import { ref, shallowRef, onMounted, onUnmounted } from 'vue'
import type { Row, History } from './metrics'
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
export type Activity = { last: number; succeeded: number; hours: number[] }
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
  bindings?: string[] | null
  instance: string
  end: number
  rows: Row[]
  next: string | null
  keys: { id: string; name: string }[]
}
class ScopeError extends Error {}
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
  const value = JSON.parse(new TextDecoder().decode(res.body))
  if (res.status === 409) throw new ScopeError()
  if (res.status !== 200) throw Error(value.error || '读取失败')
  return value
}
export function usePool() {
  const rows = shallowRef<Row[]>([]),
    keys = ref<Snapshot['keys']>([]),
    key = ref(''),
    end = ref(0),
    bindings = ref<string[] | null>(null)
  const status = ref(''),
    error = ref(''),
    busy = ref(false),
    failed = ref<string[]>([]),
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
  async function load(reset = false) {
    lastRead = Date.now()
    const id = ++revision,
      clientKeyId = key.value || null
    deferred = false
    loadingUsage = false
    usage.value = undefined
    usageError.value = ''
    error.value = ''
    status.value = '读取范围…'
    if (reset) {
      rows.value = []
      failed.value = []
      bindings.value = null
      end.value = 0
    }
    const old = new Map(rows.value.map((a) => [a.id, a]))
    try {
      let after: string | null = null,
        at: number | undefined
      const cursors = new Set<string>()
      const next = new Map<string, Row>()
      do {
        if (document.hidden) {
          deferred = true
          return
        }
        const page: Snapshot = await post<Snapshot>('snapshot', { clientKeyId, after, end: at })
        if (id !== revision) return
        at = page.end
        keys.value = page.keys
        if (!after) bindings.value = page.bindings ?? null
        for (const row of page.rows) {
          const prior = old.get(row.id)
          if (
            (!row.quota || (failed.value.includes(row.id) && !row.quota.observed)) &&
            prior?.quota
          ) {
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
      end.value = at
      const results = [...next.values()]
      rows.value = results.slice()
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
            ids: batch.map((r) => r.id),
          },
        )
        if (id !== revision) return
        for (const h of data.rows) Object.assign(next.get(h.id)!, h)
        rows.value = results.slice()
      }
    } catch (e) {
      if (id !== revision) return
      if (e instanceof ScopeError) {
        rows.value = []
        bindings.value = null
        end.value = 0
        failed.value = []
        error.value = '账号范围已变化，请重新读取。'
      } else {
        rows.value = rows.value.map((r) => ({ ...r, retained: true }))
        error.value = '读取未完成，保留同一范围的已有观测。请检查权限并重新读取。'
      }
    } finally {
      if (id === revision) status.value = ''
    }
  }
  async function refresh(ids: string[]) {
    if (busy.value || !ids.length) return
    busy.value = true
    failed.value = failed.value.filter((id) => !ids.includes(id))
    revision++
    const clientKeyId = key.value || null
    try {
      for (let i = 0; i < ids.length; i += 12) {
        const batch = ids.slice(i, i + 12)
        status.value = '查询额度 ' + i + ' / ' + ids.length
        try {
          const { results } = await post<{ results: Record<string, string> }>('refresh', {
            clientKeyId,
            accountIds: batch,
          })
          failed.value.push(...batch.filter((id) => results[id] !== 'updated'))
        } catch {
          failed.value.push(...batch)
        }
      }
    } finally {
      busy.value = false
      await load()
    }
  }
  let lastRead = 0
  function updateVisible() {
    if (
      !document.hidden &&
      !status.value &&
      !busy.value &&
      !document.querySelector('dialog[open]') &&
      Date.now() - lastRead >= 180000
    )
      void load()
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
    keys,
    key,
    end,
    bindings,
    status,
    error,
    busy,
    failed,
    usage,
    usageError,
    load,
    loadUsage,
    refresh,
  }
}
