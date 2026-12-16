<script setup lang="ts">
import { ref, watch } from 'vue'
import { ZDialog, ZButton } from '@codex-proxy/ui'
import { trackDialogViewport } from '../src/dialogViewport'
defineProps<{ title: string }>()
const open = ref(false)
watch(open, (v, _, cleanup) => {
  if (v) cleanup(trackDialogViewport())
})
</script>
<template>
  <ZButton variant="link" @click="open = true">{{ title }}</ZButton>
  <ZDialog v-model="open" :title="title" width="34rem" :draggable="false">
    <div class="stack info-body"><slot v-if="open" /></div>
  </ZDialog>
</template>
