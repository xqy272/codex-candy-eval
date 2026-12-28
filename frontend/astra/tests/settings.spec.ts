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
    if(mode==='twins'){
      state.accounts=['one-123456','two-123456'].map((id,i)=>({id,name:'同名账号',enabled:true,credential:i?'expired':'ready'}))
      state.config.accountIds=state.accounts.map((a:any)=>a.id)
      state.config.clientKeyIds=['personal']
      state.version=1
    }
    if(mode==='grouped'){
      state.version=4
      state.accounts=[{name:'公益一号',id:'pilot',enabled:true,credential:'ready'},{name:'公益二号',id:'test',enabled:true,credential:'expired'},{name:'自有',id:'own',enabled:true,credential:'ready'}]
      state.config={...config,accountIds:['pilot','test'],clientKeyIds:['personal'],primaryAccountIds:['pilot'],extraModels:[{alias:'sol-free',displayName:'Sol',upstreamModel:'sol',accountIds:['test']}],limits:{sites:[{name:'共享站点',accounts:['pilot','test'],perMinute:8,intervalSeconds:5,noFailover:true,cooldownSeconds:60,failureThreshold:3}]}}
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
    const daily:any={version:null,day:10,remaining:86400,tracked:[]}
    ;(window as any).external=[]
    ;(window as any).calls=[]
    ;(window as any).codexProxyPlugin={openExternal:mode==='empty'?undefined:async(url:string)=>{(window as any).external.push(url)},request:async(req:any)=>{
      const data=JSON.parse(new TextDecoder().decode(req.body))
      ;(window as any).calls.push([req.path,data])
      const send=(v:any,status=200)=>({status,body:new TextEncoder().encode(JSON.stringify(v)).buffer})
      if(req.path==='api/snapshot')return send(state)
      if(req.path==='api/switch'){
        if(mode==='legacy')return send({error:'请刷新核对绑定'},409)
        if(!data.enable){
          state.lifecycle={detached:true,stopped:true,restoreCount:2}
          state.version++
          return send({complete:true})
        }
        state.lifecycle=null
        return send({complete:true})
      }
      if(req.path==='api/checkins'){
        if(data.action){
          if(mode==='rate'||data.version!==daily.version||data.day!==10)return send({error:'请刷新签到记录。'},409)
          daily.version=(daily.version??0)+1
          daily.tracked=data.action==='remove'?[]:[{id:data.accountId,confirmed:data.action==='confirm'}]
        }
        return send(daily)
      }
      if(req.path==='api/outcomes')return send({success:4,failed:2,incomplete:1,cancelled:0,running:0,complete:false,end:1700000000000,lastIssue:null})
      if(req.path==='api/quota')return send(mode==='legacy'?{observed:null}:{observed:1700000000000,balance:'0.000001',windows:[{seconds:18000,used:0,reset:null}]})
      if(req.path!=='api/save')throw Error()
      if(mode==='conflict')return send({error:'设置已在其他页面更新，请重新读取后再保存。'},409)
      state.version=1
      state.config=data.config
      return send(state)
    }}
  },mode)
  await page.goto('/')
  await expect(page.locator('form')).toBeAttached()
}
const go=(page:Page,name:string)=>page.getByRole('navigation').getByRole('button',{name,exact:true}).click()
const save=(page:Page)=>page.getByRole('button',{name:'保存分流设置'})
const choose=async(page:Page)=>{
  await page.getByText('公益站 · Astra',{exact:true}).click()
  await page.getByRole('checkbox',{name:/我的 Codex/}).press('Space')
}
test('站点保留账号、冷却和额度原因，暂停保存后可恢复',async({page})=>{
  await page.setViewportSize({width:320,height:760})
  await open(page,'quota')
  await go(page,'保护策略')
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
  await go(page,'保护策略')
  await expect(page.getByRole('article').getByText('最近错误 429 · 请求频率受限')).toBeVisible()
  await page.getByLabel('站点名称').fill('新站点')
  await expect(page.getByRole('article').getByText(/最近错误/)).toHaveCount(0)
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
  const calls=await page.evaluate(()=>(window as any).calls.filter(([p]:string[])=>p!=='api/checkins'))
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
  await page.getByText('高级设置 · 模型 ID').click()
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
  await page.getByText('高级设置 · 模型 ID').click()
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true)
  await expect(save(page)).toBeEnabled()
})

test('标准保护自动分站、合并、拆分，零值和自定义参数保存后恢复',async({page})=>{
  await page.setViewportSize({width:320,height:900})
  await open(page)
  await choose(page)
  await page.getByRole('region',{name:'公益账号'}).getByText('我的主力池').click()
  await go(page,'保护策略')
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
  const limits=await page.evaluate(()=>(window as any).calls.find(([p]:string[])=>p==='api/save')[1].config.limits)
  expect(limits).toMatchObject({retries:0,rotations:1,recoverySeconds:10,shareGuardianLimit:true,sites:[
    {name:'共享线路',accounts:['b','a'],perMinute:4,failureThreshold:3,cooldownSeconds:60,noFailover:true}
  ]})
  await page.getByText('刷新列表').click()
  await expect(site.getByLabel('每分钟最多启动',{exact:true})).toHaveValue('4')
})
test('旧设置仅显式应用后启用保护，可独立继承请求策略',async({page})=>{
  await open(page,'legacy')
  await go(page,'保护策略')
  await expect(page.locator('form').getByText(/尚无站点保护/)).toBeVisible()
  await expect(save(page)).toBeDisabled()
  await page.getByRole('button',{name:'低并发保护'}).click()
  await expect(page.getByText(/重试 0/)).toBeVisible()
  await page.getByRole('article').getByText('宽松公益').click()
  await expect(page.getByText(/每分钟 20/)).toBeVisible()
  await page.getByText('重试与排队继承 CPR').click()
  await expect(page.getByText(/当前沿用 CPR/)).toBeVisible()
  await save(page).click()
  await expect(page.getByText(/设置已保存/)).toBeVisible()
  const limits=await page.evaluate(()=>(window as any).calls.find(([p]:string[])=>p==='api/save')[1].config.limits)
  expect(limits.retries).toBeUndefined()
  expect(limits.sites[0].perMinute).toBe(20)
})

test('多模型按账号分配，禁止别名冲突，删除模型后保留主模型范围',async({page})=>{
  await page.setViewportSize({width:320,height:880})
  await open(page)
  await choose(page)
  await page.getByText('添加公益模型').click()
  await page.getByRole('checkbox',{name:'我的主力池',exact:true}).press('Space')
  const route=page.locator('.route-setting').last()
  await route.getByLabel('显示名称').fill('Sol 公益')
  await route.getByLabel('上游模型 ID').fill('sol')
  await route.getByLabel('公益别名').fill('gpt-6.3-astra')
  await expect(save(page)).toBeDisabled()
  await route.getByLabel('公益别名').fill('sol-free')
  await expect(save(page)).toBeDisabled()
  await route.getByRole('checkbox',{name:/我的主力池/}).press('Space')
  await save(page).click()
  await expect(page.getByText(/已保存。刷新/)).toBeVisible()
  await page.getByText('刷新列表').click()
  await expect(route.getByLabel('公益别名')).toHaveValue('sol-free')
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true)
  await page.getByText('移除模型 2').click()
  await save(page).click()
  await expect(page.getByText(/已保存。刷新/)).toBeVisible()
  const configs=await page.evaluate(()=>(window as any).calls.filter(([path]:string[])=>path==='api/save').map(([,v]:any)=>v.config))
  expect(configs[0]).toMatchObject({primaryAccountIds:['b'],extraModels:[{accountIds:['a'],alias:'sol-free'}]})
  expect(configs[1].primaryAccountIds).toEqual(['b'])
  expect(configs[1].extraModels).toBeUndefined()
})
for(const mode of ['legacy','quota'])test('只按需读取账号额度 '+mode,async({page})=>{
  await open(page,mode)
  await expect(page.getByRole('button',{name:'站点概览'})).toHaveAttribute('aria-pressed','true')
  expect(await page.evaluate(()=>(window as any).calls.map(([p]:string[])=>p))).toEqual(['api/snapshot','api/checkins'])
  await page.getByText('读取额度').click()
  if(mode==='legacy')await expect(page.getByText(/暂无额度数据/)).toBeVisible()
  else {
    await expect(page.getByText('剩余点数 0.000001')).toBeVisible()
    await expect(page.getByText(/5 小时 · 已用 0%/)).toBeVisible()
  }
  expect(await page.evaluate(()=>(window as any).calls.find(([p]:string[])=>p==='api/quota'))).toEqual(['api/quota',{accountId:'b'}])
  await page.getByText('近一小时请求').click()
  await expect(page.getByText('未完成 1')).toBeVisible()
  await expect(page.getByText(/未覆盖全部请求/)).toBeVisible()
})

test('星驰官网只由点击打开，确认与撤销不提交分流草稿',async({page})=>{
  await page.setViewportSize({width:320,height:760})
  await open(page,'quota')
  await go(page,'分流设置')
  await page.getByLabel('模型显示名称').fill('编辑中的名称')
  await go(page,'站点概览')
  await page.getByText('加入星驰提醒').click()
  await expect(page.getByText('今日待确认 1 / 1')).toBeVisible()
  expect(await page.evaluate(()=>(window as any).external)).toEqual([])
  await page.getByText('官网登录').click()
  await page.getByText('前往签到').click()
  expect(await page.evaluate(()=>(window as any).external)).toEqual(['https://xingchiapi.com/login','https://xingchiapi.com/dashboard'])
  await page.getByRole('button',{name:'我已签到'}).click()
  await expect(page.getByText('今日已全部手动确认')).toBeVisible()
  await page.getByText('撤销确认').click()
  await page.getByText('移除提醒').click()
  await page.getByRole('button',{name:'取消',exact:true}).click()
  await page.getByText('移除提醒').click()
  await page.getByText('确认移除').click()
  await expect(page.getByText('加入星驰提醒')).toBeVisible()
  await go(page,'分流设置')
  await expect(page.getByLabel('模型显示名称')).toHaveValue('编辑中的名称')
  const calls=await page.evaluate(()=>(window as any).calls)
  expect(calls.map(([p]:string[])=>p)).toEqual(['api/snapshot',...Array(5).fill('api/checkins')])
  expect(calls[3][1]).toEqual({accountId:'b',version:1,day:10,action:'confirm'})
  expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(320)
})
test('未配置账号时仍可取得星驰官网地址',async({page})=>{
  await open(page,'empty')
  await go(page,'站点概览')
  await page.getByText('官网登录').click()
  await expect(page.getByText('https://xingchiapi.com/login')).toBeVisible()
  await expect(page.getByText('加入星驰提醒')).toHaveCount(0)
})
test('签到冲突后重新读取，不自动重试变更',async({page})=>{
  await open(page,'rate')
  await go(page,'站点概览')
  await page.getByText('加入星驰提醒').click()
  await expect(page.getByRole('alert')).toContainText('请刷新签到记录')
  await page.getByRole('button',{name:'刷新签到记录'}).click()
  await expect(page.getByText('加入星驰提醒')).toBeVisible()
  expect(await page.evaluate(()=>(window as any).calls.filter(([,d]:any)=>d.action))).toHaveLength(1)
})

test('同名且 ID 尾号相同仍能区分，凭据和签到独立',async({page})=>{
  await open(page,'twins')
  await go(page,'站点概览')
  const row=page.getByRole('group',{name:/two-123456/})
  await row.getByText('加入星驰提醒').click()
  await row.getByRole('button',{name:'我已签到'}).click()
  await expect(row).toContainText('今日已手动确认')
  await expect(row).toContainText('凭据过期')
  await go(page,'分流设置')
  await expect(page.getByRole('checkbox',{name:'同名账号 · one-123456'})).toBeChecked()
})
test('冷却按实际经过时间倒计时，到期需重新核对',async({page})=>{
  await page.clock.install()
  await open(page,'rate')
  await expect(page.locator('.overview').getByText(/冷却 · 剩余/)).toBeVisible()
  await page.clock.fastForward(31000)
  await expect(page.locator('.overview').getByText(/预计等待已结束/)).toBeVisible()
  await expect(page.locator('.overview').getByText(/最近错误 429/)).toBeVisible()
})

test('按站点和别名筛选，保留各行独立观测，隐藏自有池',async({page})=>{
  await open(page,'grouped')
  const overview=page.locator('.overview')
  const one=overview.getByRole('group',{name:/公益一号/})
  const two=overview.getByRole('group',{name:/公益二号/})
  await expect(one).toBeVisible()
  await expect(overview).not.toContainText('自有')
  await two.getByText('读取额度').click()
  await two.getByText('近一小时请求').click()
  await expect(two).toContainText('剩余点数 0.000001')
  await expect(two).toContainText('未完成 1')
  await expect(one).not.toContainText('剩余点数')
  await overview.getByText('需关注').click()
  await expect(one).not.toBeVisible()
  await expect(two).toBeVisible()
  await overview.getByText('全部',{exact:true}).click()
  const search=page.getByLabel('搜索站点、账号或别名')
  await search.fill('sol-free')
  await expect(one).not.toBeVisible()
  await expect(two).toBeVisible()
  await search.fill('共享站点')
  await expect(one).toBeVisible()
  await two.getByText('加入星驰提醒').click()
  await overview.getByRole('button',{name:'待确认 1'}).click()
  await expect(one).not.toBeVisible()
  await two.getByText('我已签到').click()
  await expect(one).toBeVisible()
  await expect(two).toContainText('今日已手动确认')
  expect(await page.evaluate(()=>(window as any).calls.slice(2).map(([,data]:any)=>data.accountId))).toEqual(['test','test','test','test'])
  await search.fill('不存在')
  await overview.getByText('清除筛选').click()
  await expect(two).toContainText('剩余点数')
  await page.screenshot({path:'../.runtime/astra-grouped.png',fullPage:true})
})
test('切页保持分流草稿与保护修改，概览只展示已保存内容',async({page})=>{
  await open(page,'grouped')
  await page.getByText('管理保护策略').click()
  await expect(page.getByRole('article',{name:'共享站点'})).toBeFocused()
  await page.getByLabel('站点名称').fill('修改后的名称')
  await go(page,'分流设置')
  await page.getByLabel('模型显示名称').fill('草稿')
  await go(page,'站点概览')
  await expect(page.getByRole('region',{name:'共享站点'})).toBeVisible()
  await expect(page.getByText(/此处显示已保存/)).toBeVisible()
  await go(page,'保护策略')
  await expect(page.getByLabel('站点名称')).toHaveValue('修改后的名称')
  await go(page,'分流设置')
  await expect(page.getByLabel('模型显示名称')).toHaveValue('草稿')
  await page.getByText('放弃修改').click()
  await page.getByText('取消放弃').click()
  await expect(page.getByLabel('模型显示名称')).toHaveValue('草稿')
  await page.getByText('放弃修改').click()
  await page.getByText('确认放弃').click()
  await expect(page.getByLabel('模型显示名称')).toHaveValue('GPT-6.3 Astra · 公益')
  await go(page,'保护策略')
  await expect(page.getByLabel('站点名称')).toHaveValue('共享站点')
  expect(await page.evaluate(()=>(window as any).calls.map(([p]:any)=>p))).toEqual(['api/snapshot','api/checkins'])
})

test('整站退出可取消，确认启用只提交一次',async({page})=>{
  await page.setViewportSize({width:320,height:780})
  await open(page,'grouped')
  const button=(name:string)=>page.getByRole('button',{name,exact:true})
  await button('一键退出').click()
  await button('取消').click()
  await button('一键退出').click()
  await expect(page.getByText(/将停用 2 个公益账号/)).toBeVisible()
  await page.screenshot({path:'../.runtime/astra-exit.png'})
  await button('确认退出').press('Enter')
  await expect(page.getByText('已退出',{exact:true})).toBeVisible()
  await expect(button('一键启用')).toBeEnabled()
  await button('一键启用').click()
  await button('确认启用').click()
  await expect(button('一键退出')).toBeEnabled()
  expect(await page.evaluate(()=>(window as any).calls.filter(([p]:string[])=>p==='api/switch').map(([,d]:any)=>d))).toEqual([
    {enable:false,version:4},{enable:true,version:5}
  ])
  expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(320)
})

test('退出冲突只刷新状态，编辑时禁止退出',async({page})=>{
  await open(page,'legacy')
  const exit=page.getByRole('button',{name:'一键退出'})
  await exit.click()
  await page.getByRole('button',{name:'确认退出'}).click()
  await expect(page.getByText('请刷新核对绑定')).toBeVisible()
  await go(page,'分流设置')
  await page.getByLabel('模型显示名称').fill('新名称')
  await expect(exit).toBeDisabled()
})
