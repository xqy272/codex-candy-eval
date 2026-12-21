<script setup lang="ts">
import { computed, ref } from 'vue'
import { hour, time, num } from './metrics'
import type { Usage } from './data'
import { series, type Cell, type Profile } from './portfolio'
const props = defineProps<{
  p: Profile
  cells?: Cell[]
  usage?: Usage
  hours?: number
  peak: number
  end: number
  unit: string
  interactive?: boolean
}>()
const emit = defineEmits<{ open: [heading: string] }>()
const current = ref(0),
  hover = ref<number>()
// Request cells are built only for mounted rows. The scale still covers every page.
const cells = computed(
  () => props.cells ?? series(props.p.a, 'requests', props.end, props.usage, props.hours),
)
const selected = computed(() => (hover.value == null ? null : cells.value[hover.value]))
const start = (i: number) => props.end + (i - cells.value.length) * hour
function describe(c: Cell, i: number) {
  const outcome =
    c.ok == null
      ? ''
      : ' · 成功 ' +
        c.ok +
        ' · 失败 ' +
        c.failed +
        (c.value! > c.ok + c.failed! ? ' · 进行中 ' + (c.value! - c.ok - c.failed!) : '')
  return (
    props.p.a.row.name +
    ' · ' +
    time(start(i)) +
    ' 起 · ' +
    (c.value == null ? '缺测' : num(c.value) + props.unit) +
    outcome +
    (c.reset ? ' · 重置' : '')
  )
}
function move(e: KeyboardEvent, i: number) {
  ;(e.currentTarget as HTMLElement).parentElement?.querySelectorAll('button')[i]?.focus()
}
</script>
<template>
  <div class="spark" @mouseleave="hover = undefined">
    <div v-if="selected && hover != null" class="reading">
      <span
        >{{ time(start(hover)).slice(-5)
        }}<span class="until">–{{ time(start(hover) + hour).slice(-5) }}</span></span
      >
      <template v-if="selected.ok != null"
        ><b>✓ {{ selected.ok }}</b
        ><span class="warn">× {{ selected.failed }}</span>
        <span v-if="selected.value! > selected.ok + selected.failed!"
          >… {{ selected.value! - selected.ok - selected.failed! }}</span
        ></template
      >
      <span v-else
        >{{ selected.value == null ? '缺测' : num(selected.value) + unit
        }}{{ selected.reset ? ' · 重置' : '' }}</span
      >
    </div>
    <slot v-else />
    <div
      class="cells"
      :style="{ gridTemplateColumns: 'repeat(' + cells.length + ',minmax(0,1fr))' }"
    >
      <button
        type="button"
        v-for="(c, i) in cells"
        :key="i"
        :tabindex="i === Math.min(current, cells.length - 1) ? 0 : -1"
        @keydown.left.prevent="move($event, i - 1)"
        @keydown.right.prevent="move($event, i + 1)"
        @keydown.home.prevent="move($event, 0)"
        @keydown.end.prevent="move($event, cells.length - 1)"
        @pointerenter="hover = i"
        @focus="hover = current = i"
        @blur="hover = undefined"
        @click="interactive === false ? (hover = i) : emit('open', describe(c, i))"
        :aria-label="describe(c, i)"
        :class="{
          blank: c.value == null,
          reset: c.reset,
          mixed: c.failed,
          failed: c.failed && c.failed === c.value,
          idle: c.value === 0,
          picked: hover === i,
        }"
        :style="{ '--height': (100 * (c.value ?? 0)) / (peak || 1) + '%' }"
      ></button>
    </div>
  </div>
</template>
<style scoped>
.spark {
  container-type: inline-size;
  min-width: 0;
  display: grid;
  gap: 5px;
  line-height: 18px;
  font-variant-numeric: tabular-nums;
}
.reading {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 3px;
  color: var(--muted);
  font-size: 11px;
  white-space: nowrap;
}
.reading b {
  color: var(--teal);
}
.spark .cells {
  gap: 0;
  width: 100%;
}
.spark .cells button {
  display: flex;
  align-items: end;
  justify-content: center;
  height: var(--spark-height, 18px);
  border-radius: 0;
  outline: none;
}
.spark .cells button:not(.blank) {
  background: none;
}
.spark .cells button:not(.blank)::after {
  content: '';
  height: var(--height);
  min-height: 2px;
  width: min(7px, calc(100% - 2px));
  border-radius: 1px 1px 0 0;
  background: color-mix(in srgb, var(--teal) 74%, var(--panel));
}
.spark .cells button.idle::after {
  background: var(--edge);
}
.spark .cells button.reset::after {
  margin-bottom: 3px;
  max-height: calc(100% - 3px);
}
.spark .cells button.mixed::after {
  background: var(--signal);
}
.spark .cells button.failed::after {
  background: var(--z-color-danger-text, var(--accent));
}
.spark .cells button:is(.picked, :focus-visible) {
  background: color-mix(in srgb, var(--accent) 18%, transparent);
}
.spark .cells button:is(.picked, :focus-visible)::after {
  background: var(--accent);
}
@container (max-width:172px) {
  .until {
    display: none;
  }
}
</style>
