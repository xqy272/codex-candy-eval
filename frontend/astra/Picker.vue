<script setup lang="ts">
import { ZButton, ZCheckbox, ZInput, ZTag } from '@codex-proxy/ui'
import { computed, ref } from 'vue'
import type { Item } from './data'
const props = defineProps<{items:Item[]; kind:'account'|'key'; title:string}>()
const selected = defineModel<string[]>({required:true})
const query = ref('')
const only = ref(false)
const limit = ref(50)
const rows = computed(() => {
  const known = new Set(props.items.map(i=>i.id))
  const lost = selected.value.filter(id=>!known.has(id)).map(id=>({id,name:'原选择已失效',enabled:false,lost:true}))
  const q = query.value.trim().toLowerCase()
  const marked = new Set(selected.value)
  return [...lost,...props.items.map(i=>({...i,lost:false}))]
    .filter(i=>(!only.value||marked.has(i.id)) && (i.name+' '+i.id).toLowerCase().includes(q))
})
</script>
<template>
  <section class="picker" :aria-label="title">
    <div class="line"><h2>{{title}}</h2>
      <ZButton size="small" class="count" :aria-pressed="only" @click="only=!only;limit=50">
        {{only?'显示全部':'已选 '+selected.length}}
      </ZButton>
    </div>
    <ZInput type="search" :aria-label="'搜索'+title" v-model="query" @input="limit=50" :placeholder="kind==='account'?'搜索账号名称':'搜索密钥名称'" clearable />
    <div class="items">
      <div v-for="i in rows.slice(0,limit)" :key="i.id" class="item" :class="{marked:selected.includes(i.id)}">
        <ZCheckbox :model-value="selected.includes(i.id)" :aria-label="i.name"
          @update:model-value="selected=$event?[...selected,i.id]:selected.filter(id=>id!==i.id)"
          :disabled="!selected.includes(i.id) && (i.lost || (kind==='key'&&!i.enabled))">
          <template #label>{{i.name}}<small v-if="i.lost||items.some(a=>a.id!==i.id&&a.name===i.name)"> · {{i.id.slice(-10)}}</small></template>
        </ZCheckbox>
        <ZTag size="small">{{i.lost?'未找到':i.enabled?'已启用':'已停用'}}</ZTag>
      </div>
      <p v-if="!rows.length" class="empty">
        {{query?'没有匹配项，试试其他名称。':only?'没有已选项，点击「显示全部」返回。':
         kind==='account'?'暂无 OpenAI API Key 账号。请先在 CPR 添加公益账号。':'暂无客户端密钥。请先在 CPR 创建密钥。'}}
      </p>
      <ZButton v-if="rows.length>limit" size="small" class="more" @click="limit+=50">显示更多（剩余 {{rows.length-limit}} 项）</ZButton>
    </div>
  </section>
</template>
