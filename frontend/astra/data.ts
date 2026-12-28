export type Item = {id: string; name: string; enabled: boolean; credential?:'ready'|'invalid'|'expired'|'banned'|'unknown'}
export function credentialLabel(a:Item){
  return ({ready:'凭据就绪',invalid:'凭据失效',expired:'凭据过期',banned:'账号被封禁',unknown:'凭据待验证'})[a.credential??'unknown']
}
export function accountLabel(a:Item,all:Item[]){
  const short=a.id.slice(-6)
  const ambiguous=all.some(other=>other.id!==a.id && other.name===a.name && other.id.endsWith(short))
  return a.name+' · '+(ambiguous?a.id:short)
}
export type Site = {paused?:boolean;name:string;accounts:string[];intervalSeconds:number;perMinute:number;noFailover:boolean;cooldownSeconds:number;failureThreshold:number}
export type Limits = {recoverySeconds?:number|null;retries?:number|null;rotations?:number|null;queueSeconds?:number|null;retryAfterSeconds?:number|null;shareGuardianLimit?:boolean;noQueueSwitch?:boolean;sites:Site[]}
export type Activity = {name:string;count:number;wait:number;cooling:boolean;status:number|null;reason?:string|null;errorAge?:number|null}
export type ModelRoute = {alias:string;upstreamModel:string;displayName:string;accountIds:string[]}
export type Quota = {observed:number|null;limited?:boolean;balance?:string|null;unlimited?:boolean;windows?:{seconds:number|null;used:number|null;reset:number|null;limited:boolean}[]}
export type Config = {
  primaryAccountIds?:string[]
  extraModels?:ModelRoute[]
  alias: string
  displayName: string
  upstreamModel: string
  accountIds: string[]
  clientKeyIds: string[]
  limits?: Limits
}
export type Lifecycle = {detached:boolean; stopped:boolean; restoreCount:number}
export type Snapshot = {lifecycle?:Lifecycle|null; version: number | null; config: Config; accounts: Item[]; keys: Item[]; activity?: Activity[]}

export type Outcomes={end:number;complete:boolean;success:number;failed:number;incomplete:number;cancelled:number;running:number;lastIssue:number|null}
export type Checkins={day:number;remaining:number;version:number|null;tracked:{id:string;confirmed:boolean}[]}
export type CheckinAction='track'|'confirm'|'undo'|'remove'
export function post(path:'checkins',data?:{action:CheckinAction;accountId:string;day:number;version:number|null}):Promise<Checkins>
export function post(path:'outcomes',data:{accountId:string}):Promise<Outcomes>
export function post(path:'quota',data:{accountId:string}):Promise<Quota>
export function post(path:'switch',data:{version:number|null;enable:boolean}):Promise<{complete:boolean}>
export function post(path:'snapshot'|'save',data?:unknown):Promise<Snapshot>
export async function post(path: 'switch' | 'snapshot' | 'save' | 'quota' | 'outcomes' | 'checkins', data: unknown = {}): Promise<{complete:boolean}|Snapshot|Quota|Outcomes|Checkins> {
  const bridge = (window as unknown as {
    codexProxyPlugin?: {request: (input: unknown) => Promise<{status:number;body:ArrayBuffer}>}
  }).codexProxyPlugin
  if (!bridge) throw Error('请从 CPR 插件管理打开「公益站管理」。')
  const res = await bridge.request({
    method:'POST', path:'api/'+path, contentType:'application/json',
    body:new TextEncoder().encode(JSON.stringify(data)).buffer,
  }).catch(() => { throw Error(path==='switch'?'切换结果未确认，请刷新列表核对账号和绑定':path==='checkins'?'连接中断，请刷新签到记录后核对。':path==='quota'||path==='outcomes'?'读取失败，请稍后重试。':'连接中断，请重新读取设置，核对是否已保存。') })
  const value = JSON.parse(new TextDecoder().decode(res.body))
  if (res.status!==200) throw Error(value.error || '未能读取分流设置，请稍后重试。')
  return value
}

export function issue(c: Config, s: Snapshot): string {
  if (!c.displayName.trim()) return '请输入模型显示名称。'
  const valid = /^(?!__|sk[-_])[a-zA-Z0-9._-]{1,128}$/
  if (!valid.test(c.alias) || !valid.test(c.upstreamModel))
    return '展开高级设置，模型 ID 只能包含英文字母、数字、点、短横线和下划线。'
  if (c.alias.toLowerCase() === c.upstreamModel.toLowerCase()) return '公益别名和上游模型 ID 必须不同。'
  if (c.accountIds.some(id => !s.accounts.some(a=>a.id===id))) return '请取消勾选已找不到的账号，再选择公益账号。'
  if (s.accounts.some(a=>a.enabled && s.config.accountIds.includes(a.id) && !c.accountIds.includes(a.id)))
    return '请在 CPR 账号管理中停用要移出的公益账号，再刷新列表。'
  if (!c.accountIds.length) return '请选择至少一个公益账号。'
  if (c.clientKeyIds.some(id => !s.keys.some(k=>k.id===id && k.enabled))) return '请移除已停用或找不到的密钥，再选择可用密钥。'
  if (!c.clientKeyIds.length) return '请选择至少一把可用的客户端密钥。'
  if (Math.max(c.clientKeyIds.length,c.accountIds.length)>128) return '账号和密钥分别最多选择 128 项。'
  const routes=[{...c,accountIds:c.primaryAccountIds??c.accountIds},...(c.extraModels??[])]
  const aliases=new Set<string>()
  for(const route of routes){
    if(!route.displayName.trim()||!valid.test(route.alias)||!valid.test(route.upstreamModel))return '请补齐模型名称、公益别名和上游模型 ID。'
    if(aliases.has(route.alias.toLowerCase())||routes.some(r=>r.upstreamModel.toLowerCase()===route.alias.toLowerCase()))return '公益别名不能重复或与任一上游模型 ID 相同。'
    aliases.add(route.alias.toLowerCase())
    if(!route.accountIds.length || route.accountIds.some(id=>!c.accountIds.includes(id)))return '请为每个模型选择至少一个公益账号。'
  }
  const names = new Set<string>()
  for(const site of c.limits?.sites??[]){
    if (!site.name.trim() || names.has(site.name.trim())) return '请填写不重复的站点名称。'
    names.add(site.name.trim())
    if (!site.accounts.length || site.accounts.some(id=>!c.accountIds.includes(id))) return '请为每个站点分配已选的公益账号，或移除空站点。'
    if(site.failureThreshold && !site.cooldownSeconds) return '设置失败阈值时需填写冷却秒数。'
  }
  return ''
}
