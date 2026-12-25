<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import { ZButton, ZCheckbox, ZInput, ZInputNumber, ZTag } from '@codex-proxy/ui'
import { Plus, Trash2 } from '@lucide/vue'
import { addSite, currentPreset, inherited, presets, sitePreset, standard } from './presets'
import { accountLabel, type Activity, type Config, type Snapshot, type Site } from './data'
const props=defineProps<{form:Config;snapshot:Snapshot}>()
const limits=computed(()=>props.form.limits!)
const selected=computed(()=>props.snapshot.accounts.filter(a=>props.form.accountIds.includes(a.id)))
const caps=[
  ['retries','最多重试次数',0,31,1],
  ['rotations','最多换号次数',0,31,1],
  ['queueSeconds','账号排队上限（秒）',1,120,15],
  ['recoverySeconds','首次失败后恢复时限（秒）',0,120,10],
  ['retryAfterSeconds','单次 Retry-After 上限（秒）',0,4294967295,30],
] as const
const fields=[
  ['intervalSeconds','启动间隔（秒）',3600],
  ['perMinute','每分钟最多启动',600],
  ['cooldownSeconds','冷却时间（秒）',86400],
  ['failureThreshold','每分钟 5xx 冷却阈值（次）',100]
] as const
const free=computed(()=>selected.value.filter(a=>!limits.value.sites.some(s=>s.accounts.includes(a.id))))
const active=computed(()=>currentPreset(limits.value))
function apply(p:typeof standard){
  const l=limits.value
  Object.assign(l,p.request)
  for(const site of l.sites)Object.assign(site,p.site)
  for(const a of free.value)addSite(l,props.snapshot,a.id)
}
function inherit(){
  props.form.limits={sites:limits.value.sites}
}
function transfer(id:string,value:string){
  if(value==='new')addSite(limits.value,props.snapshot,id)
  const sites=limits.value.sites
  move(id,sites[value==='new'?sites.length-1:Number(value)])
}
function move(id:string,to:Site){
  for(const s of limits.value.sites)s.accounts=s.accounts.filter(a=>a!==id)
  to.accounts.push(id)
  limits.value.sites=limits.value.sites.filter(s=>s.accounts.length)
}
const reasons:Record<string,string>={
  quota_exhausted:'额度耗尽',rate_limited:'请求频率受限',unauthorized:'凭据无效',
  permission_denied:'访问受限',invalid_request:'请求参数错误',unsupported:'不支持所需能力',
  message_too_big:'请求过大',upstream_capacity_unavailable:'上游容量不足',
  protocol:'上游协议异常',cancelled:'请求取消',continuation_recovery_required:'需重建续接',
  timeout:'请求超时',transport:'连接失败',unavailable:'服务暂不可用'
}
function reason(event:Activity){
  if(event.reason && Object.hasOwn(reasons,event.reason))return reasons[event.reason]
  const status=event.status??0
  if(status===429)return '请求受限，原因未确认'
  if(status===401||status===403)return '认证或权限受限'
  if(status===402)return '支付或额度受限'
  if(status>=500)return '上游服务异常'
  return '请求被拒绝'
}
const readAt=ref(Date.now())
const elapsed=ref(0)
let timer:number|undefined
watch(()=>props.snapshot,s=>{
  window.clearInterval(timer)
  readAt.value=Date.now()
  elapsed.value=0
  const maxWait=Math.max(0,...(s.activity??[]).map(a=>a.wait))
  if(maxWait)timer=window.setInterval(()=>{
    elapsed.value=Math.max(0,Math.floor((Date.now()-readAt.value)/1000))
    if(elapsed.value>=maxWait)window.clearInterval(timer)
  },1000)
},{immediate:true})
onUnmounted(()=>window.clearInterval(timer))
function waitLabel(event?:Activity){
  if(!event?.wait)return ''
  const left=event.wait-elapsed.value
  if(left<=0)return '预计等待已结束，请刷新列表核对状态'
  const until=new Date(readAt.value+event.wait*1000).toLocaleTimeString()
  return (event.cooling?'冷却':'间隔或次数限制')+' · 剩余 '+left+' 秒 · 预计 '+until+' 结束'
}
function member(id:string){
  const item=selected.value.find(a=>a.id===id)
  return item?accountLabel(item,selected.value):'已失效'
}
function activity(s:Site){
  const saved=props.snapshot.config.limits?.sites.find(site=>site.name===s.name)
  if(!saved || saved.accounts.length!==s.accounts.length || !s.accounts.every(id=>saved.accounts.includes(id)))return
  return props.snapshot.activity?.find(a=>a.name===s.name)
}
function failure(event?:Activity){
  if(!event?.status && !event?.reason)return ''
  const status=event.status && event.status>=400?' '+event.status:''
  return '最近错误'+status+' · '+reason(event)
}
function enabledCount(s:Site){return selected.value.filter(a=>a.enabled && s.accounts.includes(a.id)).length}
</script>
<template>
  <section class="policy">
    <h2>公益保护策略</h2>
    <div class="choices">
      <ZButton v-for="p in presets" :key="p.name" size="small"
        :aria-pressed="active===p && !free.length && limits.sites.every(s=>sitePreset(s)===p)"
        @click="apply(p)">{{p.name}}</ZButton>
      <ZButton size="small" :aria-pressed="inherited(limits)" @click="inherit">重试与排队继承 CPR</ZButton>
    </div>
    <p>预设会更新全部站点及重试参数，保留分组。保存后生效。</p>
    <p v-if="free.length" class="warn">{{free.length}} 个账号尚无站点保护。选择预设可补齐。</p>
    <p v-if="selected.length && inherited(limits)">当前沿用 CPR 的重试与排队设置。</p>
    <p v-else-if="!selected.length && inherited(limits)">已选择继承 CPR，新站点仍使用标准保护。</p>
    <p v-else>{{active?.name || '自定义'}} · 重试 {{limits.retries??'继承'}} · 换号 {{limits.rotations??'继承'}} · 排队 {{limits.queueSeconds==null?'继承':limits.queueSeconds+' 秒'}} · 恢复时限 {{limits.recoverySeconds==null?'未设置':limits.recoverySeconds+' 秒'}}</p>
    <details :open="!!limits.sites.length">
      <summary>站点保护 · {{limits.sites.length}} 个站点</summary>
      <article v-for="(site,i) in limits.sites" :key="i">
        <div class="line">
          <ZInput v-model.trim="site.name" aria-label="站点名称" maxlength="40" placeholder="站点名称" />
          <ZButton :disabled="site.paused" size="small" variant="text" title="删除站点规则" aria-label="删除站点规则" @click="limits.sites.splice(i,1)"><Trash2 :size="16"/></ZButton>
        </div>
        <div class="choices">
          <ZButton size="small" @click="site.paused=!site.paused">{{site.paused?'恢复站点':'暂停站点'}}</ZButton>
          <ZTag size="small">CPR 已启用 {{enabledCount(site)}} / {{site.accounts.length}} 个账号</ZTag>
          <span v-if="site.paused" class="warn">暂停后保留公益分组，保存时对新请求生效。</span>
        </div>
        <div v-if="activity(site)" class="choices">
          <ZTag size="small">读取前一分钟 {{activity(site)?.count}} 次</ZTag>
          <ZTag v-if="activity(site)?.wait" size="small">{{waitLabel(activity(site))}}</ZTag>
          <span v-if="failure(activity(site))">{{failure(activity(site))}}</span>
          <span v-if="activity(site)?.errorAge!=null">读取时距上次错误 {{activity(site)?.errorAge}} 秒</span>
        </div>
        <div class="choices">
          <template v-for="id in site.accounts" :key="id">
            <label>{{member(id)}}
              <select v-if="limits.sites.length>1 || site.accounts.length>1" :disabled="site.paused" aria-label="账号所属站点" :value="i"
                @change="transfer(id,($event.target as HTMLSelectElement).value)">
                <option v-for="(target,n) in limits.sites" :key="n" :value="n">{{target.name}}</option>
                <option v-if="site.accounts.length>1" value="new">拆分为独立站点</option>
              </select>
            </label>
          </template>
        </div>
        <div class="choices">
          <ZButton v-for="p in presets" :key="p.name" size="small" :aria-pressed="sitePreset(site)===p"
            @click="Object.assign(site,p.site)">{{p.name}}</ZButton>
          <span v-if="!sitePreset(site)">自定义</span>
        </div>
        <details>
          <summary>站点参数 · 间隔 {{site.intervalSeconds}} 秒 · 每分钟 {{site.perMinute || '不限'}} · 冷却 {{site.cooldownSeconds}} 秒</summary>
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
        </details>
      </article>
      <ZButton :disabled="!free.length" @click="addSite(limits,snapshot,free[0].id)"><Plus :size="16"/>添加站点</ZButton>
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
