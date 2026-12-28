<script setup lang="ts">
import {
  ZButton,
  ZCheckbox,
  ZSelect,
  ZInputNumber,
  ZSegmented,
  ZDialog,
  ZTextarea,
  ZCard,
  ZEmpty,
} from '@codex-proxy/ui'
import {
  RefreshCw,
  MoreHorizontal,
  SlidersHorizontal,
  History,
  ListFilter,
  CalendarClock,
  ChevronDown,
  RotateCcw,
  Download,
  ChartNoAxesCombined,
  Users,
  LayoutDashboard,
  CloudDownload,
  Calculator,
  Settings,
} from '@lucide/vue'
import { ref, shallowRef, computed, watch, nextTick, onUnmounted } from 'vue'
import { trackDialogViewport } from '../src/dialogViewport'
import { post, usePool } from './data'
import { deferredCheck, needsCheck, type Outcome } from './refresh'
import {
  summarize,
  inspect,
  label,
  planName,
  time,
  num,
  hour,
  windows,
  type Account,
} from './metrics'
import { useCompactTable } from './layout'
import Paged from './Paged.vue'
import Capacity from './Capacity.vue'
import Operations from './Operations.vue'
import Analysis from './Analysis.vue'
import Subscription from './Subscription.vue'
import Pricing from './Pricing.vue'
import Journal from './Journal.vue'
import Dashboard from './Dashboard.vue'
import { updateJournal } from './journal'
import { consumption, type Balances, useLimits, effectiveTotals } from './limits'
import { clearReports, recompute, activeReports, lastReport, useBackgroundReports } from './reports'
import AccountPanel from './AccountPanel.vue'
import Accounts from './Accounts.vue'
import Views from './Views.vue'
import { profiles, subset, type View } from './portfolio'
const {
  rows,
  monitor,
  key,
  keys,
  instance,
  background,
  syncNumber,
  warning,
  interval,
  end,
  status,
  error,
  busy,
  failed,
  report,
  lastResults,
  usage,
  usageError,
  load,
  loadUsage,
  refresh,
  bindings,
} = usePool()
const pages = [
  { label: '总览', value: '总览', icon: LayoutDashboard },
  { label: '账号', value: '账号', icon: Users },
  { label: '分析', value: '分析', icon: ChartNoAxesCombined },
  { label: '订阅', value: '订阅', icon: Calculator },
  { label: '设置', value: '设置', icon: Settings },
]
const scenarios = [
  { value: 'normal', label: '常态' },
  { value: 'median', label: '7 天中位数' },
  { value: 'high', label: '7 天高负载' },
  { value: 'rhythm', label: '按请求分布' },
  { value: 'observed', label: '按观测速率' },
  { value: 'busy', label: '忙时模拟' },
  { value: 'custom', label: '自定义' },
]
const scheduleOpen = ref(false)
const scheduleHorizon = ref(24)
const settingsPage = ref('成本设置'),
  pricingMounted = ref(false)
const subscriptionStart = ref('成本与收支'),
  analysisStart = ref('缓存分布')
const autoSummary = ref('显示概况')
function open(target: string) {
  if (target === '趋势' || target === '公益站') {
    analysisStart.value = target
    tab.value = '分析'
  } else if (target === '设置') {
    settingsPage.value = '成本设置'
    tab.value = '设置'
  } else {
    subscriptionStart.value = target
    tab.value = '订阅'
  }
}
const expanded = ref(false)
type Maintenance = { enabled: boolean; version: number | null }
const policy = ref<Maintenance>()
const pendingPolicy = ref(false)
const policyError = ref('')
async function setPolicy(change = false) {
  if (pendingPolicy.value) return
  pendingPolicy.value = true
  try {
    const p = await post<Maintenance>(
      'maintenance',
      change ? { enabled: !policy.value?.enabled, version: policy.value?.version } : {},
    )
    if (typeof p.enabled !== 'boolean') throw Error()
    policy.value = p
    policyError.value = ''
  } catch {
    policyError.value = '未能读取或保存后台设置，请刷新后重试'
  } finally {
    pendingPolicy.value = false
  }
}
watch(settingsPage, (v) => {
  if (v === '统计偏好') void setPolicy()
})
const toolsOpen = ref(false)
const blendOpen = ref(false)
const editing = ref(false)
const reportOptions = [
  { value: 'auto', label: '跟随快照' },
  ...[1, 3, 5, 15, 30].map((n) => ({ value: String(n), label: '每 ' + n + ' 分钟' })),
  { value: 'off', label: '按需计算' },
]
const frequencyOptions = [
  { value: 'adaptive', label: '智能刷新' },
  ...[1, 3, 5, 15].map((n) => ({ value: String(n), label: '每 ' + n + ' 分钟' })),
  { value: 'manual', label: '仅手动刷新' },
]
for (const flag of [toolsOpen, blendOpen])
  watch(flag, (v, _, cleanup) => {
    if (v) cleanup(trackDialogViewport())
  })

const tab = ref('总览'),
  mode = ref('normal'),
  horizon = ref(24),
  now = ref(Date.now())
const period = computed(() =>
  horizon.value === 5 ? ('5h' as const) : horizon.value === 168 ? (7 as const) : (1 as const),
)
watch(tab, (v, last) => {
  if (v === '设置') pricingMounted.value = true
  if (last === '分析') analysisStart.value = '缓存分布'
  if (last === '订阅') subscriptionStart.value = '成本与收支'
  scheduleOpen.value = false
  expanded.value = false
})
let checkedDay = -1
watch([key, instance, error], () => clearReports())
watch([end, status, key], () => {
  if (status.value) return
  const day = Math.floor(end.value / 86400000)
  if (!key.value && !error.value && day > 0 && day !== checkedDay) {
    checkedDay = day
    void updateJournal('sync')
  }
})
const cacheCleared = ref(false)
function reloadSnapshot() {
  clearReports()
  void load()
}
function dropCache() {
  clearReports()
  cacheCleared.value = true
}
watch(tab, () => {
  cacheCleared.value = false
})
const clock = setInterval(() => (now.value = Date.now()), 15000)
const balances = shallowRef<Balances>()
const deduct = computed(() => consumption(balances.value))
const accounts = computed(() =>
  rows.value.map((row) => inspect(row, Math.max(end.value, now.value), deduct.value)),
)
const plans = computed(() =>
  [...new Set(accounts.value.map((a) => (a.classified ? a.plan : '')))].sort(),
)
const selected = ref('*')
const group = ref(''),
  activity = ref('all'),
  picked = ref<string[]>([]),
  only = ref(false)
const groupIds = computed(() => [...new Set(rows.value.flatMap((r) => r.groups ?? []))].sort())
const allProfiles = computed(() => profiles(accounts.value, usage.value))
const lookup = computed(() => new Map(allProfiles.value.map((p) => [p.id, p])))
const selection = computed(() => new Set(picked.value))
const narrowed = computed(
  () => only.value || !!group.value || selected.value !== '*' || activity.value !== 'all',
)
const matching = computed(() =>
  allProfiles.value.filter((p) => {
    const a = p.a
    return (
      (selected.value === '*' || (a.classified ? a.plan : '') === selected.value) &&
      (!group.value ||
        (group.value === '-' ? !a.row.groups?.length : a.row.groups?.includes(group.value))) &&
      (activity.value === 'all' ||
        (activity.value === 'active' ? !!p.requests : !usage.value?.partial && p.requests === 0))
    )
  }),
)
const shown = computed(() =>
  only.value ? matching.value.filter((p) => selection.value.has(p.id)) : matching.value,
)
const filtered = computed(() => shown.value.map((p) => p.a))
const scopedUsage = computed(() =>
  usage.value && narrowed.value
    ? subset(usage.value, new Set(shown.value.map((p) => p.id)))
    : usage.value,
)
function pick(ids: string[]) {
  picked.value = ids
  if (!ids.length) only.value = false
}
function apply(v: View) {
  const different = key.value !== v.key
  key.value = v.key
  group.value = v.group
  selected.value = v.plan
  activity.value = v.activity
  pick(v.ids)
  only.value = !!v.ids.length
  if (different) void load(true)
}
function reset() {
  apply({ name: '', key: '', group: '', activity: 'all', plan: '*', ids: [] })
}
const currentView = computed(() => ({
  key: key.value,
  group: group.value,
  activity: activity.value,
  plan: selected.value,
  ids: only.value ? picked.value : [],
}))
const active = computed(() => filtered.value.filter((a) => a.row.enabled))
const scope = computed(() => JSON.stringify([instance.value, currentView.value]))
const scenario = ref('')
const showingCapacity = computed(
  () =>
    !key.value &&
    ((tab.value === '总览' && autoSummary.value === '显示概况') || tab.value === '账号'),
)
const firstModel = ref(''),
  secondModel = ref(''),
  weight = ref(50)
const activeScenario = computed(() =>
  showingCapacity.value && tab.value === '总览' ? scenario.value : '',
)
const blend = computed(() =>
  activeScenario.value === 'mix'
    ? { first: firstModel.value, second: secondModel.value, weight: weight.value / 100 }
    : undefined,
)
const model = computed(() =>
  blend.value
    ? firstModel.value +
      ' ' +
      weight.value +
      '% + ' +
      secondModel.value +
      ' ' +
      (100 - weight.value) +
      '%'
    : activeScenario.value,
)
watch(scope, () => {
  scenario.value = ''
})
const {
  estimates,
  issue: limitIssue,
  models,
} = useLimits(
  filtered,
  computed(() => (showingCapacity.value && !error.value ? end.value : 0)),
  scope,
  model,
  blend,
  balances,
)
watch(scenario, (value) => {
  if (value === 'mix') {
    firstModel.value = models.value[0]
    secondModel.value = models.value[1]
    weight.value = 50
    blendOpen.value = true
  }
})
const modelOptions = computed(() =>
  [
    ...new Set([
      ...models.value,
      ...(scenario.value === 'mix' ? [firstModel.value, secondModel.value] : [scenario.value]),
    ]),
  ]
    .filter(Boolean)
    .map((value) => ({ value, label: value })),
)
const groups = computed(() => {
  const result = new Map<string, Account[]>()
  for (const a of active.value) {
    const p = a.classified ? a.plan : ''
    if (!result.has(p)) result.set(p, [])
    result.get(p)!.push(a)
  }
  return [...result]
    .sort(([a], [b]) => Number(!a) - Number(!b) || a.localeCompare(b))
    .map(([plan, rows]) => ({ plan, rows }))
})
const counts = computed(() =>
  ['有余量', '受限', '预计耗尽', '待确认', '停用'].map((state) => ({
    state,
    ids: filtered.value.filter((a) => a.state === state).map((a) => a.row.id),
  })),
)
const scheduleFilter = ref('全部')
watch(scheduleOpen, (open) => {
  if (!open) scheduleFilter.value = '全部'
})

const schedule = computed(() => {
  const items = new Map<
    number,
    { accounts: Set<string>; released: Set<string>; titles: Set<string> }
  >()
  for (const a of active.value)
    for (const k of windows) {
      const w = a[k]
      if (
        !w.reset ||
        w.reset <= now.value ||
        w.reset > end.value + scheduleHorizon.value * hour ||
        w.reason
      )
        continue
      const filter = scheduleFilter.value
      if (filter === '可能恢复' ? a.recovery !== w.reset : filter !== '全部' && filter !== label[k])
        continue
      const slot = Math.floor(w.reset / 60000) * 60000
      if (!items.has(slot))
        items.set(slot, { accounts: new Set(), released: new Set(), titles: new Set() })
      const item = items.get(slot)!
      item.accounts.add(a.row.id)
      item.titles.add(label[k] + (w.basis === '预计重置' ? ' · 推算' : ''))
      if (a.recovery === w.reset) item.released.add(a.row.id)
    }
  return [...items].sort((a, b) => a[0] - b[0])
})
const dialog = ref<{ focus: () => void }>()
const accountTable = ref<InstanceType<typeof Accounts>>()
const drawer = ref(false),
  title = ref(''),
  ids = ref(new Set<string>()),
  limit = ref(40)
const detail = computed(() => accounts.value.filter((a) => ids.value.has(a.row.id)))
let release: (() => void) | undefined
function show(list: string[], heading: string) {
  ids.value = new Set(list)
  title.value = heading
  limit.value = 40
  if (drawer.value) void nextTick(() => dialog.value?.focus())
  drawer.value = true
}
function inspectSelection() {
  pick(detail.value.map((a) => a.row.id))
  only.value = true
  drawer.value = false
  tab.value = '账号'
}
function queryOne(id: string) {
  drawer.value = false
  void refresh([id])
}
watch(drawer, (open) => {
  release?.()
  release = open ? trackDialogViewport() : undefined
})
onUnmounted(() => {
  clearInterval(clock)
  release?.()
})
function reason(a: Account) {
  return a.anonymous
    ? '受限窗口未知'
    : windows
        .filter((k) => a[k].limited)
        .map((k) => label[k] + ' 受限')
        .join('、') || a.state
}
watch([tab, analysisStart, status, end, activity, mode], () => {
  if (
    (tab.value === '账号' ||
      (tab.value === '分析' && ['缓存分布', '低命中请求'].includes(analysisStart.value)) ||
      activity.value !== 'all' ||
      (tab.value === '总览' && mode.value === 'rhythm')) &&
    !status.value
  )
    void loadUsage()
})
const unclassified = computed(() => active.value.filter((a) => !a.classified).length)
const inferred = computed(
  () => active.value.filter((a) => a.classified && a.origin === '额度历史' && !a.current).length,
)
const retryIds = computed(() =>
  failed.value.filter((id) => active.value.some((a) => a.row.id === id)),
)
const reportLabels: Outcome[] = ['更新成功', '额度未变', '无新观测', '查询失败', '待核对']
const results = computed(() =>
  reportLabels
    .map((label) => ({
      label,
      ids: accounts.value
        .filter((a) => report.value.get(a.row.id)?.outcome === label)
        .map((a) => a.row.id),
    }))
    .filter((v) => v.ids.length),
)
const pendingChecks = computed(() =>
  active.value
    .filter(needsCheck)
    .sort((a, b) => Number(b.state === '预计耗尽') - Number(a.state === '预计耗尽')),
)
const paused = computed(
  () =>
    new Set(
      pendingChecks.value
        .filter((a) =>
          deferredCheck(a, lastResults.value.get(a.row.id), Math.max(now.value, Date.now())),
        )
        .map((a) => a.row.id),
    ),
)
const stale = computed(() =>
  pendingChecks.value
    .filter((a) => !paused.value.has(a.row.id) && !failed.value.includes(a.row.id))
    .map((a) => a.row.id),
)
const latestQuery = computed(() => Math.max(0, ...[...report.value.values()].map((r) => r.at)))
function receipt() {
  show([], '上次查询 · ' + stamp(latestQuery.value))
}
watch(busy, (running, wasRunning) => {
  if (
    wasRunning &&
    !running &&
    !drawer.value &&
    (results.value.length || retryIds.value.length) &&
    !document.querySelector('[aria-modal="true"]:not(:has([data-pool-drawer]))')
  )
    receipt()
})
function retryFailed() {
  drawer.value = false
  void refresh(retryIds.value)
}
const noUpdate = computed(() => results.value.find((r) => r.label === '无新观测')?.ids ?? [])
const stamp = (at: number | null) =>
  at
    ? new Date(at).toLocaleTimeString('zh-CN', {
        hour12: false,
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
      })
    : '无'
const soon = computed(() =>
  active.value.filter(
    (a) => a.week.left !== null && a.week.left >= 50 && a.week.reset! <= now.value + 24 * hour,
  ),
)
const blocked = computed(() => active.value.filter((a) => a.short.limited && a.week.left))
function observedRate(id: string) {
  const p = lookup.value.get(id)
  if (!p?.rate || p.week === null || !p.reset || p.week <= 0 || p.a.state !== '有余量') return ''
  const hours = p.week / p.rate
  return (
    '周窗 ' +
    num(p.rate) +
    ' 个百分点/小时 · ' +
    (hours * hour + end.value < p.reset
      ? '预计 ' + time(end.value + hours * hour) + ' 用尽'
      : '重置前有余量')
  )
}
const subscription = ref<InstanceType<typeof Subscription>>()
const exported = ref('')
function exportSummary() {
  exported.value = JSON.stringify(
    {
      asOf: time(end.value),
      scenario: model.value || undefined,
      subscription: subscription.value?.summary(),
      counts: counts.value.map((c) => [c.state, c.ids.length]),
      plans: groups.value.map((g) => ({
        plan: planName(g.plan),
        accounts: g.rows.length,
        effective: estimates.value.size
          ? (({ usd, shares, week }) => ({ usd, shares, week }))(
              effectiveTotals(g.rows, estimates.value),
            )
          : undefined,
        historicalPlans: g.rows.filter((a) => a.classified && a.origin === '额度历史' && !a.current)
          .length,
        windows: windows.map((k) => {
          const s = summarize(g.rows, k, end.value)
          return {
            window: label[k],
            valid: s.known,
            estimatedShares: g.plan && (s.known || s.references) ? s.estimatedShares : null,
            inferredAccounts: s.references,
            inferredShares: s.referenceShares,
            bySource: Object.fromEntries(
              ['闲置推算', '用量推算', '预计重置'].map((source) => [
                source,
                g.rows.filter((a) => a.row.enabled && a[k].basis === source).length,
              ]),
            ),
            averageRemainingPercent: s.average,
            applicable: s.applicable,
            unknown: s.unknown,
            shares: g.plan && s.known ? s.shares : null,
            observed24h: g.plan && s.samples ? s.total / 100 : null,
          }
        }),
      })),
      requests24h: scopedUsage.value?.total.requests ?? null,
    },
    null,
    2,
  )
  void show([], '导出统计摘要')
}
const compact = useCompactTable()
const filterCount = computed(
  () =>
    Number(selected.value !== '*') +
    Number(!!group.value) +
    Number(activity.value !== 'all') +
    Number(only.value),
)
const projecting = computed(() => tab.value === '总览')
const covered = computed(() => rows.value.filter((a) => a.week && a.short).length)
const { cadence, preparing, preparationError, preparedAt, prepare } = useBackgroundReports(
  computed(() => filtered.value.map((a) => a.row.id).sort()),
  end,
  key,
  scope,
  loadUsage,
  computed(
    () =>
      !!status.value ||
      busy.value ||
      !!error.value ||
      !!warning.value ||
      (activity.value !== 'all' && (!usage.value || !!usage.value.partial)) ||
      autoSummary.value === '仅看额度',
  ),
)
function onPricingSaved() {
  clearReports()
  if (cadence.value !== 'off') void nextTick(() => prepare())
}
function runReports() {
  recompute()
  if (cadence.value !== 'off') void nextTick(() => prepare(true))
}
let afterTools: (() => void) | undefined
function fromMenu(action: () => void) {
  afterTools = action
  toolsOpen.value = false
}
function finishTools() {
  const run = afterTools
  afterTools = undefined
  if (run) void nextTick(run)
}
function queryMissing() {
  const list = stale.value
  fromMenu(() => {
    if (!busy.value && !status.value && !error.value) void refresh(list)
  })
}
</script>
<template>
  <main>
    <header class="line">
      <ZSegmented
        :size="compact ? 'small' : 'default'"
        aria-label="账号池页面"
        v-model="tab"
        :options="compact ? pages.map(({ label, value }) => ({ label, value })) : pages"
      />
      <div class="controls top-actions">
        <template v-if="!projecting && tab !== '账号' && (tab !== '设置' || key)"
          ><ZButton
            size="small"
            variant="text"
            aria-controls="pool-filters"
            :aria-expanded="expanded"
            @click="expanded = !expanded"
          >
            <ListFilter :size="15" />{{
              key ? keys.find((k) => k.id === key)?.name || '业务 Key' : '筛选'
            }}{{ filterCount ? ' · ' + filterCount : '' }}
          </ZButton>
          <ZButton
            v-if="!expanded && (key || narrowed)"
            variant="text"
            size="small"
            aria-label="清除筛选"
            :disabled="busy"
            @click="reset"
            ><RotateCcw :size="14" /></ZButton
        ></template>
        <button
          class="updated"
          aria-label="查看更新时间和设置"
          :title="
            '同步 CPR 记录（各账号额度观测时间见详情） ' +
            time(end) +
            ' · 最近重算 ' +
            (lastReport ? time(lastReport) : '—') +
            ' · 点击设置刷新与重算'
          "
          @click="toolsOpen = true"
        >
          <span
            class="signal"
            :class="{
              syncing: background || preparing || activeReports,
              problem: warning || error || preparationError,
            }"
          ></span>
          <span role="status"
            >{{ background ? '同步中' : end ? stamp(end).slice(0, 5) + ' 同步' : '正在读取' }}
            <span class="visually-hidden">历史覆盖 {{ covered }} / {{ rows.length }}</span></span
          >
        </button>
        <ZButton
          size="small"
          class="refresh-button"
          variant="text"
          aria-label="重新计算"
          title="重新计算当前快照的报表"
          :disabled="busy || !!status || !!activeReports || preparing"
          @click="runReports"
          ><RefreshCw :size="15"
        /></ZButton>
        <ZButton
          size="small"
          variant="text"
          title="通过 CPR 向上游查询当前范围"
          :loading="busy"
          @click="refresh(active.map((a) => a.row.id))"
          :disabled="busy || !!status || !active.length || !!error"
          ><CloudDownload :size="15" />查询额度 ({{ active.length }})</ZButton
        >
        <ZButton
          size="small"
          variant="text"
          aria-label="更新与更多"
          title="重新读取、自动重算与导出"
          @click="toolsOpen = true"
          ><MoreHorizontal :size="18"
        /></ZButton>
      </div>
    </header>
    <div v-if="projecting" class="scope-bar">
      <div class="scope-left">
        <ZButton
          aria-controls="pool-filters"
          :aria-expanded="expanded"
          size="small"
          variant="text"
          @click="expanded = !expanded"
          >{{
            key
              ? keys.find((k) => k.id === key)?.name || '业务 Key'
              : filterCount
                ? '已筛选账号'
                : '全部账号'
          }}
          · {{ filtered.length }} <ChevronDown :size="14" :class="{ flipped: expanded }"
        /></ZButton>
        <ZCheckbox v-if="picked.length" v-model="only" :disabled="busy"
          ><template #label>仅看已选 ({{ picked.length }})</template></ZCheckbox
        >
        <ZButton
          v-if="!expanded && (key || narrowed || picked.length)"
          variant="text"
          size="small"
          aria-label="清除筛选"
          title="清除筛选"
          @click="reset"
          :disabled="busy"
          ><RotateCcw :size="14"
        /></ZButton>
      </div>
      <div
        v-if="projecting && counts.some((c) => c.state === '停用' && c.ids.length)"
        class="pool-state"
      >
        <ZButton
          v-for="c in counts.filter((v) => v.state === '停用' && v.ids.length)"
          :key="c.state"
          variant="text"
          size="small"
          :type="
            c.state === '有余量'
              ? 'success'
              : c.state === '受限'
                ? 'danger'
                : c.state === '待确认' || c.state === '预计耗尽'
                  ? 'warning'
                  : 'default'
          "
          :disabled="!c.ids.length"
          @click="show(c.ids, c.state)"
          >{{ c.state }} {{ c.ids.length }}</ZButton
        >
      </div>
      <div v-if="projecting" class="forecast-new">
        <ZSelect
          size="small"
          v-if="showingCapacity"
          :disabled="!models.length && !scenario"
          class="model-forecast"
          aria-label="预测模型"
          v-model="scenario"
          :filterable="models.length > 6"
          :options="[
            { value: '', label: '近期模型组合' },
            ...(models.length > 1 || scenario === 'mix'
              ? [{ value: 'mix', label: '自定义模型组合' }]
              : []),
            ...modelOptions,
          ]"
        />
        <ZButton
          v-if="blend"
          size="small"
          aria-label="调整比例"
          variant="text"
          @click="blendOpen = true"
          ><SlidersHorizontal :size="15"
        /></ZButton>
        <ZSelect size="small" aria-label="情景" v-model="mode" :options="scenarios" />
        <ZSegmented
          class="period"
          size="small"
          aria-label="预测范围"
          :model-value="String(horizon)"
          @update:model-value="horizon = Number($event)"
          :options="
            [5, 24, 168].map((value) => ({
              value: String(value),
              label: value === 168 ? '7 天' : value + ' 小时',
            }))
          "
        />
      </div>
    </div>
    <section v-if="expanded" class="scope-panel controls" id="pool-filters" aria-label="筛选账号">
      <div class="line">
        <b>匹配 {{ filtered.length }} / {{ rows.length }} 个账号</b
        ><ZButton variant="link" @click="reset">清除筛选</ZButton>
      </div>
      <ZSelect
        v-if="plans.length > 1 || selected !== '*'"
        class="filter"
        size="small"
        @change="pick([])"
        v-model="selected"
        aria-label="套餐"
        :disabled="busy || !!status"
        :options="[
          { value: '*', label: '全部套餐' },
          ...[...new Set([...plans, selected])]
            .filter((p) => p !== '*')
            .map((p) => ({
              value: p,
              label: planName(p) + (plans.includes(p) ? '' : ' · 暂无'),
            })),
        ]"
      />
      <ZSelect
        v-if="groupIds.length || group"
        class="filter"
        size="small"
        aria-label="账号分组"
        v-model="group"
        @change="pick([])"
        :disabled="busy"
        :filterable="groupIds.length > 6"
        :options="[
          { value: '', label: '全部分组' },
          { value: '-', label: '未分组' },
          ...[...new Set([...groupIds, group])]
            .filter((id) => id && id !== '-')
            .map((id) => ({ value: id, label: groupIds.includes(id) ? id : '分组已不可见' })),
        ]"
      />
      <ZSelect
        class="filter"
        size="small"
        aria-label="请求活跃度"
        v-model="activity"
        @change="pick([])"
        :disabled="busy"
        :options="[
          { value: 'all', label: '全部活跃度' },
          { value: 'active', label: '24h 有请求' },
          { value: 'idle', label: '24h 无请求' },
        ]"
      />

      <Views
        :current="currentView"
        :disabled="busy || !!status"
        @apply="
          (v) => {
            apply(v)
            expanded = false
          }
        "
      />
      <small v-if="key"
        >Key 显式绑定 · {{ bindings?.join('、') || (bindings ? '无显式分组' : '未能读取') }}</small
      >
    </section>
    <ZDialog
      v-model="toolsOpen"
      @closed="finishTools"
      title="更新与更多"
      width="29rem"
      :draggable="false"
    >
      <div class="stack tool-panel">
        <div class="line">
          <b>账号快照</b><span>{{ time(end) }} · 历史 {{ covered }} / {{ rows.length }}</span>
        </div>
        <div class="line">
          <span>自动刷新</span
          ><ZSelect
            class="filter"
            aria-label="快照刷新频率"
            v-model="interval"
            :options="frequencyOptions"
          />
        </div>
        <div class="line">
          <span>后台重算</span
          ><ZSelect
            class="filter"
            aria-label="报表重算频率"
            v-model="cadence"
            :options="reportOptions"
          />
        </div>
        <small
          >报表最近完成 {{ lastReport ? time(lastReport) : '—' }} ·
          {{
            preparing
              ? '正在预计算'
              : preparedAt
                ? '预计算于 ' + time(preparedAt)
                : autoSummary === '仅看额度'
                  ? '仅看额度，已暂停'
                  : '本页打开时生效'
          }}</small
        >
        <small v-if="preparationError" class="warn">{{ preparationError }}</small>
        <div class="tools-grid">
          <ZButton
            :disabled="busy || !!status"
            @click="
              () => {
                toolsOpen = false
                reloadSnapshot()
              }
            "
            ><RefreshCw :size="15" />重新读取</ZButton
          >
          <ZButton
            :disabled="busy || !!status || !!activeReports || preparing"
            @click="
              () => {
                toolsOpen = false
                runReports()
              }
            "
            ><Calculator :size="15" />重算报表</ZButton
          >
          <ZButton @click="fromMenu(exportSummary)"><Download :size="15" />导出统计摘要</ZButton>
          <ZButton
            v-if="results.length || paused.size || retryIds.length"
            @click="fromMenu(receipt)"
            ><History :size="15" />上次查询</ZButton
          >
          <ZButton v-if="stale.length" :disabled="busy || !!status || !!error" @click="queryMissing"
            >补查待确认或低余量 ({{ stale.length }})</ZButton
          >
        </div>
        <small>本页可见时自动更新。查询额度和补查会访问上游。</small>
      </div>
    </ZDialog>
    <ZDialog v-model="blendOpen" title="模型组合" width="30rem" :draggable="false">
      <div v-if="blend" class="controls blend-controls">
        <span>按 Token 分配</span>
        <ZSelect
          class="blend-select"
          v-model="firstModel"
          aria-label="第一模型"
          :options="modelOptions.filter((o) => o.value !== secondModel)"
        />
        <ZInputNumber
          class="daily"
          v-model="weight"
          aria-label="第一模型占比"
          :min="1"
          :max="99"
          unit="%"
        />
        <ZSelect
          class="blend-select"
          v-model="secondModel"
          aria-label="第二模型"
          :options="modelOptions.filter((o) => o.value !== firstModel)"
        />
        <span>{{ 100 - weight }}%</span>
      </div>

      <small>按非缓存输入与输出总量分配，使用近 7 天同档位样本。</small>
      <template #footer
        ><ZButton type="primary" @click="blendOpen = false">完成配置</ZButton></template
      >
    </ZDialog>
    <p v-if="only && shown.length < picked.length && !status">
      已选 {{ picked.length }} 个，当前匹配 {{ shown.length }} 个，仅分析仍在范围内的账号。
    </p>
    <p v-if="activity !== 'all' && !usage">
      {{ usageError || '正在读取请求记录…'
      }}<ZButton v-if="usageError" @click="loadUsage">重试</ZButton>
    </p>
    <p v-if="activity !== 'all' && usage?.partial" class="warn">
      请求记录不完整，无法判定无请求账号。
    </p>
    <p v-if="error" class="warn">{{ error }}</p>
    <p v-if="warning" class="warn">{{ warning }} · {{ time(end) }}</p>
    <div class="loading-surface" aria-label="正在载入账号快照" v-if="!end && status">
      <i /><i /><i />
    </div>

    <p
      v-if="
        accounts.some((a) => a.row.retained || a.week.history?.partial || a.short.history?.partial)
      "
      class="warn"
    >
      部分数据为旧快照或历史不完整，详情可查。
    </p>
    <ZCard
      v-if="scheduleOpen"
      id="reset-list"
      padding="compact"
      title="重置排期"
      class="schedule-card"
    >
      <template #actions>
        <div class="controls">
          <ZSelect
            class="filter"
            aria-label="排期范围"
            v-model="scheduleHorizon"
            :options="
              [5, 24, 168].map((value) => ({
                value,
                label: value === 168 ? '7 天' : value + ' 小时',
              }))
            "
          />
          <ZSelect
            class="filter"
            aria-label="排期筛选"
            v-model="scheduleFilter"
            :options="
              ['全部', '5H', '周额度', '可能恢复'].map((value) => ({ value, label: value }))
            "
          /></div
      ></template>
      <p v-if="!schedule.length && scheduleFilter === '全部'">所选时段内暂无可信重置</p>
      <Paged
        v-else
        :key="[key, selected, scheduleHorizon, scheduleFilter].join('|')"
        :items="schedule"
        label="重置排期"
        v-slot="{ rows: slots }"
      >
        <div class="slots" role="group" aria-label="按时间查看重置">
          <button
            type="button"
            v-for="[at, slot] in slots"
            :key="at"
            @click="show([...slot.accounts], time(at) + ' · 重置排期')"
          >
            <span
              ><b>{{ time(at) }}</b
              ><span>{{ [...slot.titles].join(' / ') }}</span></span
            >
            <span
              ><span>{{ slot.accounts.size }} 个账号</span>
              <span :class="{ recovering: slot.released.size }"
                >可能恢复 {{ slot.released.size }} 个</span
              ></span
            >
          </button>
        </div>
      </Paged>
      <div v-if="soon.length || blocked.length" class="controls">
        <ZButton
          variant="link"
          type="primary"
          v-if="soon.length"
          @click="
            show(
              soon.map((a) => a.row.id),
              '24 小时内周重置 · 余量至少一半',
            )
          "
        >
          {{ soon.length }} 个账号将在 24h 内重置，周余量仍 ≥ 50%
        </ZButton>
        <ZButton
          variant="link"
          type="primary"
          v-if="blocked.length"
          @click="
            show(
              blocked.map((a) => a.row.id),
              '5H 受限 · 周窗有余量',
            )
          "
        >
          {{ blocked.length }} 个账号周窗有余量，5H 已受限
        </ZButton>
      </div>
    </ZCard>
    <small v-if="tab === '总览' && limitIssue && !limitIssue.startsWith('正在')">{{
      limitIssue
    }}</small>
    <div
      class="controls"
      v-if="(tab === '总览' || tab === '账号') && end && !key && !narrowed && !error"
    >
      <ZButton size="small" @click="open('账号交付')">到期核对与采购台账</ZButton>
      <small
        >OAuth 停用
        {{ accounts.filter((a) => a.row.profile?.auth === 'oauth' && !a.row.enabled).length }} ·
        Free
        {{
          accounts.filter(
            (a) => a.row.profile?.auth === 'oauth' && a.row.profile.plan?.toLowerCase() === 'free',
          ).length
        }}（可重叠）</small
      >
      <ZButton size="small" variant="link" @click="open('公益站')">公益站分担与成功率</ZButton>
    </div>
    <template v-if="tab === '总览'">
      <p v-if="mode === 'rhythm' && usageError" class="warn">
        {{ usageError }} <ZButton @click="loadUsage">重试</ZButton>
      </p>
      <ZEmpty v-if="!groups.length" :title="status || '范围内暂无启用账号'">
        <template #action v-if="narrowed && !status"
          ><ZButton @click="reset" :disabled="busy">清除条件</ZButton></template
        >
      </ZEmpty>
      <Operations
        v-if="!groups.length && end && !key && !narrowed && !error"
        :rows="accounts"
        :end="end"
        @show="show"
      />
      <Capacity
        v-for="(g, index) in groups"
        :key="g.plan"
        :plan="g.plan"
        :demand-scope="{
          history: filtered,
          plan: g.plan,
          constrained: !key && !narrowed && monitor?.risks?.includes(g.plan),
          removed: !key && !narrowed ? monitor?.removed : undefined,
        }"
        :rows="g.rows"
        :usage="usage"
        :end="end"
        :mode="mode"
        :scenario="model"
        :horizon="horizon"
        :estimates="estimates"
        @show="show"
      >
        <Operations
          v-if="index === 0 && !key && !narrowed && !error"
          :rows="accounts"
          :end="end"
          @show="show"
        />
        <ZButton
          v-if="index === 0"
          size="small"
          variant="text"
          class="schedule-toggle"
          :aria-expanded="scheduleOpen"
          aria-controls="reset-list"
          @click="scheduleOpen = !scheduleOpen"
        >
          <CalendarClock :size="15" />{{ groups.length > 1 ? '全池' : '' }}重置排期 ·
          {{ schedule.length }} 个时点
          <ChevronDown :size="14" :class="{ flipped: scheduleOpen }" />
        </ZButton>
      </Capacity>
      <Dashboard
        :scope="scope"
        v-if="autoSummary === '显示概况'"
        :end="end"
        :accounts="filtered"
        :client-key="key"
        :days="period"
        :loading="(!!status && !background) || busy || (activity !== 'all' && !usage)"
        :error="error"
        :partial="activity !== 'all' && !!usage?.partial"
        @open="open"
      />
    </template>
    <Subscription
      :narrowed="narrowed"
      :sync-number="syncNumber"
      :scope="scope"
      ref="subscription"
      v-else-if="tab === '订阅'"
      :accounts="filtered"
      :initial="subscriptionStart"
      :initial-period="period"
      @settings="open('设置')"
      @scope-key="
        (id) => apply({ name: '', key: id, plan: '*', group: '', activity: 'all', ids: [] })
      "
      :client-key="key"
      :keys="keys"
      :end="end"
      :loading="(!!status && !background) || busy || (activity !== 'all' && !usage && !usageError)"
      :error="error || (activity !== 'all' ? usageError : '')"
      :partial="activity !== 'all' && !!usage?.partial"
      @show="show"
      @reset="apply({ name: '', key: '', plan: '*', group: '', activity: 'all', ids: [] })"
    />
    <Analysis
      @settings="open('设置')"
      :scope="scope"
      :partial="activity !== 'all' && !!usage?.partial"
      v-model:section="analysisStart"
      v-else-if="tab === '分析'"
      :end="end"
      :loading="(!!status && !background) || busy || (activity !== 'all' && !usage && !usageError)"
      @reset="apply({ name: '', key: '', plan: '*', group: '', activity: 'all', ids: [] })"
      :accounts="filtered"
      :narrowed="narrowed"
      :client-key="key"
      :keys="keys"
      :usage="scopedUsage"
      :error="
        error ||
        (activity !== 'all' || ['缓存分布', '低命中请求'].includes(analysisStart) ? usageError : '')
      "
      @retry="error ? load() : loadUsage()"
      @show="show"
    />
    <Accounts
      ref="accountTable"
      :now="Math.max(end, now)"
      :scope="scope"
      v-else-if="tab === '账号'"
      :estimates="estimates"
      :issue="key ? '切换至全部 Key 查看账号窗口估值' : limitIssue"
      :items="shown"
      :key="key + String(only)"
      :selected="picked"
      :usage="usage"
      :end="end"
      :error="error || usageError"
      @pick="pick"
      @show="show"
      @retry="error ? load() : loadUsage()"
      :scoped="!!key"
      :loading="!!status || busy || !!error"
    >
      <template #filters
        ><ZButton
          size="small"
          variant="text"
          aria-controls="pool-filters"
          :aria-expanded="expanded"
          @click="expanded = !expanded"
        >
          <ListFilter :size="15" />{{
            key ? keys.find((k) => k.id === key)?.name || '业务 Key' : '筛选'
          }}{{ filterCount ? ' · ' + filterCount : '' }}
        </ZButton>
        <ZButton
          v-if="!expanded && (key || narrowed)"
          variant="text"
          size="small"
          aria-label="清除筛选"
          :disabled="busy"
          @click="reset"
          ><RotateCcw :size="14"
        /></ZButton>
        <ZCheckbox v-if="picked.length" v-model="only" :disabled="busy"
          ><template #label>仅看已选 ({{ picked.length }})</template></ZCheckbox
        >
      </template>
      <template #schedule>
        <ZButton
          :title="schedule.length ? '最近重置 ' + time(schedule[0][0]) : '暂无重置时点'"
          size="small"
          variant="text"
          class="schedule-toggle"
          :aria-expanded="scheduleOpen"
          aria-controls="reset-list"
          @click="scheduleOpen = !scheduleOpen"
        >
          <CalendarClock :size="15" />重置排期 · {{ schedule.length }} 个时点
          <ChevronDown :size="14" :class="{ flipped: scheduleOpen }" />
        </ZButton>
      </template>
    </Accounts>
    <ZSegmented
      class="section-switch"
      v-if="tab === '设置'"
      aria-label="设置分类"
      v-model="settingsPage"
      :options="['成本设置', '统计偏好', '数据管理'].map((value) => ({ label: value, value }))"
    />
    <Pricing
      v-if="pricingMounted"
      v-show="tab === '设置' && settingsPage === '成本设置'"
      :accounts="accounts"
      :keys="keys"
      :scoped="!!key"
      :disabled="!!status || busy || !!error"
      @saved="onPricingSaved"
      @reset="apply({ name: '', key: '', plan: '*', group: '', activity: 'all', ids: [] })"
    />
    <ZCard
      v-if="tab === '设置' && settingsPage === '统计偏好'"
      title="本次浏览偏好"
      class="preferences"
    >
      <div class="stack">
        <div class="line">
          <span>总览内容</span
          ><ZSegmented
            v-model="autoSummary"
            aria-label="总览统计"
            :options="['显示概况', '仅看额度'].map((value) => ({ label: value, value }))"
          />
        </div>
        <div class="line">
          <span>前台同步</span>
          <ZSelect
            v-model="interval"
            aria-label="自动刷新"
            class="filter"
            :options="frequencyOptions"
          />
        </div>
        <small>智能刷新每 3 分钟同步，临近重置每分钟同步。弹窗或输入期间暂停。</small>
        <div class="line">
          <span>后台重算</span
          ><ZSelect
            class="filter"
            aria-label="后台重算频率"
            v-model="cadence"
            :options="reportOptions"
          />
        </div>
        <small>按需计算只在打开报表时读取。仅看额度时暂停预计算。</small>
        <small>刷新页面后恢复默认偏好。</small>
      </div>
    </ZCard>
    <ZCard
      v-if="tab === '设置' && settingsPage === '统计偏好'"
      title="插件后台 · 离开页面后"
      class="preferences"
    >
      <div class="stack">
        <p>
          首次读取全部账号后，CPR 定期维护会更新最近使用的总览数据，间隔至少 3 分钟。适用于 100
          个账号以内的全池，重启插件后重新建立缓存。
        </p>
        <div class="line">
          <b>自动补查额度 · {{ policy ? (policy.enabled ? '开启' : '关闭') : '读取中' }}</b>
          <ZButton :disabled="!policy || pendingPolicy" @click="setPolicy(true)">{{
            policy?.enabled ? '关闭补查' : '开启补查'
          }}</ZButton>
        </div>
        <small
          >此设置对整个插件生效。开启后仅在 5H 观测超过 30
          分钟、仍有使用且消耗不完整时向上游查询。每轮最多 2 个账号，同一观测只尝试一次。</small
        >
        <span class="warn" v-if="policyError">{{ policyError }}</span>
      </div></ZCard
    >
    <template v-if="tab === '设置' && settingsPage === '数据管理'">
      <ZCard
        title="报表缓存"
        description="本页复用最近 32 份报表。账号交付单独保留最多 1,000 个账号，10 分钟后后台更新。重新读取将更新快照并清除缓存，重新计算基于现有快照更新报表。"
      >
        <template #actions
          ><ZButton :disabled="busy || !!status || !!activeReports" @click="dropCache">{{
            cacheCleared ? '缓存已清除' : '清除缓存'
          }}</ZButton></template
        ></ZCard
      >
      <Journal v-if="!key" manage /><ZButton
        v-else
        @click="apply({ name: '', key: '', plan: '*', group: '', activity: 'all', ids: [] })"
        >切换到全部账号管理每日汇总</ZButton
      >
    </template>
    <ZDialog
      ref="dialog"
      :model-value="drawer"
      :before-close="() => !editing"
      @update:model-value="
        (v) => {
          if (!editing) drawer = v
        }
      "
      :title="title"
      width="40rem"
      :draggable="false"
    >
      <span :data-account="detail.length ? 'yes' : 'no'" data-pool-drawer hidden></span>
      <ZTextarea
        v-if="title === '导出统计摘要'"
        :model-value="exported"
        :rows="14"
        readonly
        aria-label="可复制的统计摘要"
        @focus="($event.target as HTMLTextAreaElement).select()"
      />
      <div
        class="stack receipt-summary"
        v-else-if="title.startsWith('上次查询') && !ids.size"
        aria-live="polite"
      >
        <div class="controls">
          <ZButton
            variant="link"
            type="primary"
            v-for="r in results"
            :key="r.label"
            @click="show(r.ids, '上次查询 · ' + r.label)"
          >
            {{ r.label }} {{ r.ids.length }}
          </ZButton>
          <ZButton v-if="retryIds.length" :disabled="busy || !!status" @click="retryFailed">
            重试失败项 ({{ retryIds.length }})
          </ZButton>
        </div>
        <p v-if="results.some((r) => r.label === '额度未变')">额度未变的账号已取得新快照。</p>
        <p v-if="noUpdate.length === 1">
          {{ report.get(noUpdate[0])?.reason }} · 当时快照
          {{ stamp(report.get(noUpdate[0])!.before) }} →
          {{ stamp(report.get(noUpdate[0])!.observed) }}
        </p>
        <p v-else-if="noUpdate.length">
          部分查询未取得新的有效读数，点「无新观测」查看时间和原因。
        </p>
        <p v-if="paused.size">
          有 {{ paused.size }} 个账号暂不重复提示补查，最长 10 分钟。可点账号单独查询。
        </p>
      </div>
      <ZEmpty v-else-if="!detail.length" title="暂无可展示的贡献账号" size="small" />
      <template
        #footer
        v-if="
          detail.length && (tab !== '账号' || detail.length > 1 || title.startsWith('上次查询'))
        "
      >
        <ZButton v-if="title.startsWith('上次查询')" :disabled="editing" @click="receipt"
          >返回查询结果</ZButton
        >
        <ZButton type="primary" :disabled="editing" @click="inspectSelection">{{
          detail.length === 1 ? '在账号页查看' : '对比这 ' + detail.length + ' 个账号'
        }}</ZButton>
      </template>
      <AccountPanel
        v-for="a in detail.slice(0, limit)"
        :key="a.row.id"
        :a="a"
        :pool="accounts"
        :finance="accountTable?.financial(a.row.id)"
        :usage="usage"
        :span="Number(accountTable?.span ?? 12)"
        :end="end"
        :profile="lookup.get(a.row.id)"
        :estimate="estimates.get(a.row.id)"
        :reason="reason(a)"
        :stamp="stamp"
        :receipt="lastResults.get(a.row.id)"
        :multi="detail.length > 1"
        :rate="observedRate(a.row.id)"
        :disabled="busy || !!status"
        :scoped="!!key"
        :source="
          usage
            ? lookup
                .get(a.row.id)
                ?.keys.map((id) => keys.find((k) => k.id === id)?.name || id.slice(-6))
                .join('、') || '未见记录'
            : ''
        "
        @query="queryOne(a.row.id)"
        @busy="editing = $event"
        @open="show([a.row.id], '账号详情')"
      />
      <ZButton v-if="limit < detail.length" @click="limit += 40">更多账号</ZButton>
    </ZDialog>
  </main>
</template>

<style scoped>
.preferences .stack {
  max-width: 660px;
  gap: 10px;
}
.preferences .line {
  justify-content: flex-start;
  gap: 16px;
}
.preferences .line > :first-child {
  min-width: 106px;
  font-weight: 550;
}
.preferences small {
  color: var(--muted);
}
.blend-controls .blend-select {
  width: min(280px, 100%);
}

.scope-bar,
.scope-left,
.pool-state,
.forecast-new,
.updated {
  display: flex;
  align-items: center;
  gap: 6px;
}
.scope-bar {
  justify-content: space-between;
  flex-wrap: wrap;
  min-height: 34px;
}
.scope-left,
.forecast-new,
.pool-state {
  max-width: 100%;
  flex-wrap: wrap;
}
.scope {
  width: 185px;
  max-width: 100%;
}
.pool-state {
  gap: 0;
}
.pool-state button:before {
  content: '';
  display: inline-block;
  background: currentColor;
  width: 6px;
  height: 6px;
  border-radius: 100%;
  margin-right: 4px;
}
.forecast-new > :not(button):not(.period) {
  width: 108px;
  max-width: 100%;
}
.forecast-new > .model-forecast:not(.period) {
  width: 180px;
}
.top-actions {
  gap: 3px;
}
.updated {
  color: var(--muted);
  border: 0;
  background: none;
  padding: 6px;
  cursor: pointer;
  font: inherit;
  font-size: 13px;
  min-width: 95px;
}
.updated:hover {
  color: var(--accent);
}
.signal {
  width: 7px;
  height: 7px;
  background: var(--teal);
  border-radius: 50%;
}
.signal.syncing {
  background: var(--accent);
}
.signal.problem {
  background: var(--signal);
}
.visually-hidden {
  position: absolute;
  overflow: hidden;
  clip-path: inset(50%);
  width: 1px;
  height: 1px;
  white-space: nowrap;
}
.scope-panel .filter {
  width: 155px;
  max-width: 100%;
}
.scope-panel {
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--panel);
}
.scope-panel :deep(.view-editor) {
  flex-basis: 100%;
}
.schedule-card :deep(.paged) {
  margin-top: 6px;
  gap: 8px;
}
.slots {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(100%, 235px), 1fr));
  gap: 8px;
}
.slots button {
  background: var(--tint);
  border: 1px solid var(--edge);
  border-radius: 9px;
  text-align: left;
  font: inherit;
  color: var(--muted);
  font-size: 12px;
  cursor: pointer;
  display: grid;
  gap: 5px;
  padding: 9px 12px;
}
.slots button:hover {
  background: color-mix(in srgb, var(--accent) 6%, var(--panel));
  border-color: var(--accent);
}
.slots button > span {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  justify-content: space-between;
}
.slots b {
  font-size: 14px;
  color: var(--fg);
  font-variant-numeric: tabular-nums;
}
.slots .recovering {
  color: var(--teal);
  font-weight: 600;
}
.schedule-card .controls {
  gap: 6px;
}
.schedule-card .filter {
  width: 132px;
}
.next-slot {
  color: var(--muted);
  font-weight: 400;
  margin-left: 5px;
}
.flipped {
  transform: rotate(180deg);
}
.tools-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
  border-top: 1px solid var(--edge);
  padding-top: 14px;
}
@media (max-width: 740px) {
  .top-actions,
  .forecast-new,
  .scope-left {
    width: 100%;
  }
  .top-actions {
    justify-content: flex-end;
  }
  .updated {
    margin-right: auto;
  }
  .forecast-new > :not(button):not(.period) {
    flex: 1;
    min-width: 88px;
  }
  .forecast-new .model-forecast {
    flex-basis: 100%;
  }
  .scope {
    flex: 1;
    min-width: 148px;
  }
  .pool-state {
    order: 1;
  }
}
.loading-surface {
  display: grid;
  gap: 14px;
  padding: 24px;
  background: var(--panel);
  border-radius: 12px;
}
.loading-surface i {
  height: 24px;
  width: 64%;
  background: var(--tint);
  border-radius: 6px;
}
.loading-surface i:nth-child(2) {
  height: 112px;
  width: 100%;
}
</style>
