<script setup lang="ts">
import {
  ZButton,
  ZTag,
  ZCheckbox,
  ZSelect,
  ZInputNumber,
  ZSegmented,
  ZDialog,
  ZTextarea,
  ZCard,
  ZEmpty,
  ZTable,
} from '@codex-proxy/ui'
import {
  RefreshCw,
  ListFilter,
  RotateCcw,
  ChevronDown,
  Download,
  ChartNoAxesCombined,
  Users,
  LayoutDashboard,
  CloudDownload,
  Calculator,
  Settings,
} from '@lucide/vue'
import { ref, computed, watch, nextTick, onUnmounted } from 'vue'
import { trackDialogViewport } from '../src/dialogViewport'
import { usePool } from './data'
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
import Analysis from './Analysis.vue'
import Subscription from './Subscription.vue'
import Pricing from './Pricing.vue'
import Journal from './Journal.vue'
import Dashboard from './Dashboard.vue'
import { updateJournal } from './journal'
import { useLimits, effectiveTotals } from './limits'
import { clearReports, recompute, activeReports } from './reports'
import Accounts from './Accounts.vue'
import Views from './Views.vue'
import { profiles, subset, type View } from './portfolio'
const {
  rows,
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
  { value: 'rhythm', label: '按请求分布' },
  { value: 'observed', label: '按观测速率' },
  { value: 'busy', label: '忙时模拟' },
  { value: 'custom', label: '自定义' },
]
const accountPage = ref('账号列表'),
  settingsPage = ref('成本设置'),
  pricingMounted = ref(false)
const subscriptionStart = ref('成本与收支'),
  analysisStart = ref('缓存分布')
const includeIdle = ref('含闲置推算'),
  autoSummary = ref('显示概况')
function open(target: string) {
  if (target === '趋势') {
    analysisStart.value = '趋势'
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
const tab = ref('总览'),
  mode = ref('normal'),
  horizon = ref(24),
  now = ref(Date.now())
watch(tab, (v, last) => {
  if (v === '设置') pricingMounted.value = true
  if (last === '分析') analysisStart.value = '缓存分布'
  if (last === '订阅') subscriptionStart.value = '成本与收支'
  if (last === '账号') accountPage.value = '账号列表'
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
const accounts = computed(() =>
  rows.value.map((row) => inspect(row, Math.max(end.value, now.value))),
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
function changeKey() {
  selected.value = '*'
  group.value = ''
  activity.value = 'all'
  pick([])
  void load(true)
}
function reset() {
  apply({ name: '', key: key.value, group: '', activity: 'all', plan: '*', ids: [] })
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
  showingCapacity.value && (tab.value === '总览' || accountPage.value === '需求推演')
    ? scenario.value
    : '',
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
)
watch(scenario, (value) => {
  if (value === 'mix') {
    firstModel.value = models.value[0]
    secondModel.value = models.value[1]
    weight.value = 50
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
  ['有余量', '受限', '待确认', '停用', '可参考']
    .map((state) => ({
      state,
      ids: filtered.value.filter((a) => a.state === state).map((a) => a.row.id),
    }))
    .filter((c) => c.state !== '可参考' || c.ids.length),
)
const scheduleFilter = ref('全部')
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
        w.reset > end.value + horizon.value * hour ||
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
      item.titles.add(label[k])
      if (a.recovery === w.reset) item.released.add(a.row.id)
    }
  return [...items].sort((a, b) => a[0] - b[0])
})
const dialog = ref<{ focus: () => void }>()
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
  accountPage.value = '账号列表'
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
watch([tab, accountPage, analysisStart, status, end, activity, mode], () => {
  if (
    ((tab.value === '账号' && accountPage.value === '账号列表') ||
      (tab.value === '分析' && ['缓存分布', '低命中请求'].includes(analysisStart.value)) ||
      activity.value !== 'all' ||
      ((tab.value === '总览' || (tab.value === '账号' && accountPage.value === '需求推演')) &&
        mode.value === 'rhythm')) &&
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
const pendingChecks = computed(() => active.value.filter(needsCheck))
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
    '周窗平均每小时消耗 ' +
    num(p.rate) +
    ' 个百分点，按此速度' +
    (hours * hour + p.a.row.quota!.observed! < p.reset
      ? '预计 ' + time(p.a.row.quota!.observed! + hours * hour) + ' 用尽'
      : '预计重置前仍有余量')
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
function openAccount(v: string) {
  accountPage.value = v
  tab.value = '账号'
}
const compact = useCompactTable()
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
      <div class="controls">
        <small role="status"
          ><span
            class="sync-status"
            :class="{ syncing: background }"
            :title="
              background ? '正在后台同步' : interval === 'manual' ? '仅手动刷新' : '前台自动同步'
            "
            >{{ background ? '同步中' : interval === 'manual' ? '手动' : '同步' }}</span
          >
          {{ time(end) }} · 历史覆盖 {{ rows.filter((a) => a.week && a.short).length }} /
          {{ rows.length }}</small
        >
        <ZButton
          v-if="
            (tab === '总览' && autoSummary === '显示概况') ||
            tab === '账号' ||
            tab === '订阅' ||
            (tab === '分析' && ['趋势', '模型对比'].includes(analysisStart))
          "
          size="small"
          variant="text"
          :disabled="busy || !!status || !!activeReports"
          :loading="!!activeReports"
          title="按当前时段重算报表，保留账号快照，不查询上游"
          @click="recompute"
          ><Calculator :size="14" />重新计算</ZButton
        >
        <ZButton size="small" variant="text" @click="exportSummary"
          ><Download :size="14" />导出统计摘要</ZButton
        >
      </div>
    </header>
    <ZCard padding="compact">
      <div class="stack">
        <div class="line toolbar">
          <div class="controls">
            <ZSelect
              class="scope"
              aria-label="账号范围"
              v-model="key"
              :disabled="busy"
              @change="changeKey"
              :filterable="keys.length > 6"
              :options="[
                { value: '', label: '全部 OpenAI 账号' },
                ...keys.map((v) => ({ value: v.id, label: v.name + ' · ' + v.id.slice(-6) })),
              ]"
            />

            <ZButton :aria-expanded="expanded" @click="expanded = !expanded">
              <ListFilter :size="15" />筛选{{ narrowed ? ' · 已启用' : ''
              }}<ChevronDown :size="14" />
            </ZButton>
            <ZCheckbox v-if="picked.length" v-model="only" :disabled="busy"
              ><template #label>仅看已选 ({{ picked.length }})</template></ZCheckbox
            >
            <ZButton
              variant="text"
              v-if="narrowed || picked.length"
              @click="reset"
              :disabled="busy"
            >
              <RotateCcw :size="15" />清除筛选
            </ZButton>
          </div>
          <div class="controls">
            <ZButton
              v-if="!busy && (results.length || paused.size || retryIds.length)"
              variant="text"
              @click="receipt"
              >上次查询{{ retryIds.length ? ' · ' + retryIds.length + ' 失败' : '' }}</ZButton
            >
            <ZButton
              type="primary"
              @click="reloadSnapshot"
              title="仅读取 CPR 已有观测"
              :loading="!!status && !busy"
              :disabled="busy"
              ><RefreshCw :size="15" />重新读取</ZButton
            ><ZButton
              v-if="stale.length"
              :disabled="busy || !!status || !!error"
              @click="refresh(stale)"
            >
              补查过期或缺测 ({{ stale.length }})</ZButton
            ><ZButton
              variant="plain"
              type="primary"
              title="通过 CPR 向上游查询当前范围内的启用账号"
              :loading="busy"
              @click="refresh(active.map((a) => a.row.id))"
              :disabled="busy || !!status || !active.length || !!error"
            >
              <CloudDownload :size="15" />查询额度 ({{ active.length }})
            </ZButton>
          </div>
        </div>

        <div v-show="expanded" class="controls more-filters">
          <ZSelect
            v-if="plans.length > 1 || selected !== '*'"
            class="filter"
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

          <Views :current="currentView" :disabled="busy || !!status" @apply="apply" />
          <small v-if="key"
            >Key 显式绑定 ·
            {{ bindings?.join('、') || (bindings ? '无显式分组' : '未能读取') }}</small
          >
        </div>
        <div v-if="expanded || narrowed || (status && !background)" class="line context">
          <small v-if="expanded">重新读取只查看 CPR 记录。补查和查询额度会访问上游。</small>
          <small v-if="narrowed"
            >当前 {{ filtered.length }} 个 ·
            {{ selected === '*' ? '全部套餐' : planName(selected) }}
            {{ group === '-' ? '未分组' : group }}
            {{
              activity === 'active' ? '24h 有请求' : activity === 'idle' ? '24h 无请求' : ''
            }}</small
          >
          <ZTag v-if="status && !background" size="small">{{ status }}</ZTag>
        </div>
      </div></ZCard
    >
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
    <ZSegmented
      v-if="tab === '账号'"
      class="section-switch"
      aria-label="账号视图"
      v-model="accountPage"
      :options="['账号列表', '需求推演', '重置排期'].map((value) => ({ label: value, value }))"
    />
    <small v-if="tab === '总览' && limitIssue">{{ limitIssue }}</small>
    <template v-if="tab === '总览' || (tab === '账号' && accountPage !== '账号列表')">
      <template v-if="tab === '总览' || accountPage === '需求推演'">
        <div class="line">
          <div class="controls summary">
            <ZButton
              v-for="c in counts"
              :key="c.state"
              variant="plain"
              size="small"
              :type="
                c.state === '有余量'
                  ? 'success'
                  : c.state === '受限'
                    ? 'danger'
                    : c.state === '待确认'
                      ? 'warning'
                      : 'default'
              "
              :disabled="!c.ids.length"
              @click="show(c.ids, c.state)"
              >{{ c.state }} {{ c.ids.length }}</ZButton
            >
          </div>
          <div class="controls forecast-controls">
            <ZSelect
              v-if="showingCapacity && (models.length || scenario)"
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
            <ZSelect aria-label="情景" v-model="mode" :options="scenarios" />
            <ZSelect
              aria-label="预测范围"
              v-model="horizon"
              :options="
                [5, 24, 168].map((value) => ({
                  value,
                  label: value === 168 ? '7 天' : value + ' 小时',
                }))
              "
            />
          </div>
        </div>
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
        <small v-if="model"
          >模拟 {{ model }} · 假设非缓存输入与输出的 Token 总量不变，按近 7
          天单模型同档位样本换算。优先本账号，样本不足参考同套餐。百分比保持原始观测。</small
        >
        <small v-if="inferred || unclassified"
          >历史套餐 {{ inferred }} 个 · 套餐未知 {{ unclassified }} 个</small
        >
        <p v-if="mode === 'rhythm' && !usage">
          {{ usageError || '正在读取过去一天的请求分布…'
          }}<ZButton v-if="usageError" @click="loadUsage">重试</ZButton>
        </p>
        <p v-if="mode === 'observed'">
          按各账号近 24h 内至少 1
          小时的有效观测速率外推周额度。未观测时段可能较空闲，结果可能高估消耗。
        </p>
        <ZEmpty v-if="!groups.length" :title="status || '范围内暂无启用账号'">
          <template #action v-if="narrowed && !status"
            ><ZButton @click="reset" :disabled="busy">清除条件</ZButton></template
          >
        </ZEmpty>
        <Capacity
          v-for="g in groups"
          :key="g.plan"
          :plan="g.plan"
          :rows="g.rows"
          :usage="usage"
          :end="end"
          :mode="mode"
          :scenario="model"
          :horizon="horizon"
          :detail="tab === '账号'"
          :estimates="estimates"
          :include-idle="includeIdle === '含闲置推算'"
          @show="show"
        />
        <Dashboard
          :scope="scope"
          v-if="tab === '总览' && autoSummary === '显示概况'"
          :end="end"
          :accounts="filtered"
          :client-key="key"
          :loading="(!!status && !background) || busy || (activity !== 'all' && !usage)"
          :error="error"
          :partial="activity !== 'all' && !!usage?.partial"
          @open="open"
        />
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
      </template>
      <div class="line" v-if="tab === '总览'">
        <ZButton @click="openAccount('需求推演')">查看需求推演</ZButton>
        <ZButton @click="openAccount('重置排期')">重置排期 · {{ schedule.length }} 个时点</ZButton>
      </div>
      <ZCard
        v-else-if="accountPage === '重置排期'"
        title="重置排期"
        :description="'本地时间 · ' + schedule.length + ' 个时点'"
      >
        <template #actions>
          <div class="controls">
            <ZSelect
              class="filter"
              aria-label="排期范围"
              v-model="horizon"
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
          :key="[key, selected, horizon, scheduleFilter].join('|')"
          :items="schedule"
          label="重置排期"
          v-slot="{ rows: slots }"
        >
          <ZTable
            class="slots"
            :data="slots"
            :columns="
              compact
                ? [{ key: 'accounts', kind: 'custom', label: '时间与窗口', minWidth: 200 }]
                : [
                    { key: 'at', label: '重置时间', minWidth: 135 },
                    { key: 'window', label: '窗口', minWidth: 125 },
                    { key: 'recovery', label: '可能恢复', align: 'right', minWidth: 105 },
                    { key: 'accounts', label: '涉及账号', align: 'right', minWidth: 115 },
                  ]
            "
          >
            <template #at="{ row }">{{ time(row[0]) }}</template>
            <template #window="{ row }">{{ [...row[1].titles].join(' / ') }}</template>
            <template #recovery="{ row }">{{ row[1].released.size }} 个</template>
            <template #accounts="{ row }">
              <div v-if="compact">
                {{ time(row[0]) }} · {{ [...row[1].titles].join(' / ')
                }}<small>可能恢复 {{ row[1].released.size }} 个</small>
              </div>
              <ZButton
                variant="link"
                type="primary"
                @click="show([...row[1].accounts], time(row[0]) + ' · 重置排期')"
                >{{ row[1].accounts.size }} 个账号</ZButton
              ></template
            >
          </ZTable></Paged
        >
        <small v-if="schedule.length">重置后以新观测为准。</small>
      </ZCard>
    </template>
    <Subscription
      :sync-number="syncNumber"
      :scope="scope"
      ref="subscription"
      v-else-if="tab === '订阅'"
      :accounts="filtered"
      :initial="subscriptionStart"
      @settings="open('设置')"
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
      :now="Math.max(end, now)"
      :scope="scope"
      v-else-if="tab === '账号'"
      :estimates="estimates"
      :issue="key ? '切换至全部 Key 查看账号窗口估值' : limitIssue"
      :items="shown"
      :key="key + selected + group + activity + only"
      :selected="picked"
      :usage="usage"
      :end="end"
      :error="error || usageError"
      @pick="pick"
      @show="show"
      @retry="error ? load() : loadUsage()"
    />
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
      @saved="clearReports()"
      @reset="apply({ name: '', key: '', plan: '*', group: '', activity: 'all', ids: [] })"
    />
    <ZCard v-if="tab === '设置' && settingsPage === '统计偏好'" title="本次浏览偏好">
      <div class="stack">
        <div class="line">
          <span>5H 余量</span
          ><ZSegmented
            v-model="includeIdle"
            aria-label="余量口径"
            :options="['含闲置推算', '仅看实测'].map((value) => ({ label: value, value }))"
          />
        </div>
        <div class="line">
          <span>总览 · 近 24 小时订阅统计</span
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
            :options="[
              { value: 'adaptive', label: '智能刷新' },
              ...[1, 3, 5, 15].map((n) => ({ value: String(n), label: '每 ' + n + ' 分钟' })),
              { value: 'manual', label: '仅手动刷新' },
            ]"
          />
        </div>
        <small
          >智能刷新通常每 3 分钟同步 CPR 记录，临近重置时缩短到 1
          分钟。弹窗或输入期间暂停。手动模式仍会更新本地倒计时。</small
        >
        <p>仅看额度可跳过总览的用量核算。刷新页面后恢复默认偏好。</p>
      </div>
    </ZCard>
    <template v-if="tab === '设置' && settingsPage === '数据管理'">
      <ZCard
        title="报表缓存"
        description="本页复用最近 32 份报表。账号交付单独保留最多 1,000 个账号，10 分钟后后台更新。重新读取将更新快照并清除缓存，重新计算仅重算当前报表。"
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
    <ZDialog ref="dialog" v-model="drawer" :title="title" width="40rem" :draggable="false">
      <span data-pool-drawer hidden></span>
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
      <template #footer v-if="detail.length">
        <ZButton v-if="title.startsWith('上次查询')" @click="receipt">返回查询结果</ZButton>
        <ZButton type="primary" @click="inspectSelection">{{
          detail.length === 1 ? '在账号页查看' : '对比这 ' + detail.length + ' 个账号'
        }}</ZButton>
      </template>
      <article class="account-detail stack" v-for="a in detail.slice(0, limit)" :key="a.row.id">
        <h3>{{ lookup.get(a.row.id)?.name }} · {{ reason(a) }}</h3>
        <div v-if="lastResults.has(a.row.id)" class="receipt">
          <b
            >{{ stamp(lastResults.get(a.row.id)!.at) }} ·
            {{ lastResults.get(a.row.id)!.outcome }}</b
          >
          <span>{{ lastResults.get(a.row.id)!.reason }}</span>
          <small
            >当时快照 {{ stamp(lastResults.get(a.row.id)!.before) }} →
            {{ stamp(lastResults.get(a.row.id)!.observed) }}</small
          >
        </div>
        <small
          >{{ a.classified ? planName(a.plan) : a.planReason }} ·
          {{ a.row.profile?.plan ? '宿主资料 ' + planName(a.row.profile.plan) : '' }}
          {{
            a.at
              ? '额度历史 ' +
                planName(a.recorded) +
                ' · ' +
                time(a.at) +
                (a.current ? '' : ' · 历史记录')
              : '无套餐历史'
          }}
          <br />CPR 快照 {{ time(a.row.quota?.observed) }} {{ a.short.age }}
          {{ a.row.retained ? '读取失败，沿用旧值' : '' }}</small
        >
        <small
          >账号 ID {{ a.row.id }} · 分组 {{ a.row.groups?.join('、') || '无' }} · 认证状态
          {{ a.row.profile?.state || '未知' }}</small
        >
        <div v-if="usage && lookup.get(a.row.id)" class="profile-usage">
          <div>
            近 24h 请求 <b>{{ lookup.get(a.row.id)?.requests ?? '未知' }}</b>
          </div>
          <div>
            最近请求 <b>{{ time(lookup.get(a.row.id)?.last) }}</b>
          </div>
          <div>
            周增量 · 近 7 天 <b>{{ lookup.get(a.row.id)?.seven ?? '—' }} 个百分点</b>
          </div>
          <div>
            周利用率 · {{ lookup.get(a.row.id)?.cycles }} 个有效周期
            <b>{{
              lookup.get(a.row.id)?.utilization != null
                ? '≥ ' + num(lookup.get(a.row.id)!.utilization!) + '%'
                : '—'
            }}</b>
          </div>
        </div>
        <small v-if="usage"
          >近 24h 请求来自
          {{
            lookup
              .get(a.row.id)
              ?.keys.map((id) => keys.find((k) => k.id === id)?.name || id.slice(-6))
              .join('、') || '未见记录'
          }}</small
        >
        <p v-if="observedRate(a.row.id)">{{ observedRate(a.row.id) }}，仅按观测区间外推。</p>
        <div v-for="k in windows" :key="k">
          <b
            >{{ label[k] }} ·
            {{
              a[k].previous !== null
                ? (a[k].reference ? '参考' : '上次') +
                  '剩余 ' +
                  num(a[k].previous!) +
                  '% · ' +
                  a[k].age
                : a[k].reason || num(a[k].left!) + '% 剩余'
            }}</b
          >
          · 重置
          {{ time(a[k].reset) }}
          <small v-if="a[k].reference"
            >CPR 在快照后未记录该账号的新请求。最多参考 2
            小时，重置即失效，未计入实测和双窗预测。</small
          >
          <small v-else-if="a[k].previous !== null" class="warn"
            >观测过期{{
              k === 'short' && a.row.idle === false ? '，快照后有请求或未完成记录' : ''
            }}，旧读数仅供回看。</small
          >
          <small v-for="(w, i) in a[k].raw" :key="i"
            >{{ w.key }} · {{ w.window_seconds }} 秒 · 已用 {{ w.used_percent ?? '未知' }}%
            {{ w.limit_reached ? '受限' : '' }} · {{ time(w.reset_at_ms) }}</small
          >
          <small v-if="a[k].history"
            >历史缺口 {{ a[k].history?.gaps }} · 回退 {{ a[k].history?.rollbacks }} · 24h 增量
            {{
              a[k].history?.increases.length
                ? num(a[k].history!.increases.reduce((sum, v) => sum + v[1], 0)) + ' 个百分点'
                : '未知'
            }}
            {{ a[k].history?.readIncomplete ? '· 读取不完整' : '' }}
            <template v-if="a[k].history?.mergedResets">
              · 合并重置偏移 {{ a[k].history?.mergedResets }} 次</template
            >
            <template v-if="a[k].history?.omittedIncreases">
              · 省略较早小时分组 {{ a[k].history?.omittedIncreases }} 段</template
            >
            <template v-if="a[k].history?.omittedEnds">
              · 省略较早周期 {{ a[k].history?.omittedEnds }} 个</template
            ></small
          >
        </div>
        <p v-if="a.recovery">最后已知限制可能解除 {{ time(a.recovery) }}</p>
        <ZButton v-if="a.row.enabled" :disabled="busy || !!status" @click="queryOne(a.row.id)">
          查询此号额度
        </ZButton>
      </article>
      <ZButton v-if="limit < detail.length" @click="limit += 40">更多账号</ZButton>
    </ZDialog>
  </main>
</template>

<style scoped>
.blend-controls .blend-select {
  width: min(280px, 100%);
}
.sync-status {
  display: inline-block;
  min-width: 3.5em;
  color: var(--teal);
}
.sync-status.syncing {
  color: var(--accent);
}
.controls.forecast-controls {
  width: fit-content;
  max-width: 100%;
}
@media (max-width: 680px) {
  .forecast-controls .model-forecast {
    flex: 1 0 100%;
    width: 100%;
  }
}
.forecast-controls .model-forecast {
  width: 210px;
  max-width: 100%;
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
