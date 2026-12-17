<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ZSegmented } from '@codex-proxy/ui'
import { hour, num, time, type forecast, type summarize } from './metrics'
const props = defineProps<{
  end: number
  horizon: number
  projection: ReturnType<typeof forecast>
  stats: ReturnType<typeof summarize>[]
}>()
const emit = defineEmits<{ show: [ids: string[], title: string] }>()
const preference = ref<'week' | 'short'>('week')
watch(
  () => props.horizon,
  () => {
    preference.value = props.horizon === 5 ? 'short' : 'week'
  },
  { immediate: true },
)
const canShowShort = computed(
  () => props.projection.dualCount === props.projection.included && props.projection.dual,
)
const short = computed(() => canShowShort.value && preference.value === 'short')
const stats = computed(() => props.stats[short.value ? 1 : 0])
const points = computed(() =>
  props.projection.points.map((p) => ({ ...p, resets: short.value ? p.shortResets : p.resets })),
)
const clock = (t: number) => time(t).slice(-5)
const stamp = (t: number) => (props.horizon > 24 ? time(t).slice(0, 5) : clock(t))
const left = (p: (typeof points.value)[number]) => (short.value ? p.short : p.left)
const peak = computed(() => Math.max(0, ...stats.value.bins.map((b) => b.points / 100)))
const max = computed(() => Math.max(0.01, ...points.value.map(left)))
const x = (t: number) => ((t - props.end) / (hour * props.horizon)) * 1000
const y = (n: number) => 99 - (95 * n) / max.value
const path = computed(() =>
  points.value
    .map((p, i) => {
      const before = short.value ? p.beforeShort : p.before
      const bend = p.gapAt !== null && before <= 1e-8 ? ' L' + x(p.gapAt) + ',99' : ''
      return (
        (i ? bend + ' L' : 'M') + x(p.time) + ',' + y(before) + ' L' + x(p.time) + ',' + y(left(p))
      )
    })
    .join(' '),
)
// Keep the chosen instant across data updates even if resets insert or remove points.
const instant = ref<number>()
function nearest(t: number) {
  let best = 0
  points.value.forEach((p, i) => {
    if (Math.abs(p.time - t) < Math.abs(points.value[best].time - t)) best = i
  })
  return best
}
const focus = computed({
  get: () => (instant.value === undefined || !points.value.length ? -1 : nearest(instant.value)),
  set: (i: number) => {
    instant.value = points.value[i]?.time
  },
})
const chosen = computed(() => points.value[focus.value])
const period = computed(() => (short.value ? '5H' : '周'))
const describe = (p: (typeof points.value)[number]) =>
  time(p.time) +
  ' · ' +
  period.value +
  '剩余 ' +
  num(left(p)) +
  ' 份' +
  (p.resets.length ? ' · ' + p.resets.length + ' 个' + period.value + '重置' : '') +
  (short.value && p.inferred.length ? ' · 模拟重置 ' + p.inferred.length + ' 个' : '') +
  (p.gap > 1e-8 ? ' · 累计缺口 ' + num(p.gap) + ' 周份额' : '')
function select(e: PointerEvent) {
  const box = (e.currentTarget as HTMLElement).getBoundingClientRect()
  focus.value = nearest(props.end + ((e.clientX - box.left) / box.width) * hour * props.horizon)
}
function unhover(e: PointerEvent) {
  if (document.activeElement !== e.currentTarget) focus.value = -1
}
function open() {
  const p = chosen.value
  if (!p) return
  const ids = p.resets.length ? p.resets : short.value && p.inferred.length ? p.inferred : p.ids
  emit('show', ids, describe(p))
}
const descBin = (i: number) =>
  time(props.end + (i - 24) * hour) +
  ' · ' +
  (stats.value.bins[i].ids.size ? num(stats.value.bins[i].points / 100) + ' 份' : '缺测')
const hover = ref(-1)
const resets = computed(() => points.value.filter((p) => p.resets.length))
const inferred = computed(() => (short.value ? points.value.filter((p) => p.inferred.length) : []))
const risks = computed(() => props.projection.gaps)
const markerPath = (list: typeof points.value) =>
  list.map((p) => 'M' + x(p.time) + ',0v100').join(' ')
</script>
<template>
  <div class="line chart-caption">
    <div class="controls">
      <b>消耗与余量</b>
      <ZSegmented
        v-if="canShowShort"
        size="small"
        v-model="preference"
        aria-label="图表窗口"
        :options="[
          { label: '5H', value: 'short' },
          { label: '周', value: 'week' },
        ]"
      />
    </div>
    <div class="keys">
      <small><i class="empty" />缺测</small>
      <small v-if="resets.length"><i class="known" />已知重置</small>
      <small v-if="inferred.length"><i class="assumed" />模拟重置</small>
      <small v-if="risks.length"><i class="blocked" />供给不足</small>
    </div>
  </div>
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
        @pointerleave="unhover"
        @blur="focus = -1"
        @focus="focus < 0 && (focus = 0)"
        @keydown.home.prevent="focus = 0"
        @keydown.end.prevent="focus = points.length - 1"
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
            :key="p.start"
            :x="x(p.start)"
            y="0"
            :width="Math.max(1, (p.recovered ? x(p.recovered) : 1000) - x(p.start))"
            height="100"
            fill="var(--signal)"
            opacity=".17"
          />
          <path
            v-if="inferred.length"
            :d="markerPath(inferred)"
            stroke="var(--muted)"
            stroke-dasharray="1 4"
            opacity=".45"
            vector-effect="non-scaling-stroke"
          />
          <path
            :d="markerPath(resets)"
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
          :style="{ left: Math.max(30, Math.min(70, x(resets[0].time) / 10)) + '%' }"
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
<style scoped>
.chart-caption {
  margin-bottom: -8px;
}
.keys,
.keys small {
  display: flex;
  align-items: center;
  gap: 6px;
}
.keys {
  flex-wrap: wrap;
  column-gap: 14px;
}
.keys i {
  display: inline-block;
  width: 14px;
  height: 10px;
}
.keys .blocked {
  background: color-mix(in srgb, var(--signal) 26%, transparent);
}
.keys .empty {
  background: repeating-linear-gradient(135deg, transparent 0 3px, var(--muted) 3px 4px);
}
.keys .known,
.keys .assumed {
  width: 0;
  height: 12px;
  border-left: 2px dashed var(--teal);
}
.keys .assumed {
  border-left: 2px dotted var(--muted);
}
.timeline {
  align-items: end;
  padding-top: 0;
}
.timeline .future small,
.timeline .past small {
  display: block;
  line-height: 1.5;
  overflow-wrap: anywhere;
}
.timeline .future small {
  color: var(--fg);
}
.timeline .next-reset {
  top: 14px;
  white-space: nowrap;
  max-width: 96%;
  font-variant-numeric: tabular-nums;
}
.timeline .curve .pin {
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 20%, transparent);
}
@media (max-width: 690px) {
  .timeline .next-reset {
    font-size: 11px;
  }
  .keys {
    column-gap: 9px;
  }
}
</style>
