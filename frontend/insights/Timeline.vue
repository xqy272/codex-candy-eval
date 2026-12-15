<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { hour, num, time, type forecast, type summarize } from './metrics'
const props = defineProps<{
  end: number
  horizon: number
  projection: ReturnType<typeof forecast>
  stats: ReturnType<typeof summarize>
  short: boolean
}>()
const emit = defineEmits<{ show: [ids: string[], title: string] }>()
const points = computed(() =>
  props.projection.points.map((p) => ({ ...p, resets: props.short ? p.shortResets : p.resets })),
)
const clock = (t: number) => time(t).slice(-5)
const stamp = (t: number) => (props.horizon > 24 ? time(t).slice(0, 5) : clock(t))
const left = (p: (typeof points.value)[number]) => (props.short ? p.short : p.left)
const peak = computed(() => Math.max(0, ...props.stats.bins.map((b) => b.points / 100)))
const max = computed(() => Math.max(0.01, ...points.value.map(left)))
const x = (t: number) => ((t - props.end) / (hour * props.horizon)) * 1000
const y = (n: number) => 99 - (95 * n) / max.value
const path = computed(() =>
  points.value
    .map((p, i) => {
      const before = props.short ? p.beforeShort : p.before
      const bend = p.gapAt !== null && before <= 1e-8 ? ' L' + x(p.gapAt) + ',99' : ''
      return (
        (i ? bend + ' L' : 'M') + x(p.time) + ',' + y(before) + ' L' + x(p.time) + ',' + y(left(p))
      )
    })
    .join(' '),
)
const focus = ref(-1)
watch(
  () => [props.end, props.horizon, props.short, props.projection.weekly],
  () => (focus.value = -1),
)
const chosen = computed(() => points.value[focus.value])
const period = computed(() => (props.short ? '5H' : '周'))
const describe = (p: (typeof points.value)[number]) =>
  time(p.time) +
  ' · ' +
  period.value +
  '剩余 ' +
  num(left(p)) +
  ' 份' +
  (p.resets.length ? ' · ' + p.resets.length + ' 个' + period.value + '重置' : '') +
  (p.gap > 1e-8 ? ' · 累计缺口 ' + num(p.gap) + ' 周份额' : '')
function select(e: PointerEvent) {
  const box = (e.currentTarget as HTMLElement).getBoundingClientRect()
  const at = ((e.clientX - box.left) / box.width) * 1000
  let best = 0
  points.value.forEach((p, i) => {
    if (Math.abs(x(p.time) - at) < Math.abs(x(points.value[best].time) - at)) best = i
  })
  focus.value = best
}
function open() {
  const p = chosen.value
  if (p) emit('show', p.resets.length ? p.resets : p.ids, describe(p))
}
const descBin = (i: number) =>
  time(props.end + (i - 24) * hour) +
  ' · ' +
  (props.stats.bins[i].ids.size ? num(props.stats.bins[i].points / 100) + ' 份' : '缺测')
const hover = ref(-1)
const resets = computed(() => points.value.filter((p) => p.resets.length))
const risks = computed(() => points.value.filter((p) => p.gapAt !== null))
</script>
<template>
  <div class="timeline">
    <div class="past">
      <small>{{
        hover >= 0
          ? descBin(hover)
          : '过去 24h · 每小时' + period + '额度消耗' + (peak ? ' · 峰值 ' + num(peak) + ' 份' : '')
      }}</small>
      <div class="plot hourly" @mouseleave="hover = -1">
        <button
          v-for="(b, i) in stats.bins"
          :key="i"
          :aria-label="descBin(i)"
          :title="descBin(i)"
          :class="{ hatched: !b.ids.size }"
          @focus="hover = i"
          @blur="hover = -1"
          @mouseenter="hover = i"
          @click="emit('show', [...b.ids], descBin(i))"
        >
          <i v-if="b.ids.size" :style="{ height: Math.max(1, b.points / (peak || 1)) + '%' }"></i>
        </button>
      </div>
      <div class="axis">
        <span>昨天 {{ clock(end) }}</span
        ><span>{{ clock(end - 12 * hour) }}</span
        ><b>现在</b>
      </div>
    </div>
    <div class="future">
      <small>{{
        chosen
          ? describe(chosen)
          : '预计' +
            period +
            '剩余 · ' +
            (points.length
              ? num(left(points[0])) + ' → ' + num(left(points.at(-1)!)) + ' 份'
              : '等待更多观测')
      }}</small>
      <button
        class="plot curve"
        v-if="points.length"
        :aria-label="chosen ? describe(chosen) : '查看预计余量，左右键切换时点'"
        @pointermove="select"
        @pointerdown="select"
        @pointerleave="focus = -1"
        @blur="focus = -1"
        @focus="focus < 0 && (focus = 0)"
        @keydown.left.prevent="focus = Math.max(0, focus - 1)"
        @keydown.right.prevent="focus = Math.min(points.length - 1, focus + 1)"
        @click="open"
      >
        <svg viewBox="0 0 1000 100" preserveAspectRatio="none" aria-hidden="true">
          <path :d="path + ' L1000,100 L0,100 Z'" fill="var(--accent)" opacity=".09" />
          <path
            :d="path"
            stroke="var(--accent)"
            stroke-width="2.4"
            vector-effect="non-scaling-stroke"
            fill="none"
            stroke-linejoin="round"
          />
          <rect
            v-for="p in risks"
            :key="p.time"
            :x="x(p.gapAt!)"
            y="0"
            :width="Math.max(1, x(p.time) - x(p.gapAt!))"
            height="100"
            fill="var(--signal)"
            opacity=".17"
          />
          <path
            v-for="p in resets"
            :key="p.time"
            :d="'M' + x(p.time) + ',0v100'"
            stroke="var(--teal)"
            stroke-dasharray="3 3"
            vector-effect="non-scaling-stroke"
          />
        </svg>
        <span
          class="pin"
          v-if="chosen"
          :style="{ left: x(chosen.time) / 10 + '%', top: y(left(chosen)) + '%' }"
        ></span>
        <span
          v-else-if="resets.length"
          class="next-reset"
          :style="{ left: Math.max(21, Math.min(79, x(resets[0].time) / 10)) + '%' }"
          >{{ stamp(resets[0].time) }} · {{ resets[0].resets.length }} 个{{ period }}重置</span
        >
      </button>
      <div v-else class="plot unavailable">暂无可用预测</div>
      <div class="axis">
        <span v-for="i in [1, 2, 3, 4]" :key="i">{{ stamp(end + (horizon * i * hour) / 4) }}</span>
      </div>
    </div>
  </div>
</template>
