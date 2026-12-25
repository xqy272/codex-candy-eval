<script setup lang="ts">
import { ZButton, ZInput, ZTag } from '@codex-proxy/ui'
import { RefreshCw, Save } from '@lucide/vue'
import { addSite, standard, inherited } from './presets'
import Protection from './Protection.vue'
import Models from './Models.vue'
import Checkins from './Checkins.vue'
import Quotas from './Quotas.vue'
import { computed, onMounted, ref, watch } from 'vue'
import Picker from './Picker.vue'
import { issue, post, type Snapshot, type Config } from './data'

const embedded=window.parent!==window
const saved=ref<Snapshot>()
const form=ref<Config>()
const busy=ref(false)
const error=ref('')
const receipt=ref('')
const confirmReload=ref(false)
const advanced=ref(false)
const dirty=computed(()=>JSON.stringify(form.value)!==JSON.stringify(saved.value?.config))
const problem=computed(()=>form.value&&saved.value?issue(form.value,saved.value):'')
const inactive=computed(()=>!saved.value?.accounts.some(a=>a.enabled&&form.value?.accountIds.includes(a.id)))
const allPaused=computed(()=>{
  const c=form.value
  return !!c?.accountIds.length && c.accountIds.every(id=>c.limits?.sites.some(s=>s.paused&&s.accounts.includes(id)))
})
const state=computed(()=>{
  if (!saved.value) return '正在读取'
  if (dirty.value) return '尚未保存'
  if (problem.value) return '待配置'
  if(allPaused.value)return '全部站点已暂停'
  return inactive.value?'等待启用账号':'已配置'
})
function accept(s:Snapshot){
  s.config.limits ??= {sites:[]}
  if(!s.config.accountIds.length && s.version==null && inherited(s.config.limits))Object.assign(s.config.limits,standard.request)
  saved.value=s
  form.value=JSON.parse(JSON.stringify(s.config))
  confirmReload.value=false
  advanced.value=!!problem.value && (problem.value.includes('ID')||problem.value.includes('高级设置'))
}
async function load(force=false){
  if(busy.value)return
  if (dirty.value && !force) {confirmReload.value=true;return}
  busy.value=true;error.value='';receipt.value=''
  try{accept(await post('snapshot'))}catch(e){error.value=(e as Error).message}
  finally{busy.value=false}
}
async function save(){
  if(busy.value || !form.value || !saved.value || problem.value)return
  busy.value=true;error.value='';receipt.value=''
  try{
    accept(await post('save',{version:saved.value.version,config:form.value}))
    receipt.value=allPaused.value?'已保存。全部站点已暂停，公益请求将被拒绝。':inactive.value?'设置已保存。请在 CPR 启用公益账号。':'已保存。刷新 Codex 模型列表后即可选择。'
  }catch(e){error.value=(e as Error).message}
  finally{busy.value=false}
}
function selectAccounts(ids:string[]){
  const c=form.value, s=saved.value
  if(!c?.limits || !s)return
  const limits=c.limits
  for(const site of limits.sites)site.accounts=site.accounts.filter(id=>ids.includes(id))
  limits.sites=limits.sites.filter(site=>site.accounts.length)
  for(const id of ids)if(!c.accountIds.includes(id))addSite(limits,s,id)
  if(c.primaryAccountIds)c.primaryAccountIds=c.primaryAccountIds.filter(id=>ids.includes(id))
  for(const model of c.extraModels??[])model.accountIds=model.accountIds.filter(id=>ids.includes(id))
  c.accountIds=ids
}
watch(form,()=>{error.value='';confirmReload.value=false},{deep:true,flush:'sync'})
onMounted(()=>load())
</script>
<template>
 <main :class="{embedded}">
  <header class="line">
    <div class="heading">
      <h1>分流状态</h1><ZTag v-if="saved" size="small">{{state}}</ZTag>
    </div>
    <ZButton :disabled="busy" @click="load()"><RefreshCw :size="15"/>刷新列表</ZButton>
  </header>
  <div v-if="confirmReload" class="notice line" role="alert">刷新将丢弃未保存的修改。
    <div><ZButton @click="confirmReload=false">继续编辑</ZButton> <ZButton @click="load(true)">放弃并刷新</ZButton></div>
  </div>
  <p v-if="!saved" role="status">{{error || '正在读取 CPR 账号和密钥…'}}</p>
  <form v-if="form&&saved" @submit.prevent="save" @input="error='';receipt='';confirmReload=false">
   <fieldset :disabled="busy">
    <Checkins :key="saved.version??0" :snapshot="saved"/>
    <section class="model">
      <label class="field">模型显示名称<ZInput v-model.trim="form.displayName" maxlength="80" placeholder="例如 GPT-6.3 Astra · 公益" /></label>
      <div class="preview">
        <div><span class="route-dot public"></span><b>{{form.displayName||'公益模型'}}</b><span>公益池</span></div>
        <div><span class="route-dot"></span><b>{{form.upstreamModel}} 等原有模型</b><span>自有池</span></div>
      </div>
      <details :open="advanced" @toggle="advanced=($event.target as HTMLDetailsElement).open">
        <summary>高级设置 · 模型 ID</summary>
        <div class="pair">
          <label class="field">公益别名<ZInput v-model.trim="form.alias" maxlength="128" spellcheck="false" /></label>
          <label class="field">上游模型 ID<ZInput v-model.trim="form.upstreamModel" maxlength="128" spellcheck="false" /></label>
        </div>
      </details>
    </section>
    <div class="pair">
      <Picker title="公益账号" kind="account" :items="saved.accounts" :model-value="form.accountIds" @update:model-value="selectAccounts"/>
      <Picker title="客户端密钥" kind="key" :items="saved.keys" v-model="form.clientKeyIds"/>
    </div>
    <Models :form="form" :snapshot="saved"/>
    <Quotas v-if="saved.config.accountIds.length" :key="saved.version??0" :snapshot="saved"/>
    <Protection :form="form" :snapshot="saved"/>
   </fieldset>
   <footer class="line">
     <div aria-live="polite"><p v-if="error" role="alert" class="warn">{{error}}</p>
       <p v-else-if="problem" class="warn">{{problem}}</p>
       <p v-else>{{receipt || (inactive?'所选账号已停用，可以先保存设置。':'')}}</p>
     </div>
     <ZButton type="primary" native-type="submit" :disabled="busy||!!problem||(!dirty&&saved.version!==null)"><Save :size="16"/>{{busy?'处理中…':'保存分流设置'}}</ZButton>
   </footer>
  </form>
 </main>
</template>
