<script setup lang="ts">
import { ZButton, ZInput } from '@codex-proxy/ui'
import { ExternalLink, Layers } from '@lucide/vue'
import { computed, onUnmounted, ref, watch } from 'vue'
import { accountLabel, credentialLabel, post, type Snapshot, type Checkins, type CheckinAction } from './data'

import { failure, useWaitLabel } from './activity'
import Quotas from './Quotas.vue'
const props=defineProps<{snapshot:Snapshot;dirty:boolean}>()
defineEmits<{configure:[];protect:[accountId?:string]}>()
const waitLabel=useWaitLabel(()=>props.snapshot)
const query=ref('')
const filter=ref('all')
const sites=computed(()=>props.snapshot.config.limits?.sites??[])
const grouped=computed(()=>{
  const {config,activity}=props.snapshot
  const assigned=new Set(sites.value.flatMap(site=>site.accounts))
  const extra=config.accountIds.filter(id=>!assigned.has(id))
  const groups=sites.value.map(site=>({site,name:site.name,ids:site.accounts,event:activity?.find(a=>a.name===site.name)}))
  const all=extra.length?[...groups,{name:'未分站',ids:extra,site:undefined,event:undefined}]:groups
  const q=query.value.trim().toLowerCase()
  return all.map(g=>{
    const members=accounts.value.filter(a=>g.ids.includes(a.id)).map(a=>{
      const models=(config.extraModels??[]).filter(m=>m.accountIds.includes(a.id)).map(m=>m.alias)
      if(!config.primaryAccountIds||config.primaryAccountIds.includes(a.id))models.unshift(config.alias)
      const todo=tracked.value.get(a.id)===false
      const attention=!a.enabled||a.credential!=='ready'||!models.length||!g.site||g.site.paused||!!g.event?.wait||!!failure(g.event)
      const match=[g.name,a.name,a.id,...models].some(v=>v.toLowerCase().includes(q))
      return {a,models,visible:match&&(filter.value==='all'||(filter.value==='todo'?todo:attention))}
    })
    return {...g,members,visible:members.some(row=>row.visible)}
  })
})
const accounts=computed(()=>props.snapshot.accounts.filter(a=>props.snapshot.config.accountIds.includes(a.id)))
const records=ref<Checkins>()
const pending=ref(false)
const error=ref('')
const fallback=ref('')
const removing=ref('')
const tracked=computed(()=>new Map(records.value?.tracked.map(t=>[t.id,t.confirmed])))
const rows=computed(()=>accounts.value.filter(a=>tracked.value.has(a.id)))
const remaining=computed(()=>rows.value.filter(a=>!tracked.value.get(a.id)).length)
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
    if(action==='confirm' && filter.value==='todo' && !result.tracked.some(t=>!t.confirmed))filter.value='all'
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
watch(()=>props.snapshot,()=>{reset();error.value='';removing.value='';refresh()},{immediate:true})
function onReturn(){
  if(document.visibilityState==='visible')refresh()
}
document.addEventListener('visibilitychange',onReturn)
onUnmounted(()=>{reset();document.removeEventListener('visibilitychange',onReturn)})
</script>
<template>
  <div class="overview">
    <p v-if="dirty" class="notice">此处显示已保存的账号和策略。签到记录会单独保存。</p>
    <div class="line title">
      <h2>{{sites.length}} 个站点 · {{accounts.length}} 个账号</h2>
      <button class="link" type="button" @click="$emit('configure')">管理账号与模型</button>
    </div>
    <div class="line tools" v-if="accounts.length">
      <ZInput type="search" v-model="query" aria-label="搜索站点、账号或别名" placeholder="搜索站点、账号或别名" clearable/>
      <div class="heading filters">
        <button v-for="[id,name] in [['all','全部'],['attention','需关注'],['todo','待确认 '+remaining]]" :key="id" type="button" :aria-pressed="filter===id" @click="filter=id">{{name}}</button>
      </div>
    </div>
    <div class="line daily">
      <div><b>星驰签到</b> <span aria-live="polite" :class="remaining?'warn':'done'">{{error?'记录待刷新':pending&&!records?'读取中…':rows.length?(remaining?'今日待确认 '+remaining+' / '+rows.length:'今日已全部手动确认'):'未开启提醒'}}</span>
        <p>官网签到后手动确认。北京时间零点重置，管理员共享。</p>
      </div>
      <div class="heading">
        <ZButton size="small" @click="visit('login')">官网登录 <ExternalLink :size="13"/></ZButton>
        <ZButton size="small" @click="visit('dashboard')">前往签到 <ExternalLink :size="13"/></ZButton>
        <button v-if="accounts.length" type="button" class="link" :disabled="pending" @click="refresh()">刷新签到记录</button>
      </div>
      <p v-if="fallback" role="status">请复制网址到浏览器打开 <code>{{fallback}}</code></p>
      <p v-if="error" role="alert" class="warn">{{error}}</p>
    </div>
    <p v-if="!accounts.length" class="empty">请在 CPR 添加 API Key 账号，再到分流设置选择账号和密钥。</p>
    <p v-else-if="!grouped.some(g=>g.visible)" class="empty">没有符合条件的账号。<button class="link" type="button" @click="query='';filter='all'">清除筛选</button></p>
    <section v-for="g in grouped" :key="g.site?'site:'+g.name:'unassigned'" v-show="g.visible" :aria-label="g.name" class="station">
      <div class="line station-head">
        <div class="heading"><Layers :size="16"/><h2>{{g.name}}</h2>
          <span v-if="!g.site" class="warn">尚无站点保护</span>
          <span v-else-if="g.site.paused" class="warn">已暂停</span>
          <span v-else>每分钟 {{g.site.perMinute||'不限'}} · 间隔 {{g.site.intervalSeconds}} 秒 · {{g.site.noFailover?'不接收失败转入':'允许失败转入'}}</span>
        </div>
        <button type="button" class="link" @click="$emit('protect',g.site?g.ids[0]:undefined)">管理保护策略</button>
      </div>
      <div v-if="g.event?.wait||failure(g.event)" class="heading incident">
        <span v-if="g.event?.wait">{{waitLabel(g.event)}}</span><span>{{failure(g.event)}}</span>
      </div>
      <div v-for="{a,models,visible} in g.members" v-show="visible" :key="a.id" role="group" :aria-label="accountLabel(a,accounts)" class="account">
        <div><strong>{{accountLabel(a,accounts)}}</strong>
          <p :class="{warn:!a.enabled||a.credential!=='ready'}">CPR {{a.enabled?'已启用':'已停用'}} · {{credentialLabel(a)}}</p>
          <p>{{models.join(' · ')||'未分配模型'}}</p>
        </div>
        <div v-if="records" class="heading actions">
          <template v-if="tracked.has(a.id)">
            <span v-if="tracked.get(a.id)" class="done">今日已手动确认</span>
            <span v-else class="warn">待确认</span>
            <ZButton size="small" :disabled="pending" @click="refresh(tracked.get(a.id)?'undo':'confirm',a.id)">{{tracked.get(a.id)?'撤销确认':'我已签到'}}</ZButton>
            <button class="link" type="button" :disabled="pending" @click="removing=a.id">移除提醒</button>
          </template>
          <button v-else type="button" class="link" :disabled="pending" @click="refresh('track',a.id)">加入星驰提醒</button>
        </div>
        <div v-else>{{pending?'读取中…':'签到状态未知'}}</div>
        <Quotas :account-id="a.id" :snapshot="snapshot"/>
        <div v-if="removing===a.id" class="line confirm">
          <p>清除此账号的签到记录并移除提醒？分流设置会保留。</p>
          <div class="heading"><ZButton @click="removing=''">取消</ZButton><ZButton :disabled="pending" @click="refresh('remove',a.id)">确认移除</ZButton></div>
        </div>
      </div>
    </section>
    <p v-if="accounts.length" class="footnote">额度和请求只读取 CPR 历史记录。加入提醒前请核对星驰账号，网页身份由浏览器决定。</p>
  </div>
</template>
<style scoped>
.title{margin:20px 0 14px}
.tools{display:grid;grid-template-columns:minmax(0,380px) auto;margin-bottom:16px}
.filters{gap:3px}
.filters button{padding:6px 10px;border-radius:6px}
.daily,.station{background:var(--panel);border:1px solid var(--edge);border-radius:10px;padding:0;margin-bottom:14px}
.daily{padding:14px 16px;background:var(--tint)}
.daily span{font-size:13px;margin-left:6px}
.daily p,.account p{margin-top:4px}
.station-head{padding:12px 16px;background:color-mix(in srgb,var(--fg) 3%,transparent)}
.station-head span,.footnote{font-size:13px;color:var(--muted)}
.incident,.confirm{color:var(--warn);padding:8px 16px;background:color-mix(in srgb,var(--warn) 8%,transparent)}
.account{display:grid;align-items:center;gap:12px;grid-template-columns:minmax(0,1fr) minmax(0,1fr) auto;padding:16px;border-top:1px solid var(--edge)}
.done{color:var(--good);font-size:13px}
.actions{gap:8px}
.confirm{grid-column:1/-1}
.empty{padding:24px 0;text-align:center}
code{user-select:all}
@media(max-width:780px){
  .tools,.account{grid-template-columns:minmax(0,1fr)}
  .account,.station-head,.daily{padding:12px}
  .filters button{padding:6px 8px}
}
</style>
