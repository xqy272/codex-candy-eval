import { inspect, label, windows, type Account, type Row } from './metrics'

export type Receipt = { before: number | null; observed: number | null }
export type RefreshResponse = { results: Record<string, string>; receipts: Record<string, Receipt> }
export type Attempt = { status: string; previous: Row['quota']; receipt?: Receipt; at: number }
export type Outcome = '更新成功' | '额度未变' | '无新观测' | '查询失败' | '待核对'
export type Result = {
  outcome: Outcome
  reason: string
  at: number
  before: number | null
  observed: number | null
}

function readings(q: Row['quota']) {
  if (!q?.windows.length || q.windows.some((w) => w.used_percent === null)) return null
  return JSON.stringify([
    q.limited,
    q.windows.map((w) => [w.key, w.used_percent, w.limit_reached]).sort(),
  ])
}

// A receipt describes the refresh RPC. Verify the snapshot that is actually displayed as well.
export function reconcile(attempt: Attempt, row: Row | undefined): Result {
  const { status, previous, receipt, at } = attempt
  const before = receipt?.before ?? previous?.observed ?? null
  const observed = row?.quota?.observed ?? null
  const answer = (outcome: Outcome, reason: string) => ({ outcome, reason, before, observed, at })
  if (status === 'unsupported') return answer('查询失败', 'CPR 不支持此账号的额度查询')
  if (status === 'invalid') return answer('查询失败', 'CPR 返回的观测时间异常')
  if (status === 'failed') return answer('查询失败', 'CPR 查询失败，未确认新额度')
  if (status === 'unobserved') return answer('无新观测', '本次查询没有返回观测时间')
  if (status === 'unchanged') return answer('无新观测', 'CPR 返回的是先前的观测')
  if (status !== 'updated' || !receipt?.observed || !row || row.retained || !observed)
    return answer('待核对', '未能核对查询回执和当前快照，请重新读取 CPR')
  if (
    observed <= Math.max(previous?.observed ?? 0, before ?? 0) ||
    receipt.observed <= (before ?? 0)
  )
    return answer('无新观测', '查询后快照时间没有前进')
  if (observed < receipt.observed) return answer('待核对', '当前快照早于查询回执，请重新读取 CPR')
  const account = inspect(row, Math.max(at, observed))
  const missing = windows.filter(
    (k) => account[k].applies !== false && account[k].reason && account[k].reason !== '未启动',
  )
  if (missing.length)
    return answer(
      '无新观测',
      '快照已更新，但' + missing.map((k) => label[k] + ' ' + account[k].reason).join('、'),
    )
  const current = readings(row.quota)
  if (current && current === readings(previous))
    return answer('额度未变', '已取得新快照，额度读数与查询前相同')
  return answer('更新成功', '已核对新的 CPR 额度快照')
}

export const quietMs = 10 * 60000
export function deferredCheck(a: Account, last: Result | undefined, now: number) {
  if (
    !last ||
    now - last.at >= quietMs ||
    now < last.at ||
    last.observed !== (a.row.quota?.observed ?? null)
  )
    return false
  if (windows.some((k) => a[k].reset && a[k].reset! > last.at && a[k].reset! <= now)) return false
  return last.outcome === '无新观测' || last.outcome === '待核对' || last.outcome === '查询失败'
}

export function needsCheck(a: Account) {
  return (
    !a.row.quota?.observed ||
    windows.some((k) => {
      const w = a[k]
      return !!w.deduction && ((w.left ?? 100) <= 10 || (w.deduction.error ?? 0) >= 10)
    }) ||
    windows.some((k) =>
      [
        '消耗样本不足',
        '消耗待确认',
        '未知',
        '重置未知',
        '观测过期',
        '未观测',
        '重置待确认',
        '读取失败',
        '读取失败 · 旧值',
        '读数未知',
      ].includes(a[k].reason),
    )
  )
}
