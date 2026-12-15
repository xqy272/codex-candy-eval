<script setup lang="ts" generic="T">
import { ZButton } from '@codex-proxy/ui'
import { computed, ref, watch } from 'vue'
const props = defineProps<{ items: T[]; label: string; size?: number }>()
const page = ref(1)
const count = computed(() => props.size ?? 8)
const pages = computed(() => Math.ceil(props.items.length / count.value))
const start = computed(() => (page.value - 1) * count.value)
watch(pages, (n) => (page.value = Math.max(1, Math.min(page.value, n))))
</script>
<template>
  <div class="paged">
    <div v-if="pages > 1" class="pager" role="group" :aria-label="label + '分页'">
      <span aria-live="polite"
        >{{ start + 1 }}–{{ Math.min(start + count, items.length) }} / {{ items.length }}</span
      >
      <ZButton :disabled="page === 1" @click="page--">上一页</ZButton>
      <ZButton :disabled="page === pages" @click="page++">下一页</ZButton>
    </div>
    <slot v-if="items.length" :rows="items.slice(start, start + count)" />
    <p v-else>暂无符合条件的记录</p>
  </div>
</template>
