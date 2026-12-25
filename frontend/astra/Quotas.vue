<script setup lang="ts">
import { ref, watch } from 'vue'
import { ZButton } from '@codex-proxy/ui'
import { post, type Snapshot, type Quota, type Outcomes } from './data'
const props=defineProps<{snapshot:Snapshot;accountId:string}>()
const expanded=ref(false)
const value=ref<Quota>()
const outcomes=ref<Outcomes>()
const error=ref('')
const pending=ref(false)
watch(()=>props.snapshot,()=>{
  value.value=undefined
  outcomes.value=undefined
  error.value=''
  expanded.value=false
},{immediate:true})
async function read(history=false){
  if(pending.value)return
  const {accountId,snapshot}=props
  pending.value=true
  expanded.value=true
  error.value=''
  if(history)outcomes.value=undefined
  else value.value=undefined
  try{
    const data=history?await post('outcomes',{accountId}):await post('quota',{accountId})
    if(snapshot!==props.snapshot || accountId!==props.accountId)return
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
  <div class="heading reads">
    <ZButton size="small" :disabled="pending" @click="read()">读取额度</ZButton>
    <ZButton size="small" :disabled="pending" @click="read(true)">近一小时请求</ZButton>
    <button type="button" class="link" v-if="value||outcomes||error" @click="expanded=!expanded">{{expanded?'收起':'查看结果'}}</button>
  </div>
  <div v-if="expanded" class="result" aria-live="polite">
        <p v-if="pending">正在读取 CPR 记录…</p>
        <p v-if="error" class="warn">{{error}}</p>
        <template v-if="outcomes">
          <p>CPR 账本按请求开始时间统计，截止 {{new Date(outcomes.end).toLocaleString()}}</p>
          <p>账本中的成功次数不能证明客户端收到完整输出。流式请求请同时核对结束事件。</p>
          <p class="warn" v-if="!outcomes.complete">仅统计前 16 批，未覆盖全部请求。</p>
          <div class="choices">
            <b>成功 {{outcomes.success}}</b><b>失败 {{outcomes.failed}}</b><b>未完成 {{outcomes.incomplete}}</b>
            <b>取消 {{outcomes.cancelled}}</b><b>进行中 {{outcomes.running}}</b>
          </div>
          <p v-if="outcomes.lastIssue">最近一次失败、取消或未完成的请求开始于 {{new Date(outcomes.lastIssue).toLocaleString()}}</p>
        </template>
        <p v-if="value && value.observed==null">暂无额度数据。CPR 尚无可用观测。</p>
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
</template>
<style scoped>
.result{grid-column:1/-1;background:var(--bg);border-radius:8px;padding:10px 14px}
.line,p{margin:5px 0}
.reads{gap:6px}
</style>
