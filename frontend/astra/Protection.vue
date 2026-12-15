<script setup lang="ts">
import { computed } from 'vue'
import { ZButton, ZCheckbox, ZInput, ZInputNumber, ZTag } from '@codex-proxy/ui'
import { Plus, Trash2 } from '@lucide/vue'
import type { Config, Snapshot, Site } from './data'
const props=defineProps<{form:Config;snapshot:Snapshot}>()
const limits=computed(()=>props.form.limits!)
const selected=computed(()=>props.snapshot.accounts.filter(a=>props.form.accountIds.includes(a.id)))
const caps=[
  ['retries','最多重试次数',0,31,1],
  ['rotations','最多换号次数',0,31,1],
  ['queueSeconds','账号排队上限（秒）',1,120,15],
  ['retryAfterSeconds','单次 Retry-After 上限（秒）',0,4294967295,30],
] as const
const fields=[
  ['intervalSeconds','启动间隔（秒）',3600],
  ['perMinute','每分钟最多启动',600],
  ['cooldownSeconds','冷却时间（秒）',86400],
  ['failureThreshold','每分钟 5xx 冷却阈值（次）',100]
] as const
function add(){
  const first=selected.value.find(a=>!used(a.id))
  if(!first)return
  limits.value.sites.push({name:first.name.slice(0,40).trim(),accounts:[first.id],intervalSeconds:0,perMinute:0,noFailover:false,cooldownSeconds:0,failureThreshold:0})
}
function used(id:string){return limits.value.sites.some(s=>s.accounts.includes(id))}
function assign(s:Site,id:string,v:boolean){
  s.accounts=v?[...s.accounts,id]:s.accounts.filter(a=>a!==id)
}
function activity(s:Site){return props.snapshot.activity?.find(a=>a.name===s.name)}
</script>
<template>
  <section class="policy">
    <details :open="!!snapshot.config.limits?.sites.length">
      <summary>站点保护 · {{limits.sites.length}} 个站点</summary>
      <article v-for="(site,i) in limits.sites" :key="i">
        <div class="line">
          <ZInput v-model.trim="site.name" aria-label="站点名称" maxlength="40" placeholder="站点名称" />
          <ZButton size="small" variant="text" title="删除站点规则" aria-label="删除站点规则" @click="limits.sites.splice(i,1)"><Trash2 :size="16"/></ZButton>
        </div>
        <div v-if="activity(site)" class="choices">
          <ZTag size="small">近一分钟 {{activity(site)?.count}} 次</ZTag>
          <ZTag v-if="activity(site)?.wait" size="small">{{activity(site)?.cooling?'冷却':'间隔或次数限制'}} · 剩余 {{activity(site)?.wait}} 秒</ZTag>
          <span v-if="activity(site)?.status">最近错误 {{activity(site)?.status}}</span>
        </div>
        <div class="choices">
          <ZCheckbox v-for="a in selected" :key="a.id" :model-value="site.accounts.includes(a.id)"
            :disabled="used(a.id)&&!site.accounts.includes(a.id)" @update:model-value="assign(site,a.id,$event)">
            <template #label>{{a.name}}<span v-if="selected.filter(b=>a.name===b.name).length>1"> · {{a.id.slice(-8)}}</span></template>
          </ZCheckbox>
        </div>
        <div class="fields">
          <div class="field" v-for="[key,label,max] in fields" :key="key">
            {{label}}
            <ZInputNumber v-model="site[key]" :aria-label="label" :min="0" :max="max" :precision="0" />
          </div>
        </div>
        <div class="choices">
          <ZCheckbox v-model="site.noFailover"><template #label>不接收其他账号的失败转移</template></ZCheckbox>
          <span>0 表示关闭该项</span>
        </div>
      </article>
      <ZButton :disabled="!selected.some(a=>!used(a.id))" @click="add"><Plus :size="16"/>添加站点</ZButton>
    </details>
    <details>
      <summary>公益请求重试与排队</summary>
      <div class="fields">
        <div v-for="[key,label,min,max,initial] in caps" :key="key" class="field">
          <ZCheckbox :model-value="limits[key]!=null" @update:model-value="limits[key]=$event?initial:null"><template #label>{{label}}</template></ZCheckbox>
          <ZInputNumber v-if="limits[key]!=null" :model-value="limits[key]!" @update:model-value="limits[key]=$event" :min="min" :max="max" :precision="0" :aria-label="label" />
          <span v-else>继承 CPR</span>
        </div>
      </div>
      <div class="choices">
        <ZCheckbox v-model="limits.noQueueSwitch"><template #label>排队失败时禁止额外换号</template></ZCheckbox>
        <ZCheckbox v-model="limits.shareGuardianLimit"><template #label>Guardian 审批共用账号并发</template></ZCheckbox>
      </div>
    </details>
  </section>
</template>
