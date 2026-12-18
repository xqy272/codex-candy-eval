<script setup lang="ts">
import { computed, ref } from 'vue'
import { hour, num, time, type forecast, type summarize } from './metrics'
const props = defineProps<{
  end: number
  horizon: number
  projection: ReturnType<typeof forecast>
  kind: 'past' | 'short' | 'week'
  bins?: ReturnType<typeof summarize>['bins']
}>()
const emit = defineEmits<{ show: [ids: string[], title: string] }>()
const canShowShort = computed(
  () => props.projection.dualCount === props.projection.included && props.projection.dual,
)
const short = computed(() => props.kind === 'short')
const points = computed(() =>
  short.value && !canShowShort.value
    ? []
    : props.projection.points.map((p) => ({
        ...p,
        inferred: short.value ? p.inferred : p.inferredWeek,
        resets: short.value ? p.shortResets : p.resets,
      })),
)
const clock = (t: number) => time(t).slice(-5)
const stamp = (t: number) => (props.horizon > 24 ? time(t).slice(0, 5) : clock(t))
const left = (p: (typeof points.value)[number]) => (short.value ? p.short : p.left)
const peak = computed(() => Math.max(0, ...(props.bins ?? []).map((b) => b.points / 100)))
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
  (p.inferred.length ? ' · 模拟重置 ' + p.inferred.length + ' 个' : '') +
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
  const ids = p.resets.length ? p.resets : p.inferred.length ? p.inferred : p.ids
  emit('show', ids, describe(p))
}
const duration = computed(() => (props.horizon === 168 ? '7 天' : props.horizon + ' 小时'))
const total = computed(() =>
  props.bins?.some((b) => b.ids.size)
    ? num(props.bins.reduce((sum, b) => sum + b.points, 0) / 100) + ' 份'
    : '缺测',
)
const descBin = (i: number) => {
  const b = props.bins![i]
  const width = props.horizon === 168 ? 24 : 1
  const start = props.end - props.horizon * hour + i * width * hour
  return (
    time(start) +
    ' – ' +
    time(start + width * hour) +
    ' · ' +
    (b.ids.size ? num(b.points / 100) + ' 份 · ' + b.ids.size + ' 个账号' : '缺测')
  )
}
const hover = ref(-1)
const resets = computed(() => points.value.filter((p) => p.resets.length))
const inferred = computed(() => points.value.filter((p) => p.inferred.length))
const risks = computed(() => props.projection.gaps)
const markerPath = (list: typeof points.value) =>
  list.map((p) => 'M' + x(p.time) + ',0v100').join(' ')
</script>
<template>
  <div class="past" v-if="kind === 'past' && bins">
    <div class="chart-caption">
      <span>过去 {{ duration }} · 周消耗</span><b>{{ total }}</b>
    </div>
    <div class="plot-area">
      <div class="scale" v-if="peak">
        <span>{{ num(peak) }}</span
        ><span>{{ num(peak / 2) }}</span
        ><span>0</span>
      </div>
      <span class="readout" v-if="hover >= 0">{{ descBin(hover) }}</span>
      <div class="plot hourly" @mouseleave="hover = -1">
        <button
          v-for="(b, i) in bins"
          :key="i"
          :aria-label="descBin(i)"
          :title="descBin(i)"
          :class="{ hatched: !b.ids.size }"
          :disabled="!b.ids.size"
          @focus="hover = i"
          @blur="hover = -1"
          @mouseenter="hover = i"
          @click="emit('show', [...b.ids], descBin(i))"
        >
          <i v-if="b.ids.size" :style="{ height: Math.max(1, b.points / (peak || 1)) + '%' }"></i>
        </button>
      </div>
    </div>
    <div class="axis">
      <span>{{ stamp(end - horizon * hour) }}</span
      ><span>{{ stamp(end - (horizon * hour) / 2) }}</span
      ><span>现在</span>
    </div>
  </div>
  <div class="future" v-else :class="kind + '-forecast'">
    <div class="chart-caption">
      <span>未来 {{ duration }} · {{ short ? '5H 有效余量' : '周余量' }}</span>
      <b class="range" v-if="points.length"
        >{{ num(left(points[0])) }} → {{ num(left(points.at(-1)!)) }} 份</b
      >
    </div>
    <div class="plot-area">
      <div class="scale" v-if="points.length">
        <span>{{ num(max) }}</span
        ><span>{{ num(max / 2) }}</span
        ><span>0</span>
      </div>
      <span v-if="chosen" class="readout">{{ describe(chosen) }}</span>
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
    </div>
    <div class="axis">
      <span>现在</span>
      <span v-for="i in [1, 2, 3, 4]" :key="i">{{ stamp(end + (horizon * i * hour) / 4) }}</span>
    </div>
  </div>
</template>
<style scoped>
.chart-caption {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 4px;
  font-size: 13px;
  min-height: 26px;
  margin-bottom: 10px;
}
.plot-area {
  position: relative;
  padding-left: 36px;
}
.scale {
  position: absolute;
  inset: 0 auto 0 0;
  width: 30px;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  color: var(--muted);
  font-size: 11px;
  text-align: right;
  font-variant-numeric: tabular-nums;
}
.axis {
  padding-left: 36px;
  font-variant-numeric: tabular-nums;
  font-size: 11px;
}
.short-forecast {
  --accent: var(--teal);
}
.readout {
  position: absolute;
  top: 22px;
  left: 50%;
  transform: translateX(-50%);
  z-index: 2;
  width: max-content;
  max-width: 95%;
  border-radius: 6px;
  padding: 5px 9px;
  background: var(--panel);
  color: var(--fg);
  border: 1px solid var(--edge);
  font-size: 12px;
  box-shadow: 0 3px 10px #0001;
  pointer-events: none;
}
.timeline {
  align-items: end;
  padding-top: 0;
}
.next-reset {
  top: 14px;
  white-space: nowrap;
  max-width: 96%;
  font-variant-numeric: tabular-nums;
}
.curve .pin {
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 20%, transparent);
}
@media (max-width: 690px) {
  .next-reset {
    font-size: 11px;
  }
  .range {
    font-size: 12px;
  }
  .chart-caption {
    gap: 6px;
  }
  .readout {
    max-width: 90%;
  }
}
</style>
