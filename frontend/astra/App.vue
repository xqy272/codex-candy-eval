<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import Picker from './Picker.vue'
import { issue, post, type Snapshot, type Config } from './data'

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
const state=computed(()=>{
  if (!saved.value) return '正在读取'
  if (dirty.value) return '尚未保存'
  if (problem.value) return '待配置'
  return inactive.value?'等待启用账号':'已配置'
})
function accept(s:Snapshot){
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
    receipt.value=inactive.value?'设置已保存。请在 CPR 启用公益账号。':'已保存。刷新 Codex 模型列表后即可选择。'
  }catch(e){error.value=(e as Error).message}
  finally{busy.value=false}
}
onMounted(()=>load())
</script>
<template>
 <main>
  <header class="line">
    <div class="heading">
      <svg class="symbol" viewBox="0 0 24 24" aria-hidden="true"><path d="M4 12h4c5 0 3-7 8-7h5m-3-3 3 3-3 3M8 12c5 0 3 7 8 7h5m-3-3 3 3-3 3"/><circle cx="4" cy="12" r="1.8"/></svg>
      <h1>Astra 公益分流</h1><span v-if="saved" class="status" :class="{ready:state==='已配置'}">{{state}}</span>
    </div>
    <button type="button" :disabled="busy" @click="load()">刷新列表</button>
  </header>
  <div v-if="confirmReload" class="notice line" role="alert">刷新将丢弃未保存的修改。
    <div><button @click="confirmReload=false">继续编辑</button> <button @click="load(true)">放弃并刷新</button></div>
  </div>
  <p v-if="!saved" role="status">{{error || '正在读取 CPR 账号和密钥…'}}</p>
  <form v-if="form&&saved" @submit.prevent="save" @input="error='';receipt='';confirmReload=false">
   <fieldset :disabled="busy">
    <section class="model">
      <label class="field">模型显示名称<input type="text" v-model.trim="form.displayName" maxlength="80" placeholder="例如 GPT-6.3 Astra · 公益"></label>
      <div class="preview">
        <div><span class="route-dot public"></span><b>{{form.displayName||'公益模型'}}</b><span>公益池</span></div>
        <div><span class="route-dot"></span><b>{{form.upstreamModel}} 等原有模型</b><span>自有池</span></div>
      </div>
      <details :open="advanced" @toggle="advanced=($event.target as HTMLDetailsElement).open">
        <summary>高级设置 · 模型 ID</summary>
        <div class="pair">
          <label class="field">公益别名<input v-model.trim="form.alias" maxlength="128" spellcheck="false"></label>
          <label class="field">上游模型 ID<input v-model.trim="form.upstreamModel" maxlength="128" spellcheck="false"></label>
        </div>
        <p>别名应避开已有模型。上游模型 ID 需与公益站的模型列表一致。</p>
      </details>
    </section>
    <div class="pair">
      <Picker title="公益账号" kind="account" :items="saved.accounts" v-model="form.accountIds" hint="选择专供公益模型使用的 OpenAI API Key 账号。"/>
      <Picker title="客户端密钥" kind="key" :items="saved.keys" v-model="form.clientKeyIds" hint="只勾选允许调用公益模型的 CPR 密钥。"/>
    </div>
    <p class="note">公益池不可用时，请求会停止。首次配置请先保持公益账号停用，保存后再到 CPR 启用。</p>
   </fieldset>
   <footer class="line">
     <div aria-live="polite"><p v-if="error" role="alert" class="warn">{{error}}</p>
       <p v-else-if="problem" class="warn">{{problem}}</p>
       <p v-else>{{receipt || (inactive?'所选账号已停用，可以先保存设置。':'仅影响新请求，正在进行的请求保持原路由。')}}</p>
     </div>
     <button type="submit" class="primary" :disabled="busy||!!problem||(!dirty&&saved.version!==null)">{{busy?'处理中…':'保存分流设置'}}</button>
   </footer>
  </form>
 </main>
</template>
