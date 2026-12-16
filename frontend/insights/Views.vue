<script setup lang="ts">
import { ZButton, ZInput, ZSelect, ZTag, ZConfirmDialog } from '@codex-proxy/ui'
import { ref, onMounted, watch, onUnmounted } from 'vue'
import { post } from './data'
import type { View } from './portfolio'
import { trackDialogViewport } from '../src/dialogViewport'
const removal = ref('')
const confirming = ref(false)
let release: (() => void) | undefined
watch(confirming, (open) => {
  release?.()
  release = open ? trackDialogViewport() : undefined
})
onUnmounted(() => release?.())
function askRemove(name: string) {
  removal.value = name
  confirming.value = true
}
function remove() {
  if (!data.value) return
  confirming.value = false
  void sync(data.value.items.filter((v) => v.name !== removal.value))
}
const props = defineProps<{ current: Omit<View, 'name'>; disabled: boolean }>()
const emit = defineEmits<{ apply: [view: View] }>()
type Saved = { version: number | null; items: View[] }
const data = ref<Saved>(),
  saving = ref(false),
  message = ref(''),
  name = ref(''),
  opened = ref(false)
async function sync(items?: View[]) {
  saving.value = true
  message.value = ''
  try {
    const body = items ? { items, version: data.value?.version } : {}
    if (new TextEncoder().encode(JSON.stringify(body)).length > 131072) {
      message.value = '所选账号过多，请缩小范围'
      return
    }
    const result = await post<Saved>('views', body)
    if (!Array.isArray(result.items)) throw Error()
    data.value = result
    if (items) {
      name.value = ''
      message.value = '已保存'
    }
  } catch {
    message.value = items ? '保存失败，可能已有其他页面修改。请重新载入。' : '无法读取常用范围'
  } finally {
    saving.value = false
  }
}
function save() {
  if (!data.value || !name.value.trim()) return
  if (data.value.items.some((v) => v.name === name.value.trim())) {
    message.value = '名称已存在，请换一个名称'
    return
  }
  void sync([...data.value.items, { ...props.current, name: name.value.trim() }])
}
onMounted(() => sync())
</script>
<template>
  <div class="controls">
    <ZSelect
      class="filter"
      aria-label="常用范围"
      placeholder="常用范围"
      :model-value="undefined"
      :disabled="disabled || saving"
      :options="(data?.items ?? []).map((v) => ({ value: v.name, label: v.name }))"
      @update:model-value="
        (name) => {
          const v = data?.items.find((item) => item.name === name)
          if (v) emit('apply', v)
        }
      "
    />
    <ZButton :aria-expanded="opened" @click="opened = !opened">
      {{ opened ? '收起' : '保存范围' }}
    </ZButton>
  </div>
  <div v-if="opened" class="view-editor stack">
    <form class="controls" @submit.prevent="save">
      <ZInput
        class="search"
        v-model="name"
        maxlength="40"
        aria-label="范围名称"
        placeholder="范围名称"
      />
      <ZButton
        native-type="submit"
        :disabled="disabled || !data || data.items.length >= 16 || saving || !name.trim()"
      >
        保存
      </ZButton>
      <ZButton :disabled="saving" @click="sync()">重新载入</ZButton
      ><small aria-live="polite">{{ message }}</small>
    </form>
    <small
      >本实例共享，最多 16 项。保存当前 Key、分组、套餐、活跃条件{{
        current.ids.length
          ? '及 ' + current.ids.length + ' 个指定账号'
          : '，勾选账号后开启「仅看已选」可保存名单'
      }}。</small
    >
    <div class="controls">
      <ZTag
        v-for="v in data?.items"
        :key="v.name"
        :disabled="saving"
        closable
        :close-label="'移除范围 ' + v.name"
        @close="askRemove(v.name)"
        >{{ v.name }}</ZTag
      >
    </div>
  </div>
  <ZConfirmDialog
    v-model="confirming"
    title="移除常用范围？"
    destructive
    confirm-text="移除"
    @confirm="remove"
    :description="
      '移除「' + removal + '」后，使用此实例的所有人都将失去该快捷入口。账号和分组保持不变。'
    "
  />
</template>
