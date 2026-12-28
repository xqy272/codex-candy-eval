<script setup lang="ts">
import { ZButton, ZInput, ZTag } from '@codex-proxy/ui'
import { RefreshCw, Save, LayoutList, SlidersHorizontal, ShieldCheck } from '@lucide/vue'
import { addSite, standard, inherited } from './presets'
import Protection from './Protection.vue'
import Models from './Models.vue'
import Overview from './Overview.vue'
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import Picker from './Picker.vue'
import { issue, post, type Snapshot, type Config } from './data'

const embedded=window.parent!==window
const pages=[
  {key:'overview',name:'站点概览',icon:LayoutList},
  {key:'routing',name:'分流设置',icon:SlidersHorizontal},
  {key:'limits',name:'保护策略',icon:ShieldCheck},
] as const
const page=ref<typeof pages[number]['key']>('routing')
const saved=ref<Snapshot>()
const form=ref<Config>()
const busy=ref(false)
const error=ref('')
const receipt=ref('')
const confirmReload=ref(false)
const switching=ref(false)
const confirmation=ref<'exit'|'enable'>()
const lifecycle=computed(()=>saved.value?.lifecycle)
const exited=computed(()=>lifecycle.value?.detached && lifecycle.value.stopped)
const runningCount=computed(()=>saved.value?.accounts.filter(a=>a.enabled && saved.value?.config.accountIds.includes(a.id)).length)
async function switchRouting(){
  const current=saved.value
  if(!current || !confirmation.value || dirty.value || busy.value)return
  const enable=confirmation.value==='enable'
  confirmation.value=undefined
  busy.value=switching.value=true
  error.value=receipt.value=''
  try{
    const input={enable,version:current.version}
    await post('switch',input)
    accept(await post('snapshot'))
    if(enable ? !!lifecycle.value : !exited.value)throw Error('切换尚未完成，请核对账号和绑定')
    receipt.value=enable?'已恢复原绑定和账号状态，请刷新模型列表':'已退出公益分流，请刷新模型列表'
  }catch(e){
    try{accept(await post('snapshot'))}catch{ /* 保留切换错误 */ }
    error.value=(e as Error).message
  }finally{busy.value=switching.value=false}
}
const advanced=ref(false)
const confirmDiscard=ref(false)
const protection=ref<InstanceType<typeof Protection>>()
async function showSite(id?:string){
  page.value='limits'
  await nextTick()
  if(id)protection.value?.focusSite(id)
}
function discard(){
  if(!saved.value||busy.value)return
  form.value=JSON.parse(JSON.stringify(saved.value.config))
  confirmDiscard.value=false
}
const dirty=computed(()=>JSON.stringify(form.value)!==JSON.stringify(saved.value?.config))
const problem=computed(()=>form.value&&saved.value?issue(form.value,saved.value):'')
const inactive=computed(()=>!saved.value?.accounts.some(a=>a.enabled&&form.value?.accountIds.includes(a.id)))
const allPaused=computed(()=>{
  const c=form.value
  return !!c?.accountIds.length && c.accountIds.every(id=>c.limits?.sites.some(s=>s.paused&&s.accounts.includes(id)))
})
const state=computed(()=>{
  if (!saved.value) return '正在读取'
  if(switching.value)return '切换中'
  if(exited.value)return '已退出'
  if(lifecycle.value)return '切换未完成'
  if (dirty.value) return '尚未保存'
  if (problem.value) return '待配置'
  if(allPaused.value)return '全部站点已暂停'
  return inactive.value?'等待启用账号':'已配置'
})
function accept(s:Snapshot){
  s.config.limits ??= {sites:[]}
  if(!s.config.accountIds.length && s.version==null && inherited(s.config.limits))Object.assign(s.config.limits,standard.request)
  if(!saved.value && s.config.accountIds.length && !issue(s.config,s))page.value='overview'
  confirmation.value=undefined
  saved.value=s
  form.value=JSON.parse(JSON.stringify(s.config))
  confirmReload.value=false
  advanced.value=!!problem.value && (problem.value.includes('ID')||problem.value.includes('高级设置'))
}
async function load(force=false){
  if(busy.value)return
  if (dirty.value && !force) {confirmDiscard.value=false;confirmReload.value=true;return}
  busy.value=true;error.value='';receipt.value=''
  try{accept(await post('snapshot'))}catch(e){error.value=(e as Error).message}
  finally{busy.value=false}
}
async function save(){
  if(lifecycle.value || busy.value || confirmDiscard.value || !form.value || !saved.value || problem.value)return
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
watch(form,()=>{confirmation.value=undefined;confirmDiscard.value=false;error.value='';receipt.value='';confirmReload.value=false},{deep:true,flush:'sync'})
onMounted(()=>load())
</script>
<template>
 <main :class="{embedded}">
  <header class="line">
    <nav aria-label="公益站管理">
      <button v-for="tab in pages" :key="tab.key" type="button" :aria-pressed="page===tab.key" @click="page=tab.key">
        <component :is="tab.icon" :size="16"/>{{tab.name}}
      </button>
    </nav>
    <div class="heading">
    <ZTag v-if="saved" size="small">{{state}}</ZTag>
    <ZButton v-if="saved?.config.accountIds.length && !exited" :disabled="busy||dirty" @click="confirmation='exit'">{{lifecycle?'继续退出':'一键退出'}}</ZButton>
    <ZButton v-if="lifecycle" type="primary" :disabled="busy" @click="confirmation='enable'">一键启用</ZButton>
    <ZButton :disabled="busy" @click="load()"><RefreshCw :size="15"/>刷新列表</ZButton></div>
  </header>
  <div v-if="confirmReload" class="notice line" role="alert">刷新将丢弃未保存的修改。
    <div><ZButton @click="confirmReload=false">继续编辑</ZButton> <ZButton @click="load(true)">放弃并刷新</ZButton></div>
  </div>
  <p v-if="!saved" role="status">{{error || '正在读取 CPR 账号和密钥…'}}</p>
  <template v-if="form&&saved">
   <div v-if="confirmation" class="notice line" role="alert">
     <span v-if="confirmation==='exit'">将停用 {{runningCount}} 个公益账号并移除全部请求绑定，保留设置和签到记录。在途请求可能继续执行</span>
     <span v-else>将恢复原请求绑定，并启用退出前已开启的 {{lifecycle?.restoreCount}} 个公益账号</span>
     <div class="heading">
       <ZButton @click="confirmation=undefined">取消</ZButton>
       <ZButton type="primary" @click="switchRouting">{{confirmation==='exit'?'确认退出':'确认启用'}}</ZButton>
     </div>
   </div>
   <p v-else-if="lifecycle" role="status" class="notice">{{exited?'已移除全部请求绑定，启用前请保持公益账号停用':lifecycle.detached?'绑定已移除，仍有公益账号启用，请继续退出或恢复绑定':'请求绑定仍在，请继续退出或恢复账号'}}</p>
   <Overview v-show="page==='overview'" :snapshot="saved" :dirty="dirty" @configure="page='routing'" @protect="showSite"/>
   <form @submit.prevent="save">
   <fieldset :disabled="busy||!!lifecycle">
    <div v-show="page==='routing'">
      <h2>账号与访问权限</h2>
      <p>选中公益账号并指定可用的客户端密钥。新账号建议先在 CPR 停用，保存后再启用。</p>
      <div class="pair">
        <Picker title="公益账号" kind="account" :items="saved.accounts" :model-value="form.accountIds" @update:model-value="selectAccounts"/>
        <Picker title="客户端密钥" kind="key" :items="saved.keys" v-model="form.clientKeyIds"/>
      </div>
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
    <Models :form="form" :snapshot="saved"/>
    </div>
    <Protection ref="protection" v-show="page==='limits'" :form="form" :snapshot="saved"/>
   </fieldset>
   <footer v-if="(!lifecycle && page!=='overview')||dirty||error||receipt" class="line">
     <div aria-live="polite"><p v-if="error" role="alert" class="warn">{{error}}</p>
       <p v-else-if="problem&&!lifecycle" class="warn">{{problem}}</p>
       <p v-else>{{receipt || (dirty?'修改待保存，分流和保护策略将一起生效。':inactive?'所选账号已停用，可以先保存设置。':'')}}</p>
     </div>
     <div class="heading save-actions">
      <template v-if="dirty && confirmDiscard">
        <span>放弃分流和保护策略草稿？</span>
        <ZButton :disabled="busy" @click="confirmDiscard=false">取消放弃</ZButton>
        <ZButton :disabled="busy" @click="discard">确认放弃</ZButton>
      </template>
      <ZButton v-else-if="dirty" :disabled="busy" @click="confirmDiscard=true;confirmReload=false">放弃修改</ZButton>
      <ZButton v-if="!confirmDiscard&&!lifecycle&&!switching" type="primary" native-type="submit" :disabled="busy||!!problem||(!dirty&&saved.version!==null)"><Save :size="16"/>{{busy?'处理中…':'保存分流设置'}}</ZButton>
     </div>
   </footer>
  </form>
  </template>
 </main>
</template>
