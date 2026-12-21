<script setup lang="ts">
import { amount } from './economics'
import { computed } from 'vue'
import { num, time, type Account, type Period } from './metrics'
import type { Limit } from './limits'
const props = defineProps<{
  account: Account
  period: Period
  limit?: Limit
  end: number
  mobile?: boolean
  moneyOnly?: boolean
}>()
const w = computed(() => props.account[props.period])
const info = computed(() => (w.value.applies === false ? undefined : props.limit?.[props.period]))
const usd = (value: number | null) =>
  value == null ? '—' : amount(value, '$', Number.isInteger(value) ? 0 : 2)
const windowName = computed(() => (props.period === 'short' ? '5 小时' : '7 天'))
const percent = computed(() => {
  const left = w.value.left ?? w.value.previous
  if (left === null) return '—'
  const n = Number(left.toFixed(1))
  return (
    (w.value.left === null ? '旧 ' : w.value.reference ? '≈' : '') +
    (n === 0 && left > 0 ? '<0.1' : n === 100 && left < 100 ? '>99.9' : n) +
    '%'
  )
})
const usable = computed(() =>
  props.period === 'short' && props.limit?.effective != null
    ? Math.min(w.value.left ?? 0, props.limit.effective * 100)
    : w.value.left,
)
const countdown = computed(() => {
  const m = Math.ceil(((w.value.reset ?? 0) - props.end) / 60000)
  return m <= 0
    ? ''
    : m >= 1440
      ? Math.floor(m / 1440) + '天' + (m % 1440 >= 60 ? Math.floor((m % 1440) / 60) + '时' : '')
      : m >= 60
        ? Math.floor(m / 60) + '时' + (m % 60 ? (m % 60) + '分' : '')
        : m + '分'
})
</script>
<template>
  <div
    v-if="!moneyOnly"
    class="window-balance"
    :data-period="period"
    :class="{
      'window-urgent': w.limited || (w.left != null && w.left <= 10),
      'window-faded': w.left == null,
    }"
    :aria-label="windowName + '剩余 ' + percent"
    :title="
      windowName +
      ' · ' +
      (w.reason || w.basis || '剩余') +
      ' ' +
      (w.left == null ? '' : num(w.left) + '%')
    "
  >
    <b :title="w.basis">{{ percent }}</b>
    <div v-if="w.left !== null" class="limit-bar" :class="{ low: (usable ?? 0) <= 10 }">
      <i :style="{ width: usable + '%' }"></i>
      <i
        v-if="usable != null && usable < w.left"
        class="restricted"
        :style="{ width: w.left - usable + '%' }"
      ></i>
    </div>
    <div v-else class="limit-bar unknown" aria-hidden="true"></div>
    <small :title="w.reset ? '预计重置 ' + time(w.reset) : w.reason">{{
      w.left === null ? w.age : countdown || '—'
    }}</small>
  </div>
  <span
    v-if="moneyOnly || mobile"
    class="window-money"
    :data-period="period"
    :aria-label="windowName + '已用 / 预计满额'"
    :title="
      windowName +
      ' · ' +
      (info
        ? info.source +
          ' · ' +
          (info.missing ? '部分计价' : '已计价') +
          ' ' +
          amount(info.used) +
          ' / 预计满额 ' +
          amount(info.full)
        : w.applies === false
          ? '无此窗口'
          : '暂无窗口估值')
    "
  >
    <template v-if="info">
      <b><sup v-if="info.missing" aria-label="部分计价">*</sup>{{ usd(info.used) }}</b
      ><span class="divider">/</span
      ><span>{{ info.full === null ? '—' : '≈' + usd(info.full) }}</span>
    </template>
    <template v-else>—</template>
  </span>
</template>
<style scoped>
.window-balance[data-period] {
  grid-template-columns: 54px minmax(26px, 88px) minmax(59px, auto);
  grid-template-rows: 18px;
  gap: 5px;
  align-items: center;
  white-space: nowrap;
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
.window-balance b {
  text-align: right;
  font-weight: 580;
}
.window-balance small {
  text-align: right;
}
.window-urgent b {
  color: var(--signal);
}
.window-faded b {
  color: var(--muted);
}
.window-money {
  display: flex;
  gap: 4px;
  align-items: center;
  white-space: nowrap;
  color: var(--muted);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
.window-money b {
  font-weight: 550;
  color: var(--fg);
}
.window-money sup {
  color: var(--signal);
  font-weight: 700;
  font-size: 11px;
  top: -0.2em;
}
.divider {
  opacity: 0.6;
}
@media (max-width: 1150px) {
  .window-money {
    font-size: 11px;
    gap: 2px;
  }
  .window-balance[data-period] {
    grid-template-columns: 48px minmax(22px, 76px) 60px;
    font-size: 11px;
  }
}
</style>
