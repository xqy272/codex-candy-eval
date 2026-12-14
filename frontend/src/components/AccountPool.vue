<script setup lang="ts">
import { computed, nextTick, onActivated, onDeactivated, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import { ZButton, ZEmpty, ZPopover, ZSegmented, ZSelect } from '@codex-proxy/ui'
import { isPreview } from '../api'
import {
  amount, cohorts, dateTime, forecast, HOUR, percent, planLabel, poolApi, statusLabel, timeUntil, weeklyRemaining,
  type PoolAccount, type PoolOverview, type PoolScope, type Rotation,
} from '../pool'
import HostDialog from './HostDialog.vue'
import PoolAccountTable from './PoolAccountTable.vue'
import PoolForecastChart from './PoolForecastChart.vue'
import PoolRotationDialog from './PoolRotationDialog.vue'
import '../pool.css'

const scopeKey = ref('')
const data = shallowRef<PoolOverview>()
const scopes = shallowRef<PoolScope[]>([])
const reading = ref(false)
const loadError = ref('')
const actionError = ref('')
const feedback = ref('')
const retryIds = ref<string[]>([])
const refreshProgress = ref<{ done: number; total: number }>()
const syncing = ref(false)
const rotationOpen = ref(false)
const scheduleOpen = ref(false)
const accountOpen = ref(false)
const accountId = ref('')
const clock = ref(Date.now())
const plan = ref('')
const mode = ref('normal')
const range = ref('168')
const customDemand = ref<number | string>('')
let delay: number | undefined
let active = false
let loadId = 0
let inspectAfterSchedule = ''

const clientKeyId = computed(() => scopeKey.value || null)
const accounts = computed(() => data.value?.accounts ?? [])
const rotation = computed(() => data.value?.rotation)
const enabled = computed(() => accounts.value.filter(account => account.enabled))
const observed = computed(() => enabled.value.filter(account => weeklyRemaining(account) != null))
const ready = computed(() => observed.value.filter(account => (weeklyRemaining(account) ?? 0) > 0))
const shortLimited = computed(() => ready.value.filter(account => account.quota.status === 'shortLimited').length)
const hasReadErrors = computed(() => enabled.value.some(account => account.quota.status === 'readFailed'))
const now = computed(() => data.value ? Math.max(clock.value, data.value.nowMs) : clock.value)
const scopeOptions = computed(() => {
  const counts = new Map<string, number>()
  for (const scope of scopes.value) counts.set(scope.name, (counts.get(scope.name) ?? 0) + 1)
  return [
    { value: '', label: '全部 OpenAI 账号' },
    ...scopes.value.map(({ id, name }) => ({
      value: id, label: `Key · ${name || id}${(counts.get(name) ?? 0) > 1 ? ` · ${id.slice(-6)}` : ''}`,
    })),
  ]
})
const focused = computed(() => accounts.value.find(account => account.id === accountId.value))
const plans = computed(() => cohorts(accounts.value))
const focusPlan = computed(() => plans.value.find(cohort => cohort.plan === plan.value) ?? plans.value[0])
const mixed = computed(() => plans.value.length > 1 || Boolean(focusPlan.value && focusPlan.value.accounts.length < enabled.value.length))
const currentKnown = computed(() => focusPlan.value?.covered ?? observed.value.length)
const currentRemaining = computed(() => focusPlan.value?.remaining ?? observed.value.reduce((sum, account) => sum + (weeklyRemaining(account) ?? 0) / 100, 0))
const horizon = computed(() => Number(range.value))
const rangeOptions = [{ value: '24', label: '24 小时' }, { value: '72', label: '3 天' }, { value: '168', label: '7 天' }]
const modeOptions = [{ value: 'normal', label: '常态' }, { value: 'busy', label: '忙时' }, { value: 'custom', label: '自定义' }]
const daysDemand = computed(() => {
  if (mode.value === 'custom') {
    const value = Number(customDemand.value)
    return String(customDemand.value).trim() && Number.isFinite(value) && value >= 0 && value <= 100_000 ? value : null
  }
  return (mode.value === 'busy' ? focusPlan.value?.busy : focusPlan.value?.normal) ?? null
})
const projection = computed(() => {
  const cohort = focusPlan.value
  const demand = daysDemand.value
  return cohort && cohort.covered && demand != null ? forecast(cohort.accounts, now.value, horizon.value, demand) : null
})
const firstGap = computed(() => projection.value?.gaps[0])
const gapText = computed(() => {
  const gap = firstGap.value
  if (!gap) return ''
  const hours = amount((gap.end - gap.start) / HOUR)
  return gap.end >= now.value + horizon.value * HOUR
    ? `${dateTime(gap.start)} 起 · 持续到预测期末（${hours} 小时）`
    : `${dateTime(gap.start)}–${dateTime(gap.end)} · 约 ${hours} 小时`
})
const projectionIsPartial = computed(() => Boolean(focusPlan.value && (
  focusPlan.value.covered !== focusPlan.value.accounts.length
  || focusPlan.value.accounts.some(account => account.history.planInferred || (weeklyRemaining(account) != null && account.quota.weekly?.resetAtMs == null))
  || (mode.value !== 'custom' && focusPlan.value.partial)
)))

interface ScheduledReset { at: number; account: PoolAccount; pending: boolean }
const schedule = computed<ScheduledReset[]>(() => enabled.value.flatMap(account => {
  const at = account.quota.weekly?.resetAtMs
  return at == null ? [] : [{ at, account, pending: at <= now.value }]
}).sort((a, b) => a.at - b.at || a.account.name.localeCompare(b.account.name, 'zh-CN')))
const upcoming = computed(() => schedule.value.filter(event => !event.pending))
const pendingCount = computed(() => schedule.value.length - upcoming.value.length)
const sidebarSchedule = computed(() => [...upcoming.value, ...schedule.value.filter(event => event.pending)].slice(0, 5))
const firstReset = computed(() => upcoming.value[0])
const coverage = computed(() => currentKnown.value ? currentRemaining.value / currentKnown.value * 100 : 0)
const maxObservedAt = computed(() => observed.value.reduce<number | null>((newest, account) => Math.max(newest ?? 0, account.quota.observedAtMs ?? 0), null))
const rotationState = computed(() => {
  const record = rotation.value?.record
  if (!record?.settings?.enabled) return record?.group ? '已暂停' : '未启用'
  if (record.outcome === 'failed') return '同步失败'
  if (record.outcome === 'waiting') return '候选不足'
  if (record.outcome === 'groupDisabled') return '分组已停用'
  return '自动轮转中'
})

async function read(clear = false) {
  if (isPreview || (reading.value && !clear)) return
  const id = ++loadId
  const requested = clientKeyId.value
  reading.value = true
  loadError.value = ''
  if (clear) data.value = undefined
  const accept = (value: PoolOverview) => {
    scopes.value = value.scopes
    data.value = value
    clock.value = Date.now()
  }
  try {
    if (!data.value) {
      const initial = await poolApi.overview(requested, false)
      if (id !== loadId) return
      accept(initial)
    }
    const value = await poolApi.overview(requested)
    if (id === loadId) accept(value)
  } catch (reason) {
    if (id === loadId) loadError.value = reason instanceof Error ? reason.message : '无法读取账号池'
  } finally {
    if (id === loadId) reading.value = false
  }
}

watch(scopeKey, () => {
  plan.value = ''
  accountOpen.value = false
  scheduleOpen.value = false
  actionError.value = ''
  feedback.value = ''
  retryIds.value = []
  void read(true)
})

function refreshIfVisible() {
  if (active && !document.hidden && !refreshProgress.value && !syncing.value && !rotationOpen.value) {
    clock.value = Date.now()
    void read()
  }
}
function start() {
  if (active) return
  active = true
  refreshIfVisible()
  delay = window.setInterval(refreshIfVisible, 60_000)
  document.addEventListener('visibilitychange', refreshIfVisible)
}
function stop() {
  active = false
  window.clearInterval(delay)
  document.removeEventListener('visibilitychange', refreshIfVisible)
}
onMounted(start)
onActivated(start)
onDeactivated(stop)
onUnmounted(stop)

async function refreshQuotas(ids: string[]) {
  if (!ids.length || refreshProgress.value || reading.value) return
  const scope = clientKeyId.value
  actionError.value = ''
  feedback.value = ''
  retryIds.value = []
  refreshProgress.value = { done: 0, total: ids.length }
  let updated = 0, unsupported = 0, unobserved = 0
  try {
    for (let index = 0; index < ids.length; index += 12) {
      const batch = ids.slice(index, index + 12)
      const { results } = await poolApi.refresh(scope, batch)
      for (const id of batch) {
        switch (results[id]) {
          case 'updated': updated++; break
          case 'unsupported': unsupported++; break
          case 'unobserved': unobserved++; break
          default: retryIds.value.push(id)
        }
      }
      refreshProgress.value.done += batch.length
    }
    feedback.value = [
      `额度查询完成 · ${updated} 个已读取`,
      unsupported && `${unsupported} 个不支持`, unobserved && `${unobserved} 个暂无观测`, retryIds.value.length && `${retryIds.value.length} 个失败`,
    ].filter(Boolean).join(' · ')
  } catch (reason) {
    actionError.value = reason instanceof Error ? reason.message : '额度查询未完成'
    feedback.value = `${updated} 个已读取 · ${ids.length - refreshProgress.value.done} 个未确认`
  } finally {
    refreshProgress.value = undefined
    if (active) await read()
  }
}

function inspect(id: string) {
  if (scheduleOpen.value) {
    inspectAfterSchedule = id
    scheduleOpen.value = false
    return
  }
  accountId.value = id
  accountOpen.value = true
}
function scheduleClosed() {
  const id = inspectAfterSchedule
  inspectAfterSchedule = ''
  if (id) void nextTick(() => inspect(id))
}
function displayRotation(value: Rotation) {
  if (data.value) data.value = { ...data.value, rotation: value }
}
function rotationSaved(value: Rotation) {
  displayRotation(value)
  feedback.value = value.record.settings?.enabled ? '轮转设置已保存' : '已暂停轮转同步'
  actionError.value = ''
}
async function syncRotation() {
  if (syncing.value) return
  syncing.value = true
  actionError.value = ''
  feedback.value = ''
  try { displayRotation(await poolApi.reconcile()) }
  catch (reason) { actionError.value = reason instanceof Error ? reason.message : '同步轮转分组失败' }
  finally { syncing.value = false }
}
</script>

<template>
  <section class="pool-page" aria-labelledby="pool-page-title">
    <header class="pool-heading">
      <div>
        <h1 id="pool-page-title">账号池</h1>
        <p v-if="data" class="pool-context">{{ enabled.length }} 个已启用 · {{ observed.length }} 个有有效周额度{{ maxObservedAt ? ` · 最近观测 ${dateTime(maxObservedAt)}` : '' }}</p>
        <p v-else class="pool-context">周额度、重置排期与轮转</p>
      </div>
      <div class="pool-toolbar">
        <ZSelect class="pool-scope" v-model="scopeKey" :options="scopeOptions" aria-label="账号范围" :disabled="isPreview || !!refreshProgress" :filterable="scopes.length > 5" />
        <ZButton :disabled="isPreview || reading || !!refreshProgress" @click="read()">重新读取</ZButton>
        <ZButton type="primary" :loading="!!refreshProgress" :disabled="isPreview || reading || !enabled.length" @click="refreshQuotas(enabled.map(account => account.id))">
          {{ refreshProgress ? `已查询 ${refreshProgress.done}/${refreshProgress.total}` : '查询额度' }}
        </ZButton>
      </div>
    </header>
    <div v-if="loadError || actionError" class="pool-feedback" data-tone="warning" role="alert">
      <div><strong>{{ actionError ? '操作提示' : '账号池读取失败' }}</strong><p>{{ actionError || loadError }}</p><p v-if="feedback">{{ feedback }}</p></div>
      <ZButton v-if="loadError" size="small" :disabled="reading" @click="read()">重试读取</ZButton>
    </div>
    <div v-else-if="feedback" class="pool-feedback" role="status">
      <p>{{ feedback }}</p><ZButton v-if="retryIds.length" size="small" :disabled="reading || !!refreshProgress" @click="refreshQuotas(retryIds)">重试失败的账号</ZButton>
    </div>
    <p v-if="refreshProgress" class="pool-visually-hidden" role="status">正在查询上游额度，已完成 {{ refreshProgress.done }} / {{ refreshProgress.total }}</p>
    <section v-if="isPreview || (!data && !reading && !loadError)" class="pool-panel pool-empty-state">
      <ZEmpty description="从 CPR 插件页面打开后即可查看账号池" />
    </section>
    <section v-if="!data && reading" class="pool-panel pool-empty-state" aria-busy="true"><p role="status">正在读取账号与周额度…</p></section>

    <template v-if="data">
      <div class="pool-metrics" aria-label="账号池指标">
        <section class="pool-metric pool-metric-primary">
          <span>已知周余量 <small v-if="focusPlan">{{ planLabel(focusPlan.plan) }}</small></span>
          <p class="pool-metric-value" data-testid="pool-weekly-remaining">{{ currentKnown ? amount(currentRemaining) : '—' }} <small v-if="currentKnown">/ {{ currentKnown }} 份</small></p>
          <span class="pool-meter" aria-hidden="true"><span :style="{ width: `${coverage}%` }" /></span>
          <small>{{ focusPlan?.used != null ? `当前周期已观测用量 ${amount(focusPlan.used)} 份` : currentKnown ? '按各账号自己的周额度折算' : '等待周额度观测' }}</small>
        </section>
        <section class="pool-metric">
          <span>过去 24 小时已观测用量</span>
          <p class="pool-metric-value">{{ focusPlan?.usedDayCount ? amount(focusPlan.usedDay) : '—' }} <small v-if="focusPlan?.usedDayCount">份</small></p>
          <small>{{ focusPlan?.usedDayCount ? `${planLabel(focusPlan.plan)} · ${focusPlan.usedDayCount} 个账号有样本` : '等待额度变化样本' }}</small>
        </section>
        <section class="pool-metric">
          <span>最近周重置</span>
          <p v-if="firstReset" class="pool-metric-value pool-metric-time">{{ timeUntil(firstReset.at, now) }}</p>
          <p v-else class="pool-metric-value">—</p>
          <small>{{ firstReset ? `${dateTime(firstReset.at)} · ${firstReset.account.name}` : '暂无后续重置时间' }}</small>
        </section>
        <section class="pool-metric">
          <span>有周余量</span>
          <p class="pool-metric-value">{{ observed.length ? ready.length : '—' }} <small>/ {{ enabled.length }} 个账号</small></p>
          <small>{{ shortLimited ? `${shortLimited} 个同时受五小时额度限制` : `${enabled.length - observed.length} 个待确认周额度` }}</small>
        </section>
      </div>

      <div class="pool-overview-grid">
        <section class="pool-panel pool-forecast-panel" aria-labelledby="pool-forecast-title">
          <header class="pool-panel-heading">
            <div><h2 id="pool-forecast-title">周额度预测</h2><p class="pool-subtitle">按各账号的预计重置时间计算</p></div>
            <ZSegmented v-model="range" :options="rangeOptions" aria-label="预测时长" />
          </header>
          <div class="pool-forecast-tools">
            <ZSelect v-if="plans.length > 1" class="pool-plan-select" :model-value="focusPlan?.plan" :options="plans.map(item => ({ value: item.plan, label: `${planLabel(item.plan)} · ${item.accounts.length} 个` }))"
              aria-label="预测套餐" @update:model-value="value => { plan = value ?? '' }" />
            <span v-else-if="focusPlan" class="pool-status" data-status="neutral">{{ planLabel(focusPlan.plan) }}</span>
            <ZSegmented v-model="mode" :options="modeOptions" aria-label="消耗情景" />
            <label v-if="mode === 'custom'" class="pool-custom-demand">
              <input v-model="customDemand" class="pool-input" aria-label="自定义每天消耗" type="number" min="0" max="100000" step="0.01" inputmode="decimal" placeholder="每天消耗"> 份/天
            </label>
            <small v-else-if="daysDemand != null">{{ amount(daysDemand) }} 份/天</small>
          </div>
          <div v-if="projection" class="pool-projection-state" :data-tone="firstGap ? 'warning' : projectionIsPartial ? 'neutral' : 'good'" aria-live="polite">
            <strong>{{ firstGap ? '预计出现周额度缺口' : projectionIsPartial ? '已知样本暂未显示缺口' : '预测范围内周额度够用' }}</strong>
            <span>{{ firstGap ? gapText : `预计最低余量 ${amount(projection.minimum)} 份` }}</span>
          </div>
          <PoolForecastChart v-if="projection" :forecast="projection" :now="now" :hours="horizon" :label="`${planLabel(focusPlan?.plan ?? null)} 预计周额度余量`" />
          <div v-else class="pool-chart-empty">
            <strong>{{ reading && !data.historyLoaded ? '正在读取额度历史…' : '暂时无法计算缺口' }}</strong>
            <p>{{ !focusPlan ? '需要可识别套餐的周额度观测。右侧仍会显示已知重置排期。' : !focusPlan.covered ? '当前套餐暂无有效周额度。' : mode === 'custom' ? '请输入每天预计消耗的周额度份数。' : '样本不足，可以输入计划用量试算。' }}</p>
            <ZButton v-if="focusPlan?.covered && mode !== 'custom'" size="small" @click="mode = 'custom'">输入计划用量</ZButton>
          </div>
          <footer class="pool-forecast-note">
            <small><template v-if="projection"><span class="pool-legend-line" aria-hidden="true" /> 预计余量（份）<template v-if="firstGap"> · 浅色时段为缺口</template></template><template v-else>一份代表对应套餐的一个完整周额度</template></small>
            <ZPopover trigger="click">
              <template #reference><ZButton size="small" variant="text">计算说明</ZButton></template>
              <section class="help-popover" aria-label="预测计算说明">
                <h2>预测口径</h2>
                <p>一份相当于当前套餐一个账号的完整周额度。不同套餐分别计算。常态使用近 7 天可观测消耗，忙时使用各账号的高用量日作为压力测试。</p>
                <p>按先重置先消耗推演，已知重置时间每号最多计一次。短窗口、模型限制和实际准入由 CPR 决定。</p>
              </section>
            </ZPopover>
          </footer>
          <p v-if="mixed || projectionIsPartial || hasReadErrors" class="pool-data-note" role="status">
            <template v-if="mixed && focusPlan">当前为 {{ planLabel(focusPlan.plan) }} 的估算。 </template>
            <template v-if="projectionIsPartial && focusPlan">有效周额度覆盖 {{ focusPlan.covered }}/{{ focusPlan.accounts.length }}，有消耗样本 {{ focusPlan.sampled }}。 </template>
            <template v-if="hasReadErrors">部分账号读取失败。</template>
          </p>
        </section>

        <section class="pool-panel pool-schedule-panel" aria-labelledby="pool-schedule-title">
          <header class="pool-panel-heading"><div><h2 id="pool-schedule-title">重置排期</h2><p class="pool-subtitle">{{ upcoming.length }} 个有计划时间<template v-if="pendingCount"> · {{ pendingCount }} 个待确认</template></p></div></header>
          <ol v-if="sidebarSchedule.length" class="pool-reset-list">
            <li v-for="event in sidebarSchedule" :key="event.account.id" :data-pending="event.pending">
              <button type="button" class="pool-reset-entry" :aria-label="`查看 ${event.account.name} 的重置`" @click="inspect(event.account.id)">
                <span><strong>{{ event.account.name }}</strong><small>{{ dateTime(event.at) }}</small></span>
                <small v-if="event.pending" class="pool-status" data-status="resetPending">待确认</small>
                <small v-else>{{ timeUntil(event.at, now) }}</small>
              </button>
            </li>
          </ol>
          <p v-else class="pool-inline-empty">暂无可显示的周重置时间</p>
          <ZButton v-if="schedule.length > sidebarSchedule.length" size="small" variant="text" @click="scheduleOpen = true">查看全部 {{ schedule.length }} 个</ZButton>
          <div class="pool-warmup">
            <strong>CPR 全局定时预热</strong>
            <small v-if="data.warmup?.enabled" class="pool-status" data-status="ready">已开启</small>
            <small v-else class="pool-status" data-status="neutral">{{ data.warmup ? '已关闭' : '状态未知' }}</small>
            <div v-if="data.warmup?.enabled"><code>{{ data.warmup.cron }}</code><small>以 CPR 部署时区执行<template v-if="data.warmup.model"> · {{ data.warmup.model }}</template></small></div>
            <small class="pool-warmup-note">按账号配置的周额度桶预热，可在 CPR 账号页查看。</small>
          </div>
        </section>
      </div>

      <div class="pool-overview-grid pool-bottom-grid">
        <PoolAccountTable :key="scopeKey" :accounts="accounts" :members="rotation?.record.members ?? []" @inspect="inspect" />
        <section v-if="rotation" class="pool-panel pool-rotation-panel" aria-labelledby="pool-rotation-title">
          <header class="pool-panel-heading"><h2 id="pool-rotation-title">账号轮转</h2><span class="pool-status" :data-status="rotation.record.settings?.enabled ? rotation.record.outcome === 'applied' ? 'ready' : 'resetPending' : 'neutral'">{{ rotationState }}</span></header>
          <template v-if="rotation.record.group">
            <p class="pool-rotation-name">{{ rotation.record.group.name }}</p>
            <dl class="pool-rotation-notes">
              <div><dt>上次确认在组</dt><dd>{{ rotation.record.members.length }}<template v-if="rotation.record.settings"> / {{ rotation.record.settings.activeCount }}</template></dd></div>
              <div><dt>上次评估</dt><dd>{{ dateTime(rotation.record.checkedAtMs) }}</dd></div>
              <div v-if="rotation.record.changedAtMs"><dt>最近换位</dt><dd>{{ dateTime(rotation.record.changedAtMs) }}</dd></div>
            </dl>
            <p class="muted">在 CPR 的 Key 管理中绑定这个专用分组，按组内账号轮转。</p>
          </template>
          <p v-else class="muted">按周余量保留主力并从备用账号补位。启用后可把业务 Key 绑定到专用分组。</p>
          <div class="pool-inline-actions">
            <ZButton size="small" @click="rotationOpen = true">轮转设置</ZButton>
            <ZButton v-if="rotation.record.settings?.enabled" size="small" variant="text" :loading="syncing" @click="syncRotation">立即评估</ZButton>
          </div>
        </section>
      </div>

      <PoolRotationDialog v-if="rotation" v-model="rotationOpen" :rotation="rotation" :from-key="!!clientKeyId" :scope-accounts="accounts" :directory="data.directory" @saved="rotationSaved" />
      <HostDialog v-model="scheduleOpen" title="周额度重置排期" width="34rem" :draggable="false" @closed="scheduleClosed">
        <template #header="{ titleId }"><h2 :id="titleId">周额度重置排期</h2></template>
        <ol class="pool-reset-list pool-full-schedule">
          <li v-for="event in schedule" :key="event.account.id" :data-pending="event.pending">
            <button type="button" class="pool-reset-entry" @click="inspect(event.account.id)">
              <span><strong>{{ event.account.name }}</strong><small>{{ dateTime(event.at) }}</small></span>
              <small>{{ event.pending ? '待确认' : timeUntil(event.at, now) }}</small>
            </button>
          </li>
        </ol>
      </HostDialog>
      <HostDialog v-model="accountOpen" :title="focused?.name ?? '账号额度'" width="35rem" :draggable="false">
        <template #header="{ titleId }"><h2 :id="titleId">{{ focused?.name ?? '账号额度' }}</h2></template>
        <div v-if="focused" class="pool-account-detail">
          <div class="pool-account-detail-label"><span class="pool-status" :data-status="focused.quota.status">{{ statusLabel[focused.quota.status] }}</span><span>{{ planLabel(focused.history.plan) }}</span><small v-if="rotation?.record.members.includes(focused.id)">轮转在组</small></div>
          <small v-if="focused.history.planInferred">套餐来自该账号近期的额度历史</small>
          <small>{{ focused.email || focused.id }}</small>
          <dl class="pool-account-detail-windows">
            <div><dt>周额度余量</dt><dd>{{ percent(weeklyRemaining(focused)) }}</dd><small>预计重置 {{ dateTime(focused.quota.weekly?.resetAtMs) }}</small></div>
            <div><dt>五小时已用</dt><dd>{{ percent(focused.quota.short?.used) }}</dd><small>预计重置 {{ dateTime(focused.quota.short?.resetAtMs) }}</small></div>
          </dl>
          <dl class="pool-rotation-notes"><div><dt>额度观测时间</dt><dd>{{ dateTime(focused.quota.observedAtMs) }}</dd></div><div><dt>过去 24 小时观测用量</dt><dd>{{ focused.history.usedDay == null ? '—' : `${amount(focused.history.usedDay)} 个百分点` }}</dd></div></dl>
          <p v-if="focused.quota.status === 'resetPending'" class="pool-data-note">预计重置时间已过，等待 CPR 读到新的额度观测。</p>
          <p v-if="feedback" class="muted" role="status">{{ feedback }}</p>
          <p v-if="actionError" class="muted" role="alert">{{ actionError }}</p>
        </div>
        <template #footer><ZButton @click="accountOpen = false">关闭</ZButton><ZButton type="primary" :disabled="!focused?.enabled || reading" :loading="!!refreshProgress" @click="focused && refreshQuotas([focused.id])">查询此账号额度</ZButton></template>
      </HostDialog>
    </template>
  </section>
</template>
