<script setup lang="ts" generic="T">
import { ZPagination, ZEmpty } from '@codex-proxy/ui'
import { computed, ref, watch } from 'vue'
const props = defineProps<{ items: T[]; label: string; size?: number }>()
const page = ref(1)
const count = ref(props.size ?? 8)
const pages = computed(() => Math.ceil(props.items.length / count.value))
const start = computed(() => (page.value - 1) * count.value)
watch(pages, (n) => (page.value = Math.max(1, Math.min(page.value, n))))
</script>
<template>
  <div class="paged">
    <slot v-if="items.length" :rows="items.slice(start, start + count)" />
    <ZEmpty v-else size="small" title="暂无符合条件的记录" />
    <div v-if="items.length > Math.min(count, size ?? 8)" role="group" :aria-label="label + '分页'">
      <ZPagination
        v-model:current-page="page"
        v-model:page-size="count"
        :page-sizes="size === 20 ? [10, 20, 50] : [size ?? 8, 20, 50]"
        :total="items.length"
      />
    </div>
  </div>
</template>
