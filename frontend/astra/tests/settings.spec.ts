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
  await page.setViewportSize({width,height:850})
  if(width===390)await page.emulateMedia({colorScheme:'dark'})
  await open(page,width===390?'dark':'new')
  await choose(page)
  await page.screenshot({path:'../.runtime/astra-'+width+'.png',fullPage:true})
  await page.locator('summary').first().click()
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true)
  await expect(save(page)).toBeEnabled()
})

test('站点共用启动预算，未勾选继承，明确的零保留',async({page})=>{
  await page.setViewportSize({width:320,height:900})
  await open(page)
  await choose(page)
  await page.getByText('我的主力池').click()
  await page.getByText(/站点保护/).click()
  await page.getByRole('button',{name:'添加站点'}).click()
  const site=page.getByRole('article')
  await site.getByLabel('站点名称').fill('共享线路')
  await site.getByText('公益站 · Astra').click()
  await expect(page.getByRole('button',{name:'添加站点'})).toBeDisabled()
  async function set(label:string,n:string){
    const input=page.getByRole('spinbutton',{name:label,exact:true})
    await input.fill(n)
    await input.blur()
  }
  await set('每分钟最多启动','4')
  await set('每分钟 5xx 冷却阈值（次）','2')
  await expect(save(page)).toBeDisabled()
  await set('冷却时间（秒）','60')
  await site.getByText(/不接收/).click()
  await page.getByText('公益请求重试与排队').click()
  await page.getByText('最多重试次数',{exact:true}).click()
  await set('最多重试次数','0')
  await page.getByText(/Guardian/).click()
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true)
  await save(page).click()
  await expect(page.getByText(/已保存。刷新/)).toBeVisible()
  const limits=await page.evaluate(()=>(window as any).calls[1][1].config.limits)
  expect(limits).toMatchObject({retries:0,shareGuardianLimit:true,sites:[
    {name:'共享线路',accounts:['a','b'],perMinute:4,failureThreshold:2,cooldownSeconds:60,noFailover:true}
  ]})
  expect(limits.rotations==null).toBe(true)
  await page.getByText('刷新列表').click()
  await expect(site.getByLabel('每分钟最多启动',{exact:true})).toHaveValue('4')
  await page.getByRole('region',{name:'公益账号'}).getByText('公益站 · Astra').click()
  await expect(site.getByRole('checkbox',{name:/公益站/})).toHaveCount(0)
  await site.getByText('我的主力池').click()
  await expect(save(page)).toBeDisabled()
  await site.getByRole('button',{name:'删除站点规则'}).click()
  await expect(save(page)).toBeEnabled()
})
