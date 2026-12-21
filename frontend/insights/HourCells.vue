<script setup lang="ts">
import { ref } from 'vue'
import type { Cell, Profile } from './portfolio'
defineProps<{
  p: Profile
  cells: Cell[]
  peak: number
  descCell: (p: Profile, i: number, n: number | null, reset: boolean) => string
}>()
const emit = defineEmits<{ open: [heading: string] }>()
const current = ref(0)
function move(e: KeyboardEvent, i: number) {
  const row = (e.currentTarget as HTMLElement).parentElement
  row?.querySelectorAll('button')[i]?.focus()
}
</script>
<template>
  <div class="cells" :style="{ gridTemplateColumns: 'repeat(' + cells.length + ',minmax(0,1fr))' }">
    <button
      v-for="(c, i) in cells"
      :tabindex="i === Math.min(current, cells.length - 1) ? 0 : -1"
      @keydown.left.prevent="move($event, i - 1)"
      @keydown.right.prevent="move($event, i + 1)"
      @keydown.home.prevent="move($event, 0)"
      @keydown.end.prevent="move($event, cells.length - 1)"
      :key="i"
      :class="{ blank: c.value === null, reset: c.reset }"
      :style="{
        '--height': (100 * (c.value ?? 0)) / (peak || 1) + '%',
        '--level': (c.value ? 20 + 80 * Math.sqrt(c.value / (peak || 1)) : 0) + '%',
      }"
      :aria-label="descCell(p, i, c.value, c.reset)"
      :title="descCell(p, i, c.value, c.reset)"
      @focus="current = i"
      @click="emit('open', descCell(p, i, c.value, c.reset))"
    ></button>
  </div>
</template>
