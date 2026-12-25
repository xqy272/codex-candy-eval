<script setup lang="ts">
import { ZButton } from '@codex-proxy/ui'
import { ExternalLink } from '@lucide/vue'
import { computed, onUnmounted, ref, watch } from 'vue'
import { accountLabel, credentialLabel, post, type Snapshot, type Checkins, type CheckinAction } from './data'

const props=defineProps<{snapshot:Snapshot}>()
const accounts=computed(()=>props.snapshot.accounts.filter(a=>props.snapshot.config.accountIds.includes(a.id)))
const records=ref<Checkins>()
const pending=ref(false)
const error=ref('')
const fallback=ref('')
const removing=ref('')
const selected=ref('')
const tracked=computed(()=>new Map(records.value?.tracked.map(t=>[t.id,t.confirmed])))
const rows=computed(()=>accounts.value.filter(a=>tracked.value.has(a.id)))
const choices=computed(()=>accounts.value.filter(a=>!tracked.value.has(a.id)))
const remaining=computed(()=>rows.value.filter(a=>!tracked.value.get(a.id)).length)
watch(choices,list=>{if(!list.some(a=>a.id===selected.value))selected.value=list[0]?.id??''},{immediate:true})

async function visit(page:'login'|'dashboard'){
  const url='https://xingchiapi.com/'+page
  const bridge=(window as unknown as {codexProxyPlugin?:{openExternal?:(url:string)=>Promise<void>}}).codexProxyPlugin
  fallback.value=''
  if(typeof bridge?.openExternal!=='function'){fallback.value=url;return}
  try{await bridge.openExternal(url)}catch{fallback.value=url}
}

let timer:number|undefined
let generation=0
async function refresh(action?:CheckinAction,accountId=''){
  if(pending.value || !accounts.value.length)return
  const current=records.value
  if(action && !current)return
  const request=++generation
  pending.value=true
  error.value=''
  window.clearTimeout(timer)
  try{
    const result=await post('checkins',action&&current?{action,accountId,day:current.day,version:current.version}:undefined)
    if(request!==generation)return
    records.value=result
    removing.value=''
    timer=window.setTimeout(()=>refresh(),result.remaining*1000+250)
  }catch(e){
    if(request===generation){records.value=undefined;error.value=(e as Error).message}
  }finally{if(request===generation)pending.value=false}
}
function reset(){
  generation++
  window.clearTimeout(timer)
  pending.value=false
  records.value=undefined
}
watch(()=>props.snapshot,()=>{reset();refresh()},{immediate:true})
function onReturn(){
  if(document.visibilityState==='visible')refresh()
}
document.addEventListener('visibilitychange',onReturn)
onUnmounted(()=>{reset();document.removeEventListener('visibilitychange',onReturn)})
</script>
<template>
  <details class="daily policy">
    <summary>星驰 · 登录与签到 <span v-if="rows.length" aria-live="polite">{{remaining?'今日待确认 '+remaining+' / '+rows.length:'今日已全部手动确认'}}</span><span v-else-if="error">记录待刷新</span></summary>
    <div class="choices visit">
      <ZButton @click="visit('login')">官网登录 <ExternalLink :size="14"/></ZButton>
      <ZButton @click="visit('dashboard')">前往星驰控制台签到 <ExternalLink :size="14"/></ZButton>
    </div>
    <p v-if="fallback" role="status">请复制网址到浏览器打开 <code>{{fallback}}</code></p>
    <p>在官网核对当前账号并签到，再回来点「我已签到」。切换 CPR 账号不会切换网页登录身份。</p>
    <p v-if="!accounts.length">先在 CPR 添加星驰 API Key 账号，再选为公益账号并保存，即可开启每日提醒。</p>
    <template v-else>
      <div class="line"><p>北京时间零点重置。记录立即保存，实例管理员共享。</p>
        <ZButton :disabled="pending" @click="refresh()">刷新签到记录</ZButton>
      </div>
      <p v-if="error" role="alert" class="warn">{{error}}</p>
      <div v-if="records && choices.length" class="choices">
        <select v-model="selected" aria-label="选择星驰账号">
          <option v-for="a in choices" :key="a.id" :value="a.id">{{accountLabel(a,accounts)}}</option>
        </select>
        <ZButton :disabled="pending||!selected" @click="refresh('track',selected)">加入每日提醒</ZButton>
      </div>
      <div v-for="a in rows" :key="a.id" class="line daily-row" role="group" :aria-label="accountLabel(a,accounts)+' 签到记录'">
        <div>
          <b>{{accountLabel(a,accounts)}}</b>
          <p>CPR {{a.enabled?'已启用':'已停用'}} · {{credentialLabel(a)}}</p>
          <strong :class="tracked.get(a.id)?'done':'warn'">{{tracked.get(a.id)?'今日已手动确认':'待确认'}}</strong>
        </div>
        <div class="heading">
          <ZButton v-if="tracked.get(a.id)" :disabled="pending" @click="refresh('undo',a.id)">撤销确认</ZButton>
          <ZButton v-else :disabled="pending" @click="refresh('confirm',a.id)">我已签到</ZButton>
          <ZButton v-if="removing!==a.id" :disabled="pending" @click="removing=a.id">移除提醒</ZButton>
        </div>
        <div v-if="removing===a.id" class="line confirm">
          <p>移除会清除该账号的签到记录，保留分流设置。</p>
          <div class="heading">
            <ZButton @click="removing=''">取消</ZButton>
            <ZButton :disabled="pending" @click="refresh('remove',a.id)">确认移除</ZButton>
          </div>
        </div>
      </div>
    </template>
  </details>
</template>
<style scoped>
.daily{padding:12px 0;border-bottom:1px solid var(--edge)}
.daily summary span{color:var(--brand);margin-left:8px}
.daily-row{border-top:1px solid var(--edge);padding:10px 0}
.daily-row p{margin:2px 0}
.daily .done{color:var(--good)}
.daily .confirm{width:100%;background:var(--tint);padding:10px}
@media(max-width:380px){
  .visit{display:grid;gap:6px}
  .daily summary span{display:block;margin-left:0}
}
.daily code{user-select:all}
</style>
