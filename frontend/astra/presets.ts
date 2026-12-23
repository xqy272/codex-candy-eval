import type { Limits, Site, Snapshot } from './data'

function preset(name:string, retries:number, queueSeconds:number, recoverySeconds:number,
                intervalSeconds:number, perMinute:number, cooldownSeconds:number, failureThreshold:number) {
  return {
    name,
    request:{retries, rotations:retries, queueSeconds, recoverySeconds,
      retryAfterSeconds:recoverySeconds, noQueueSwitch:true, shareGuardianLimit:true},
    site:{intervalSeconds,perMinute,cooldownSeconds,failureThreshold,noFailover:retries<2}
  }
}
export const standard=preset('标准公益',1,15,10,5,8,60,3)
export const presets=[preset('低并发保护',0,10,0,10,4,120,2),standard,preset('宽松公益',2,30,15,2,20,30,5)]
function matches<T extends object>(actual:T,expected:Partial<T>){
  return (Object.keys(expected) as (keyof T)[]).every(k=>actual[k]===expected[k])
}
export const currentPreset=(limits:Limits)=>presets.find(p=>matches(limits,p.request))
export const sitePreset=(site:Site)=>presets.find(p=>matches(site,p.site))
export function inherited(limits:Limits){
  return Object.keys(standard.request).every(k=>limits[k as keyof Limits]==null || limits[k as keyof Limits]===false)
}
export function addSite(limits:Limits,s:Snapshot,id:string){
  const label=s.accounts.find(a=>a.id===id)?.name.trim() || '公益站'
  const base=/sk[-_]|[\x00-\x1f]/.test(label)?'公益站':Array.from(label).slice(0,34).join('').trim()
  let name=base
  for(let n=2;limits.sites.some(site=>site.name===name);n++)name=base+' '+n
  limits.sites.push({name,accounts:[id],...(currentPreset(limits)??standard).site})
}
