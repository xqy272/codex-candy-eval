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
}>()
const w = computed(() => props.account[props.period])
const info = computed(() => (w.value.applies === false ? undefined : props.limit?.[props.period]))
const usd = (value: number | null) =>
  value == null ? '—' : amount(value, '$', Number.isInteger(value) ? 0 : 2)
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
    class="window-balance"
    :data-period="period"
    :class="{
      'window-faded': w.left === null,
      'window-urgent': w.limited || (w.left !== null && w.left <= 10),
    }"
  >
    <span class="period" v-if="!mobile">{{ period === 'short' ? '5H' : '7D' }}</span>
    <div class="window-head">
      <span :title="w.reason || w.basis"
        ><template v-if="mobile">{{ period === 'short' ? '5H 剩余 ' : '周剩余 ' }}</template>
        <b v-if="w.left !== null" :title="w.basis"
          >{{ w.reference ? '约 ' : '' }}{{ num(w.left) }}%</b
        >
        <b v-else-if="w.previous !== null">{{ mobile ? '上次 ' : '旧 ' }}{{ num(w.previous) }}%</b>
        <small v-else>{{ w.reason }}</small>
      </span>
      <small :title="w.left !== null ? '预计重置 ' + time(w.reset) : w.reason">
        {{ w.left === null ? w.age : countdown ? countdown + '后' : '重置未知' }}
      </small>
    </div>
    <div v-if="w.left !== null" class="limit-bar" :class="{ low: (usable ?? 0) <= 10 }">
      <i :style="{ width: usable + '%' }"></i>
      <i
        v-if="usable != null && usable < w.left"
        class="restricted"
        :style="{ width: w.left - usable + '%' }"
      ></i>
    </div>
    <div v-else class="limit-bar unknown" aria-hidden="true"></div>
    <span
      class="window-money"
      :title="
        info
          ? info.source + ' · ' + (info.missing ? '仅部分计价' : '本窗已用') + ' / 预计满额'
          : w.applies === false
            ? '无此窗口'
            : '暂无窗口估值'
      "
    >
      <template v-if="info">
        <b>{{ info.missing ? '部分 ' : '' }}{{ usd(info.used) }}</b
        ><span class="divider">/</span
        ><span>{{ info.full === null ? '—' : '≈' + usd(info.full) }}</span>
      </template>
      <template v-else>—</template>
    </span>
  </div>
</template>

<style scoped>
.period {
  font-weight: 600;
  color: var(--muted);
  font-size: 11px;
}
.window-balance:has(.period) {
  grid-template-columns: 21px 54px minmax(36px, 1fr) 75px minmax(123px, auto);
  grid-template-rows: auto;
  gap: 5px;
  align-items: center;
}
.window-balance:has(.period) .window-head {
  display: contents;
}
.window-balance:has(.period) .window-head > small {
  grid-column: 4;
  grid-row: 1;
  text-align: right;
  white-space: nowrap;
}
.window-balance:has(.period) .limit-bar {
  grid-column: 3;
  grid-row: 1;
}
.window-balance:has(.period) .window-head > span {
  min-width: 0;
  text-align: right;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
@media (max-width: 1100px) {
  .window-balance:has(.period) {
    grid-template-columns: 18px 51px minmax(22px, 1fr) 64px minmax(112px, auto);
    gap: 3px;
  }
}
.window-money {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 4px;
  font-size: 12px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
.window-money b {
  color: var(--fg);
  font-weight: 600;
}
.window-money .divider {
  opacity: 0.55;
}
.window-balance:has(.period) .window-money {
  grid-row: 1;
  grid-column: 5;
}
.window-balance:not(:has(.period)) .window-money {
  justify-content: start;
}
@media (max-width: 1100px) {
  .window-money {
    gap: 3px;
    font-size: 11px;
  }
}
</style>
