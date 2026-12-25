import { test, expect, type Page } from '@playwright/test'

async function open(page:Page, mode='new') {
  await page.addInitScript((mode)=>{
    const config={
      alias:'gpt-6.3-astra-free',upstreamModel:'gpt-6.3-astra',displayName:'GPT-6.3 Astra · 公益',
      accountIds: mode==='old'?['missing']:[], clientKeyIds:mode==='old'?['paused']:[]
    }
    const state:any={
      config,version:null,
      accounts:[{id:'a',name:'我的主力池',enabled:true},{id:'b',name:'公益站 · Astra',enabled:false}],
      keys:[{id:'personal',name:'我的 Codex',enabled:true},{id:'paused',name:'暂停使用',enabled:false}]
    }
    if(mode==='legacy'){state.version=2;config.accountIds=['b'];config.clientKeyIds=['personal']}
    if(mode==='quota'||mode==='rate'){
      state.version=3
      state.config={...config,accountIds:['b'],clientKeyIds:['personal'],limits:{sites:[{
        name:'站点甲',accounts:['b'],intervalSeconds:2,perMinute:8,noFailover:true,cooldownSeconds:60,failureThreshold:3
      }]}}
      state.activity=[{name:'站点甲',count:1,wait:30,cooling:true,status:429,reason:mode==='quota'?'quota_exhausted':'rate_limited'}]
    }
    if(mode==='many') for(let i=0;i<100;i++)state.accounts.push({id:'acct'+i,name:'测试线路 '+i,enabled:true})
    if(mode==='empty')state.accounts=[]
    if(mode==='dark'){
      const root=document.documentElement
      if(root) root.style.colorScheme='dark'
      const apply=()=>{
        const style=document.documentElement.style
        for(const [k,v] of Object.entries({'text':'#f9f9f9','text-secondary':'#c5cace','bg-layout':'#111820','bg-container':'#202836','primary':'#b3422b'}))
          style.setProperty('--z-color-'+k,v)
      }
      document.addEventListener('DOMContentLoaded',apply)
    }
    ;(window as any).calls=[]
    ;(window as any).codexProxyPlugin={request:async(req:any)=>{
      const data=JSON.parse(new TextDecoder().decode(req.body))
      ;(window as any).calls.push([req.path,data])
      const send=(v:any,status=200)=>({status,body:new TextEncoder().encode(JSON.stringify(v)).buffer})
      if(req.path==='api/snapshot')return send(state)
      if(req.path!=='api/save')throw Error()
      if(mode==='conflict')return send({error:'设置已在其他页面更新，请重新读取后再保存。'},409)
      state.version=1
      state.config=data.config
      return send(state)
    }}
  },mode)
  await page.goto('/')
  await expect(page.getByLabel('模型显示名称')).toBeVisible()
}
const save=(page:Page)=>page.getByRole('button',{name:'保存分流设置'})
const choose=async(page:Page)=>{
  await page.getByText('公益站 · Astra',{exact:true}).click()
  await page.getByRole('checkbox',{name:/我的 Codex/}).press('Space')
}
test('站点保留账号、冷却和额度原因，暂停保存后可恢复',async({page})=>{
  await page.setViewportSize({width:320,height:760})
  await open(page,'quota')
  const site=page.getByRole('article')
  await expect(site.getByText('最近错误 429 · 额度耗尽')).toBeVisible()
  await expect(site.getByText('CPR 已启用 0 / 1 个账号')).toBeVisible()
  await site.getByText('暂停站点').click()
  await site.getByText('低并发保护').click()
  await expect(site.getByLabel('删除站点规则')).toBeDisabled()
  await save(page).click()
  await expect(page.getByText('全部站点已暂停',{exact:true})).toBeVisible()
  await page.getByText('刷新列表').click()
  await expect(site.getByText(/冷却 · 剩余 30 秒/)).toBeVisible()
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true)
  await site.getByText('恢复站点').click()
  await save(page).click()
  await expect(site.getByText('暂停站点')).toBeVisible()
  const saves=await page.evaluate(()=>(window as any).calls.filter(([path]:string[])=>path==='api/save').map(([,v]:any)=>v.config))
  expect(saves.map((c:any)=>c.limits.sites[0].paused)).toEqual([true,false])
  expect(saves.every((c:any)=>c.accountIds.join()==='b')).toBe(true)
})
test('临时限流和额度耗尽分开显示',async({page})=>{
  await open(page,'rate')
  await expect(page.getByText('最近错误 429 · 请求频率受限')).toBeVisible()
  await page.getByLabel('站点名称').fill('新站点')
  await expect(page.getByText(/最近错误/)).toHaveCount(0)
})
test('首次配置只提交内部 ID，停用账号可预配置',async({page})=>{
  await open(page)
  await expect(page.locator('textarea')).toHaveCount(0)
  await expect(save(page)).toBeDisabled()
  await expect(page.getByRole('checkbox',{name:/暂停使用/})).toBeDisabled()
  await page.getByLabel('搜索公益账号').fill('公益')
  await expect(page.getByText('我的主力池')).toHaveCount(0)
  await choose(page)
  await page.getByLabel('模型显示名称').fill('Astra-公益')
  await save(page).click()
  await expect(page.getByText(/设置已保存/)).toBeVisible()
  const calls=await page.evaluate(()=>(window as any).calls)
  expect(calls).toHaveLength(2)
  expect(calls[1][1].config).toMatchObject({displayName:'Astra-公益',accountIds:['b'],clientKeyIds:['personal']})
  await page.getByText('刷新列表').click()
  await expect(page.getByLabel('模型显示名称')).toHaveValue('Astra-公益')
})
test('旧引用可以移除，启用账号从选区移出前提示停用',async({page})=>{
  await open(page,'old')
  await expect(save(page)).toBeDisabled()
  await page.getByText(/原选择已失效/).click()
  await expect(page.getByText('原选择已失效')).toHaveCount(0)
  await page.getByRole('checkbox',{name:/暂停使用/}).press('Space')
  const normal=page.getByRole('checkbox',{name:/我的主力池/})
  await normal.press('Space')
  await choose(page)
  await save(page).click()
  await expect(page.getByText(/已保存。刷新/)).toBeVisible()
  await normal.press('Space')
  await expect(page.getByText(/停用要移出的/)).toBeVisible()
  await expect(save(page)).toBeDisabled()
})
test('区分模型 ID 并防止刷新覆盖草稿',async({page})=>{
  await open(page)
  await choose(page)
  await page.locator('summary').first().click()
  await page.getByLabel('公益别名').fill('gpt-6.3-astra')
  await expect(save(page)).toBeDisabled()
  await page.getByText('刷新列表').click()
  await page.getByText('继续编辑').click()
  await expect(page.getByLabel('公益别名')).toHaveValue('gpt-6.3-astra')
  await page.getByText('刷新列表').click()
  await page.getByText('放弃并刷新').click()
  await expect(page.getByRole('checkbox',{name:/我的 Codex/})).not.toBeChecked()
})
test('冲突保留草稿且不重发',async({page})=>{
  await open(page,'conflict')
  await choose(page)
  await save(page).click()
  await expect(page.getByRole('alert')).toContainText('其他页面')
  await expect(page.getByRole('checkbox',{name:/公益站/})).toBeChecked()
  expect(await page.evaluate(()=>(window as any).calls.length)).toBe(2)
})
test('空目录和无桥提示',async({page})=>{
  await open(page,'empty')
  await expect(page.getByText(/暂无 OpenAI/)).toBeVisible()
  await page.evaluate(()=>delete (window as any).codexProxyPlugin)
  await page.getByText('刷新列表').click()
  await expect(page.getByRole('alert')).toContainText('CPR')
})
test('搜索跨页后只看已选',async({page})=>{
  await open(page,'many')
  await page.getByLabel('搜索公益账号').fill('线路 99')
  await page.getByRole('checkbox',{name:/线路 99/}).press('Space')
  await page.getByLabel('搜索公益账号').clear()
  await page.getByText('已选 1').click()
  await expect(page.getByRole('checkbox',{name:/线路 99/})).toBeChecked()
})
for (const width of [320,390,1080]) test('窄屏与主题 '+width,async({page})=>{
  await page.setViewportSize({width,height:width===1080?1150:850})
  if(width===390)await page.emulateMedia({colorScheme:'dark'})
  await open(page,width===390?'dark':'new')
  await choose(page)
  await page.screenshot({path:'../.runtime/astra-'+width+'.png',fullPage:true})
  await page.locator('summary').first().click()
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true)
  await expect(save(page)).toBeEnabled()
})

test('标准保护自动分站、合并、拆分，零值和自定义参数保存后恢复',async({page})=>{
  await page.setViewportSize({width:320,height:900})
  await open(page)
  await choose(page)
  await page.getByRole('region',{name:'公益账号'}).getByText('我的主力池').click()
  const site=page.getByRole('article')
  await expect(site).toHaveCount(2)
  await site.last().getByLabel('账号所属站点').selectOption('0')
  await expect(site).toHaveCount(1)
  await site.getByLabel('账号所属站点').last().selectOption('new')
  await expect(site).toHaveCount(2)
  await site.last().getByLabel('账号所属站点').selectOption('0')
  await site.getByLabel('站点名称').fill('共享线路')
  await site.getByText(/站点参数/).click()
  await site.getByLabel('每分钟最多启动',{exact:true}).fill('4')
  await site.getByRole('spinbutton',{name:'冷却时间（秒）',exact:true}).fill('0')
  await site.getByRole('spinbutton',{name:'冷却时间（秒）',exact:true}).blur()
  await expect(save(page)).toBeDisabled()
  await site.getByRole('spinbutton',{name:'冷却时间（秒）',exact:true}).fill('60')
  await site.getByRole('spinbutton',{name:'冷却时间（秒）',exact:true}).blur()
  await expect(save(page)).toBeEnabled()
  await page.getByText('公益请求重试与排队').click()
  await page.getByRole('spinbutton',{name:'最多重试次数',exact:true}).fill('0')
  await page.getByRole('spinbutton',{name:'最多重试次数',exact:true}).blur()
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true)
  await save(page).click()
  await expect(page.getByText(/已保存。刷新/)).toBeVisible()
  const limits=await page.evaluate(()=>(window as any).calls[1][1].config.limits)
  expect(limits).toMatchObject({retries:0,rotations:1,recoverySeconds:10,shareGuardianLimit:true,sites:[
    {name:'共享线路',accounts:['b','a'],perMinute:4,failureThreshold:3,cooldownSeconds:60,noFailover:true}
  ]})
  await page.getByText('刷新列表').click()
  await expect(site.getByLabel('每分钟最多启动',{exact:true})).toHaveValue('4')
})
test('旧设置仅显式应用后启用保护，可独立继承请求策略',async({page})=>{
  await open(page,'legacy')
  await expect(page.getByText(/尚无站点保护/)).toBeVisible()
  await expect(save(page)).toBeDisabled()
  await page.getByRole('button',{name:'低并发保护'}).click()
  await expect(page.getByText(/重试 0/)).toBeVisible()
  await page.getByRole('article').getByText('宽松公益').click()
  await expect(page.getByText(/每分钟 20/)).toBeVisible()
  await page.getByText('重试与排队继承 CPR').click()
  await expect(page.getByText(/当前沿用 CPR/)).toBeVisible()
  await save(page).click()
  await expect(page.getByText(/设置已保存/)).toBeVisible()
  const limits=await page.evaluate(()=>(window as any).calls[1][1].config.limits)
  expect(limits.retries).toBeUndefined()
  expect(limits.sites[0].perMinute).toBe(20)
})
