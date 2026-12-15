import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { chromium } from '../frontend/node_modules/playwright/index.mjs'

const root = new URL('../.runtime/integration/', import.meta.url)
const read = (name) => readFileSync(new URL(name, root), 'utf8')
const control = JSON.parse(read('control.json'))
assert.equal(control.base,'http://127.0.0.1:18380')
assert.equal(control.username,'eval-admin')
assert.equal(control.astra_fixture,true)
const id=read('astra-instance')
assert.match(id,/^[a-z0-9_-]+$/i)
const browser = await chromium.launch({channel:'chrome',headless:true})
try {
  const ctx = await browser.newContext({viewport:{width:1320,height:950},reducedMotion:'reduce'})
  const login=await ctx.request.post(control.base+'/api/auth/login',{
    headers:{Origin:control.base},data:{mode:'admin',username:control.username,password:control.password}
  })
  assert(login.ok())
  const page=await ctx.newPage()
  page.setDefaultTimeout(10000)
  await page.goto(control.base+'/plugins/'+id+'/codex-astra-router')
  const view=page.frameLocator('iframe')
  const account=view.getByRole('checkbox',{name:/Fixture B/})
  const key=view.getByRole('checkbox',{name:/owner/})
  await account.waitFor()
  await page.locator('iframe').evaluate(async el => {
    for (let node=el; node; node=node.parentElement) {
      await Promise.allSettled(node.getAnimations().filter(a=>a.effect?.getTiming().iterations!==Infinity).map(a=>a.finished))
    }
  })
  await account.check()
  await key.check()
  const field=view.getByLabel('模型显示名称')
  const label=(await field.inputValue())==='Astra · 公益线路'?'GPT-6.3 Astra · 公益':'Astra · 公益线路'
  await field.fill(label)
  await view.getByRole('button',{name:'保存分流设置'}).click()
  await view.getByText(/设置已保存/).waitFor()
  await page.reload()
  await account.waitFor()
  assert(await account.isChecked() && await key.isChecked())
  assert.equal(await field.inputValue(),label)
  await page.getByText('分流设置',{exact:true}).last().waitFor()
  await page.screenshot({path:fileURLToPath(new URL('astra-native.png',root)),animations:'disabled'})
  await page.setViewportSize({width:360,height:800})
  await view.locator('summary').click()
  assert(await view.locator('html').evaluate(e=>e.scrollWidth<=innerWidth+1))
  await page.waitForTimeout(1200)
  assert.equal(JSON.parse(read('upstream-observations.json')).models.length,0)
  console.log('PASS native management frame, save and reload, narrow view, no model requests')
} finally {
  await browser.close()
}
