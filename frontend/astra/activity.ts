import { onUnmounted, ref, watch } from 'vue'
import type { Activity, Snapshot } from './data'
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
export function useWaitLabel(snapshot:()=>Snapshot){
  const readAt=ref(Date.now())
  const elapsed=ref(0)
  let timer:number|undefined
  watch(snapshot,s=>{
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
  return function waitLabel(event?:Activity){
    if(!event?.wait)return ''
    const left=event.wait-elapsed.value
    if(left<=0)return '预计等待已结束，请刷新列表核对状态'
    const until=new Date(readAt.value+event.wait*1000).toLocaleTimeString()
    return (event.cooling?'冷却':'间隔或次数限制')+' · 剩余 '+left+' 秒 · 预计 '+until+' 结束'
  }
}
export function failure(event?:Activity){
  if(!event?.status && !event?.reason)return ''
  const status=event.status && event.status>=400?' '+event.status:''
  return '最近错误'+status+' · '+reason(event)
}
