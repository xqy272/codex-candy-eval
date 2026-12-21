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
  absolute?: boolean
}>()
const w = computed(() => props.account[props.period])
const info = computed(() => (w.value.applies === false ? undefined : props.limit?.[props.period]))
function usd(n: number | null) {
  if (n == null) return '—'
  if (n >= 1000)
    return new Intl.NumberFormat('en-US', { notation: 'compact', maximumFractionDigits: 1 }).format(
      n,
    )
  return n.toFixed(2)
}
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
  if (w.value.applies === false) return '不适用'
  if (m <= 0 || w.value.left === null) return '—'
  if (props.absolute) return time(w.value.reset)
  const h = Math.floor(m / 60)
  const pad = (n: number) => String(n).padStart(2, '0')
  return h >= 24
    ? Math.floor(h / 24) + 'd ' + pad(h % 24) + 'h'
    : h
      ? h + 'h ' + pad(m % 60) + 'm'
      : m + 'm'
})
</script>
<template>
  <div
    class="window-pair"
    :class="{ urgent: w.limited || (w.left != null && w.left <= 10), faded: w.left == null }"
  >
    <div
      class="window-balance"
      :data-period="period"
      :aria-label="windowName + '剩余 ' + percent"
      :title="
        [
          windowName,
          w.reason || w.basis,
          w.left == null ? w.age : num(w.left) + '% 剩余',
          w.reset ? '重置 ' + time(w.reset) : '',
        ]
          .filter(Boolean)
          .join(' · ')
      "
    >
      <div class="limit-bar" aria-hidden="true">
        <i :style="{ width: (usable ?? 0) + '%' }" />
        <i
          v-if="usable != null && w.left != null && usable < w.left"
          class="restricted"
          :style="{ width: w.left - usable + '%' }"
        />
      </div>
      <b :title="w.basis">{{ percent }}</b
      ><time>{{ countdown }}</time>
    </div>
    <span
      class="window-money"
      :data-period="period"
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
          : '暂无窗口估值')
      "
    >
      <template v-if="info"
        ><b><sup v-if="info.missing" aria-label="部分计价">*</sup>{{ usd(info.used) }}</b
        ><i>/</i><span>{{ usd(info.full) }}</span></template
      >
      <template v-else>—</template>
    </span>
  </div>
</template>
<style scoped>
.window-pair {
  display: grid;
  grid-template-columns: minmax(0, 1fr) clamp(94px, 8.3vw, 125px);
  align-items: center;
  min-width: 0;
  border-radius: 6px;
  background: var(--tint);
  white-space: nowrap;
  font-size: 12px;
  color: var(--fg);
  font-variant-numeric: tabular-nums;
  line-height: 1.2;
  --fill: var(--teal);
}
.window-pair.urgent {
  --fill: var(--signal);
}
.window-pair.faded {
  --fill: var(--muted);
}
.window-pair .window-balance[data-period] {
  display: flex;
  position: relative;
  isolation: isolate;
  align-items: center;
  justify-content: space-between;
  gap: 3px;
  padding: 0 clamp(5px, 0.56vw, 10px);
  height: 23px;
  min-width: 0;
}
.window-pair .limit-bar {
  position: absolute;
  inset: 0;
  height: 100%;
  opacity: 0.23;
  z-index: -1;
  border-radius: 5px;
}
.window-pair .limit-bar i:first-child {
  background: var(--fill);
}
.faded .limit-bar {
  background: repeating-linear-gradient(125deg, transparent 0 4px, var(--edge) 4px 6px);
}
.window-pair b {
  font-weight: 610;
}
.urgent .window-balance b,
.window-money sup {
  color: var(--signal);
}
.faded .window-balance {
  color: var(--muted);
}
time {
  font-size: 11.5px;
  color: color-mix(in srgb, var(--fg) 78%, var(--panel));
}
.window-money {
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  border-radius: 0 6px 6px 0;
  background: color-mix(in srgb, var(--signal) 9%, var(--panel));
  font-size: 11.5px;
}
.window-money i,
.window-money span {
  color: var(--muted);
  font-style: normal;
}
.window-money i {
  opacity: 0.72;
}
@media (max-width: 1110px) {
  .window-pair {
    font-size: 11.5px;
    grid-template-columns: minmax(0, 1fr) 88px;
  }
  .window-pair .window-balance[data-period] {
    padding: 0 4px;
  }
  .window-money,
  time {
    font-size: 11px;
    gap: 2px;
  }
}
@media (max-width: 560px) {
  .window-pair {
    grid-template-columns: 1fr;
  }
  .window-money {
    border-radius: 0 0 5px 5px;
    line-height: 18px;
  }
}
</style>
