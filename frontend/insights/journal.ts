import { ref, shallowRef } from 'vue'
import { post } from './data'
import type { Amounts, Performance } from './economics'
export type Daily = Amounts & {
  version: number | null
  cost: number | null
  traffic: Performance
  members: number
  estimated: boolean
}
type Response = {
  version: number | null
  today: number
  updated: number
  bytes: number
  data: { enabled: boolean; through: number | null; days: Record<string, Daily> }
}
export const journal = shallowRef<Response>()
export const syncing = ref(false),
  message = ref(''),
  journalError = ref(false)
export async function updateJournal(
  action: 'read' | 'sync' | 'enable' | 'pause' | 'clear' | 'rebuild',
  days?: number,
) {
  if (syncing.value) return
  syncing.value = true
  message.value = ''
  journalError.value = false
  try {
    const result = await post<Response>('journal', {
      action,
      days,
      version: journal.value?.version ?? null,
    })
    if (!result.data?.days) throw Error()
    journal.value = result
    if (action === 'rebuild' || action === 'enable')
      message.value = '已更新 ' + result.updated + ' 天，有效记录较少的日期保留原值。'
    if (action === 'clear') message.value = '已清空每日汇总并暂停自动补算。'
  } catch {
    journalError.value = true
    message.value = '操作未确认。请重新读取，检查是否存在版本冲突或扫描不完整。'
  } finally {
    syncing.value = false
  }
}
