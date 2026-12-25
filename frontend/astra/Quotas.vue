<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ZButton } from '@codex-proxy/ui'
import { accountLabel, credentialLabel, post, type Snapshot, type Quota, type Outcomes } from './data'
const props=defineProps<{snapshot:Snapshot}>()
const accounts=computed(()=>props.snapshot.accounts.filter(a=>props.snapshot.config.accountIds.includes(a.id)))
const selected=ref('')
const value=ref<Quota>()
const outcomes=ref<Outcomes>()
const error=ref('')
const pending=ref(false)
watch(()=>props.snapshot,()=>{
  value.value=undefined
  outcomes.value=undefined
  error.value=''
  selected.value=accounts.value[0]?.id??''
},{immediate:true})
async function read(history=false){
  if(!selected.value || pending.value)return
  const accountId=selected.value
  const snapshot=props.snapshot
  pending.value=true
  value.value=undefined
  outcomes.value=undefined
  error.value=''
  try{
    const data=history?await post('outcomes',{accountId}):await post('quota',{accountId})
    if(snapshot!==props.snapshot || selected.value!==accountId)return
    if('end' in data)outcomes.value=data
    else value.value=data
  }catch(e){if(snapshot===props.snapshot)error.value=(e as Error).message}
  finally{pending.value=false}
}
function duration(seconds:number|null){
  if(!seconds)return '用量窗口'
  if(seconds%86400===0)return seconds/86400+' 天'
  if(seconds%3600===0)return seconds/3600+' 小时'
  return seconds%60===0?seconds/60+' 分钟':seconds+' 秒'
}
</script>
<template>
  <section v-if="accounts.length">
    <details>
      <summary>账号额度 · CPR 快照与请求结果</summary>
      <div class="choices">
        <select v-model="selected" aria-label="查看额度的账号" :disabled="pending" @change="value=undefined;outcomes=undefined;error=''">
          <option v-for="a in accounts" :key="a.id" :value="a.id">{{accountLabel(a,accounts)}}</option>
        </select>
        <ZButton size="small" :disabled="pending" @click="read()">{{pending?'读取中…':'读取额度'}}</ZButton>
        <ZButton size="small" :disabled="pending" @click="read(true)">近一小时请求</ZButton>
      </div>
      <p v-for="a in accounts.filter(a=>a.id===selected)" :key="a.id">CPR {{a.enabled?'已启用':'已停用'}} · {{credentialLabel(a)}}</p>
      <p>只读已保存公益账号的历史观测，不会向站点发起请求。</p>
      <div aria-live="polite">
        <p v-if="error" class="warn">{{error}}</p>
        <template v-else-if="outcomes">
          <p>CPR 账本按请求开始时间统计，截止 {{new Date(outcomes.end).toLocaleString()}}</p>
          <p>账本中的成功次数不能证明客户端收到完整输出。流式请求请同时核对结束事件。</p>
          <p class="warn" v-if="!outcomes.complete">仅统计前 16 批，未覆盖全部请求。</p>
          <div class="choices">
            <b>成功 {{outcomes.success}}</b><b>失败 {{outcomes.failed}}</b><b>未完成 {{outcomes.incomplete}}</b>
            <b>取消 {{outcomes.cancelled}}</b><b>进行中 {{outcomes.running}}</b>
          </div>
          <p v-if="outcomes.lastIssue">最近一次失败、取消或未完成的请求开始于 {{new Date(outcomes.lastIssue).toLocaleString()}}</p>
        </template>
        <p v-else-if="value && value.observed==null">暂无额度数据。CPR 尚无可用观测。</p>
        <template v-else-if="value?.observed!=null">
          <p>观测于 {{new Date(value.observed).toLocaleString()}} {{value.limited?'· 已达到限制':''}}</p>
          <b v-if="value.unlimited">点数不限</b>
          <b v-else-if="value.balance!=null">剩余点数 {{value.balance}}</b>
          <div v-for="(w,i) in value.windows" :key="i" class="line">
            <span>{{duration(w.seconds)}} · {{w.used==null?'用量未知':'已用 '+w.used+'%'}} {{w.limited?'· 已达限额':''}}</span>
            <span v-if="w.reset!=null">重置于 {{new Date(w.reset).toLocaleString()}}</span>
          </div>
          <p v-if="!value.windows?.length && !value.unlimited && value.balance==null">无窗口或点数明细。</p>
        </template>
      </div>
    </details>
  </section>
</template>
<style scoped>
details{padding:0;border:0}
summary{font-weight:600;color:var(--fg);font-size:15px}
select{font:inherit;color:inherit;background:var(--panel);border:1px solid var(--edge);border-radius:6px;padding:6px;max-width:100%}
.line,p{margin:8px 0}
</style>
