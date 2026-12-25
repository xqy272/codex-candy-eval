export type Item = {id: string; name: string; enabled: boolean}
export type Site = {paused?:boolean;name:string;accounts:string[];intervalSeconds:number;perMinute:number;noFailover:boolean;cooldownSeconds:number;failureThreshold:number}
export type Limits = {recoverySeconds?:number|null;retries?:number|null;rotations?:number|null;queueSeconds?:number|null;retryAfterSeconds?:number|null;shareGuardianLimit?:boolean;noQueueSwitch?:boolean;sites:Site[]}
export type Activity = {name:string;count:number;wait:number;cooling:boolean;status:number|null;reason?:string|null}
export type Config = {
  alias: string
  displayName: string
  upstreamModel: string
  accountIds: string[]
  clientKeyIds: string[]
  limits?: Limits
}
export type Snapshot = {version: number | null; config: Config; accounts: Item[]; keys: Item[]; activity?: Activity[]}

export async function post(path: 'snapshot' | 'save', data: unknown = {}): Promise<Snapshot> {
  const bridge = (window as unknown as {
    codexProxyPlugin?: {request: (input: unknown) => Promise<{status:number;body:ArrayBuffer}>}
  }).codexProxyPlugin
  if (!bridge) throw Error('请从 CPR 插件管理打开「分流设置」。')
  const res = await bridge.request({
    method:'POST', path:'api/'+path, contentType:'application/json',
    body:new TextEncoder().encode(JSON.stringify(data)).buffer,
  }).catch(() => { throw Error('连接中断，请重新读取设置，核对是否已保存。') })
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
  const names = new Set<string>()
  for(const site of c.limits?.sites??[]){
    if (!site.name.trim() || names.has(site.name.trim())) return '请填写不重复的站点名称。'
    names.add(site.name.trim())
    if (!site.accounts.length || site.accounts.some(id=>!c.accountIds.includes(id))) return '请为每个站点分配已选的公益账号，或移除空站点。'
    if(site.failureThreshold && !site.cooldownSeconds) return '设置失败阈值时需填写冷却秒数。'
  }
  return ''
}
