<script setup lang="ts">
import { computed } from 'vue'
import { ZButton, ZCheckbox, ZInput } from '@codex-proxy/ui'
import { accountLabel, type Config, type Snapshot } from './data'
const { form, snapshot }=defineProps<{form:Config;snapshot:Snapshot}>()
const accounts=computed(()=>snapshot.accounts.filter(a=>form.accountIds.includes(a.id)))
const unassigned=computed(()=>accounts.value.filter(a=>!form.primaryAccountIds?.includes(a.id) && !form.extraModels?.some(m=>m.accountIds.includes(a.id))))
function add(){
  form.primaryAccountIds??=[...form.accountIds]
  form.extraModels??=[]
  form.extraModels.push({displayName:'',alias:'',upstreamModel:'',accountIds:[]})
}
function remove(index:number){
  form.extraModels?.splice(index,1)
  if(!form.extraModels?.length)delete form.extraModels
}
function toggle(ids:string[],id:string,on:boolean){
  if(on && !ids.includes(id))ids.push(id)
  if(!on && ids.includes(id))ids.splice(ids.indexOf(id),1)
}
</script>
<template>
  <section class="routes">
    <div class="line">
      <h2>模型分配 · {{1+(form.extraModels?.length??0)}} / 8</h2>
      <ZButton size="small" :disabled="!accounts.length || (form.extraModels?.length??0)>=7" @click="add">添加公益模型</ZButton>
    </div>
    <p v-if="!form.primaryAccountIds">主模型使用全部已选公益账号。添加模型后，可分别指定账号。各模型共用站点保护和已选客户端密钥。</p>
    <template v-else>
      <p>每个模型只使用勾选的账号。请核对站点和 CPR 模型白名单，同站多个模型共用限额。</p>
      <div class="route-setting">
        <div class="line"><b>主模型 · {{form.displayName}}</b>
          <ZButton v-if="!form.extraModels?.length" size="small" @click="delete form.primaryAccountIds">恢复主模型使用全部公益账号</ZButton>
        </div>
        <div class="choices">
          <ZCheckbox v-for="a in accounts" :key="a.id" :aria-label="'主模型使用 '+accountLabel(a,accounts)" :model-value="form.primaryAccountIds.includes(a.id)"
            @update:model-value="toggle(form.primaryAccountIds!,a.id,$event)"><template #label>{{accountLabel(a,accounts)}}</template></ZCheckbox>
        </div>
      </div>
      <div class="route-setting" v-for="(m,i) in form.extraModels" :key="i">
        <div class="line"><b>模型 {{i+2}}</b><ZButton size="small" @click="remove(i)">移除模型 {{i+2}}</ZButton></div>
        <div class="fields">
          <label class="field">显示名称<ZInput v-model.trim="m.displayName" maxlength="80" placeholder="例如 Sol · 公益"/></label>
          <label class="field">公益别名<ZInput v-model.trim="m.alias" maxlength="128" placeholder="例如 sol-free"/></label>
          <label class="field">上游模型 ID<ZInput v-model.trim="m.upstreamModel" maxlength="128" placeholder="填写 CPR 目录中的原名"/></label>
        </div>
        <div class="choices">
          <ZCheckbox v-for="a in accounts" :key="a.id" :aria-label="'模型 '+(i+2)+' 使用 '+accountLabel(a,accounts)" :model-value="m.accountIds.includes(a.id)"
            @update:model-value="toggle(m.accountIds,a.id,$event)"><template #label>{{accountLabel(a,accounts)}}</template></ZCheckbox>
        </div>
      </div>
      <p class="warn" v-if="unassigned.length">{{unassigned.length}} 个公益账号未分配模型，仍与自有池隔离。</p>
    </template>
  </section>
</template>
<style scoped>
.routes p,.fields{margin-top:10px}
.route-setting{margin-top:14px;padding:14px 14px 1px;background:var(--panel);border:1px solid var(--edge);border-radius:8px}
</style>
