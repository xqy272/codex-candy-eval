<script setup lang="ts">
import { computed } from 'vue'
import { amount } from './economics'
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
const info = computed(() => props.limit?.[props.period])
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
      ? Math.floor(m / 1440) + '天' + Math.floor((m % 1440) / 60) + '时'
      : m >= 60
        ? Math.floor(m / 60) + '时' + (m % 60) + '分'
        : m + '分'
})
</script>
<template>
  <div class="window-balance">
    <div class="window-head">
      <span
        ><template v-if="mobile">{{ period === 'short' ? '5H 剩余 ' : '周剩余 ' }}</template>
        <b v-if="w.left !== null">{{ num(w.left) }}%</b>
        <b v-else-if="w.previous !== null"
          >{{ w.reference ? '参考' : '上次' }} {{ num(w.previous) }}%</b
        >
        <small v-else>{{ w.reason }}</small>
      </span>
      <small :title="'重置 ' + time(w.reset)">{{ w.left === null ? w.age : countdown }}</small>
    </div>
    <div v-if="w.left !== null" class="limit-bar" :class="{ low: (usable ?? 0) <= 10 }">
      <i :style="{ width: usable + '%' }"></i>
      <i
        v-if="usable != null && usable < w.left"
        class="restricted"
        :style="{ width: w.left - usable + '%' }"
      ></i>
    </div>
    <small v-if="info && w.applies !== false" :title="info.source + ' · 本窗已计价 / 预计满额'">
      {{ info.missing ? '部分 ' : '' }}{{ amount(info.used) }}
      <span>/ {{ info.full === null ? '—' : '≈' + amount(info.full) }}</span>
    </small>
  </div>
</template>
