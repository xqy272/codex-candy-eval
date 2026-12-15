<script setup lang="ts">
import { ref, onMounted } from 'vue'
import { post } from './data'
import type { View } from './portfolio'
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
    <select
      aria-label="常用范围"
      :disabled="disabled || saving"
      @change="
        (e) => {
          const el = e.target as HTMLSelectElement
          if (el.value) emit('apply', data!.items[Number(el.value)])
          el.value = ''
        }
      "
    >
      <option value="">常用范围</option>
      <option v-for="(v, i) in data?.items" :key="v.name" :value="String(i)">{{ v.name }}</option>
    </select>
    <button :aria-expanded="opened" @click="opened = !opened">
      {{ opened ? '收起' : '保存范围' }}
    </button>
  </div>
  <div v-if="opened" class="view-editor">
    <form class="controls" @submit.prevent="save">
      <input v-model="name" maxlength="40" aria-label="范围名称" placeholder="范围名称" />
      <button :disabled="disabled || !data || data.items.length >= 16 || saving || !name.trim()">
        保存
      </button>
      <button type="button" :disabled="saving" @click="sync()">重新载入</button
      ><small>{{ message }}</small>
    </form>
    <small
      >本实例共享，最多 16 项。保存当前 Key、分组、套餐、活跃条件{{
        current.ids.length
          ? '及 ' + current.ids.length + ' 个指定账号'
          : '，勾选账号后开启「仅看已选」可保存名单'
      }}。</small
    >
    <div class="controls">
      <button
        v-for="v in data?.items"
        :key="v.name"
        :disabled="saving"
        :aria-label="'移除范围 ' + v.name"
        @click="sync(data!.items.filter((x) => x.name !== v.name))"
      >
        {{ v.name }} ×
      </button>
    </div>
  </div>
</template>
