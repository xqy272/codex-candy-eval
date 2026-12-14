<script setup lang="ts">
import { computed, nextTick, reactive, ref, watch } from 'vue'
import { ZButton, ZConfigProvider, ZPageHeader, ZPopover, ZSegmented, ZSelect } from '@codex-proxy/ui'
import { zhHans } from '@codex-proxy/ui/locale'
import { workspace } from './workspace'
import { isPreview } from './api'
import { kinds } from './presentation'
import RequestPanel from './components/RequestPanel.vue'
import AccountPicker from './components/AccountPicker.vue'
import ResultWorkspace from './components/ResultWorkspace.vue'
import HistoryList, { type HistoryRow } from './components/HistoryList.vue'
import ArtworkComparison from './components/ArtworkComparison.vue'
import WorkspaceFeedback from './components/WorkspaceFeedback.vue'
import HostDialog from './components/HostDialog.vue'
import AccountPool from './components/AccountPool.vue'
const w = reactive(workspace())
const viewingPool = ref(false)
const navOptions = computed(() => [{ label: '测试', value: 'test' }, { label: '记录', value: 'history' }, ...(w.legacyRotation ? [{ label: '旧版轮转', value: 'pool' }] : [])])
const typeOptions = kinds
const currentNav = computed({ get: () => viewingPool.value ? 'pool' : w.nav, set: (value: string) => {
  viewingPool.value = value === 'pool'
  if (viewingPool.value) { window.scrollTo(0, 0); return }
  w.nav = value === 'history' ? 'history' : 'test'
}})
const currentKind = computed({ get: () => w.kind, set: (value: string) => w.chooseKind(value) })
let returnHistory = '', returnTest = ''
const resultOpen = ref(false)
const dialogTitle = computed(() => w.detailOpen ? '检测结果' : '批次结果')
const historyAccountDetail = computed(() => w.nav === 'history' && w.detailOpen && w.batchAccounts.length > 1)
const dialogAccounts = computed(() => w.currentBatch ? w.batchAccounts.map((id) => ({ value: id, label: w.batchAccountLabel(w.currentBatch!, id) })) : [])
async function restoreFocus(attribute: string, value: string) {
  await nextTick()
  const element = [...document.querySelectorAll<HTMLElement>('[' + attribute + ']')].find((el) => el.getAttribute(attribute) === value && el.getClientRects().length)
  const control = element?.matches('button, [role="combobox"]') ? element : element?.querySelector<HTMLElement>('[role="combobox"]')
  control?.focus({ preventScroll: true })
  control?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
}
function openAccount(id: string) {
  if (w.nav === 'test' && !resultOpen.value) returnTest = id
  w.focusAccount(id)
  resultOpen.value = true
}
function backToBatch(id = w.focus) { w.detailOpen = false; void restoreFocus('data-return-account', id) }
function openHistory(row: HistoryRow, account?: string, origin = row.id) {
  returnHistory = origin
  if (row.batch) w.openBatch(row.batch, account)
  else if (row.record) w.openLegacy(row.record)
  resultOpen.value = true
}
function backToHistory() { w.closeHistory(); void restoreFocus('data-return-history', returnHistory) }
watch(() => w.nav === 'history' ? w.historyDetail : w.detailOpen, (open) => { resultOpen.value = open })
function resultClosed() {
  if (resultOpen.value) return
  if (w.nav === 'history') backToHistory()
  else { backToBatch(returnTest || w.focus); returnTest = '' }
}
function canCloseResult() {
  if (!historyAccountDetail.value) return true
  backToBatch()
  return false
}
function dismissResult() { if (canCloseResult()) resultOpen.value = false }
</script>
<template>
  <ZConfigProvider :locale="zhHans">
    <main class="eval-page">
      <ZPageHeader v-if="isPreview" title="模型测试" description="独立预览" />
      <header class="page-heading">
        <ZSegmented v-model="currentNav" aria-label="插件导航" :options="navOptions" />
        <div v-if="!viewingPool" class="heading-actions">
          <ZPopover trigger="click">
            <template #reference><ZButton size="small" variant="text">保留规则</ZButton></template>
            <section class="help-popover" aria-label="保留规则说明"><h2>保留规则</h2><p>历史有容量上限，旧的已结束检测可能淘汰</p><p>排队、执行与等待处理的检测受到保护</p></section>
          </ZPopover>
          <ZButton size="small" :disabled="w.loading || isPreview" :loading="w.loading && !isPreview" @click="w.refresh">刷新</ZButton>
        </div>
      </header>
      <KeepAlive><AccountPool v-if="viewingPool" /></KeepAlive>
      <p v-if="isPreview && !viewingPool" class="feedback notice">从 CPR 插件入口打开后，可读取账号并发起检测</p>
      <WorkspaceFeedback v-if="!resultOpen && !viewingPool" :w="w" />
      <section v-if="!viewingPool && w.nav === 'test'" class="test-workbench">
        <ZSegmented v-model="currentKind" class="type-tabs" aria-label="测试类型" :options="typeOptions" />
        <RequestPanel :w="w" />
        <div class="workspace">
          <AccountPicker :w="w" />
          <ResultWorkspace :w="w" @open="openAccount" />
        </div>
      </section>
      <section v-else-if="!viewingPool" class="history-workspace">
        <HistoryList :w="w" @open="openHistory" />
      </section>
      <HostDialog v-if="!viewingPool" v-model="resultOpen" :title="dialogTitle" width="72rem" :draggable="false" :before-close="canCloseResult" @closed="resultClosed">
        <template #header="{ titleId }">
          <div class="result-dialog-heading">
            <h2 :id="titleId">{{ dialogTitle }}</h2>
            <ZSelect v-if="w.detailOpen && dialogAccounts.length > 1" class="report-account-select" aria-label="切换批次账号"
              size="small" :model-value="w.focus" :options="dialogAccounts" :filterable="dialogAccounts.length > 4"
              @update:model-value="(id) => { if (id && id !== w.focus) openAccount(id) }" />
          </div>
        </template>
        <WorkspaceFeedback :w="w" />
        <ResultWorkspace :w="w" dialog @open="openAccount" />
        <template #footer><ZButton @click="dismissResult">{{ historyAccountDetail ? '返回批次' : w.detailOpen ? '关闭结果' : '关闭批次' }}</ZButton></template>
      </HostDialog>
      <ArtworkComparison v-if="!viewingPool" :w="w" />
    </main>
  </ZConfigProvider>
</template>
