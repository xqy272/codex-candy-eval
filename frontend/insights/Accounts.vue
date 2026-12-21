<script setup lang="ts">
import {
  ZButton,
  ZDialog,
  ZInput,
  ZCheckbox,
  ZSelect,
  ZCard,
  ZTable,
  ZSegmented,
  type TableColumn,
  type TableSort,
} from '@codex-proxy/ui'
import { computed, ref, watch } from 'vue'
import {
  ArrowDownWideNarrow,
  ArrowUpNarrowWide,
  ChartNoAxesColumn,
  CircleCheck,
  Database,
  CircleHelp,
  Search,
  SlidersHorizontal,
  X,
} from '@lucide/vue'
import { trackDialogViewport } from '../src/dialogViewport'
import { num, time, planName, hour } from './metrics'
import { series, compare, type Profile, type Series } from './portfolio'
import type { Usage } from './data'
import { useCompactTable } from './layout'
import WindowBalance from './WindowBalance.vue'
import type { Limits } from './limits'
import { amount, economics, type Report } from './economics'
import { costs, recomputation, purchaseRevision } from './reports'
import HourCells from './HourCells.vue'
import Paged from './Paged.vue'
const props = defineProps<{
  scope?: string
  scoped: boolean
  loading: boolean
  now: number
  estimates: Limits
  issue: string
  items: Profile[]
  end: number
  usage?: Usage
  error: string
  selected: string[]
}>()
const emit = defineEmits<{
  show: [ids: string[], title: string]
  pick: [ids: string[]]
  retry: []
}>()
const optionsOpen = ref(false)
const summary = ref<Report>()
const ids = computed(() => props.items.map((p) => p.id).sort())
watch(
  [
    () => JSON.stringify([props.scope, ids.value, props.end]),
    () => props.loading,
    recomputation,
    purchaseRevision,
  ],
  async (_, __, cleanup) => {
    let stale = false
    cleanup(() => {
      stale = true
    })
    summary.value = undefined
    if (!props.end || props.scoped || props.loading || !ids.value.length || ids.value.length > 1000)
      return
    try {
      const r = await costs(ids.value, '', props.end)
      if (!stale && !r.partial && r.end === props.end) summary.value = r
    } catch {
      /* The quota and request views remain useful without a cost report. */
    }
  },
  { immediate: true },
)
const spending = computed(
  () =>
    new Map(summary.value ? economics(summary.value, false).accounts.map((a) => [a.id, a]) : []),
)
function tokens(id: string) {
  const stats = spending.value.get(id)?.stats
  return stats && (stats.input || stats.output) ? stats.input + stats.output : null
}
const hideTokens = useCompactTable(1060)
const hideTerm = useCompactTable(1199)
const hidePurchase = useCompactTable(999)
const hasPurchases = computed(() => !!Object.keys(summary.value?.purchases ?? {}).length)
const span = ref('5')
const hours = computed(() => Number(span.value))
const requestTotals = computed(() => {
  const usage = props.usage
  const sums = new Map<string, number>()
  let total = 0
  for (const [id, a] of Object.entries(usage?.activity ?? {})) {
    const n = a.hours?.slice(-hours.value).reduce((s, n) => s + n, 0)
    if (n == null) continue
    sums.set(id, n)
    total += n
  }
  return { sums, total }
})
function requests(p: Profile) {
  if (hours.value === 24) return { requests: p.requests, share: p.share }
  const { sums, total } = requestTotals.value
  const count = sums.get(p.id) ?? (p.requests === 0 ? 0 : null)
  return {
    requests: count,
    share: count === null || !total || props.usage?.partial ? null : (100 * count) / total,
  }
}
const compactPrice = (n: number) => amount(n, '¥', Number.isInteger(n) ? 0 : 2)
const roundPct = (n: number | null) => (n == null ? '—' : Number(n.toFixed(1)) + '%')

const hasTokens = computed(() =>
  Array.from(spending.value.keys()).some((id) => tokens(id) !== null),
)
const tokenCount = new Intl.NumberFormat('en-US', { notation: 'compact', maximumFractionDigits: 1 })
const term = ref(''),
  status = ref('全部'),
  chart = ref<Series>('requests')
const fields = {
  available: '预计可用',
  cost: '期间成本',
  purchaseAmount: '采购净投入',
  elapsed: '已用天数',
  tokens: '24h Token',
  requests: '请求量',
  last: '最近请求',
  share: '请求占比',
  week: '周剩余',
  short: '5H 剩余',
  reset: '周重置',
  shortReset: '5H 重置',
  recovery: '可能恢复',
  delta: '24h 周增量',
  seven: '7 天周增量',
  utilization: '周利用率',
  success: '成功率',
  hit: '缓存命中',
}
const order = ref<keyof typeof fields>('requests'),
  desc = ref(true)
const selected = computed(() => new Set(props.selected))
const low = (p: Profile) =>
  p.a.row.enabled &&
  p.a.state === '有余量' &&
  [p.short, p.week].some((v) => v !== null && v > 0 && v <= 10)
const soon = (p: Profile) =>
  p.a.row.enabled &&
  [p.a.short, p.a.week].some(
    (w) => w.left !== null && w.reset && w.reset > props.now && w.reset <= props.now + hour,
  )
const filters = [
  { label: '全部', match: () => true },
  { label: '受限', match: (p: Profile) => p.a.state === '受限' },
  { label: '余量偏低', match: low, hint: '有余量且任一窗口剩余不超过 10%' },
  { label: '待确认', match: (p: Profile) => p.a.state === '待确认' },
  {
    label: '1 小时内重置',
    match: soon,
    hint: '启用账号中任一有效窗口即将重置，重置后仍可能受另一窗口限制',
  },
]
const matched = computed(() => {
  const q = term.value.trim().toLowerCase()
  return props.items.filter((p) => [p.id, p.name].some((s) => s.toLowerCase().includes(q)))
})
const statuses = computed(() =>
  [
    ...filters,
    ...['有余量', '预计耗尽', '停用'].map((label) => ({
      label,
      match: (p: Profile) => p.a.state === label,
    })),
  ].map((f) => {
    const count = matched.value.filter(f.match).length
    return {
      value: f.label,
      count,
      label: (f.label === '全部' ? '全部状态' : f.label) + ' · ' + count,
    }
  }),
)
const dialog = ref<'对比' | '读图说明'>()
watch(dialog, (v, _, cleanup) => {
  if (v) cleanup(trackDialogViewport())
})
watch(
  () => props.scope,
  () => {
    dialog.value = undefined
  },
)
watch(
  () => props.selected.length,
  (n) => {
    if (!n && dialog.value === '对比') dialog.value = undefined
  },
)

const visible = computed(() => {
  const filter = filters.find((f) => f.label === status.value)
  return matched.value
    .filter((p) => (filter ? filter.match(p) : !status.value || p.a.state === status.value))
    .map((p) => ({
      ...p,
      ...requests(p),
      purchase: summary.value?.purchases?.[p.id],
      purchaseAmount: summary.value?.purchases?.[p.id]?.amount ?? null,
      elapsed: summary.value?.purchases?.[p.id]?.elapsed ?? null,
      available: props.estimates.get(p.id)?.available ?? null,
      tokens: tokens(p.id),
      cost: spending.value.get(p.id)?.cost ?? null,
      totals: spending.value.get(p.id)?.stats,
      reset: p.week !== null ? p.reset : null,
      shortReset: p.short !== null ? (p.a.short.reset ?? null) : null,
      recovery: p.a.recovery,
    }))
    .sort((a, b) => {
      const x = a[order.value],
        y = b[order.value]
      if (x === y) return a.name.localeCompare(b.name, 'zh-CN', { numeric: true })
      if (x === null || y === null) return x === null ? 1 : -1
      return desc.value ? y - x : x - y
    })
})
function toggle(list: Profile[], checked: boolean) {
  const ids = new Set(props.selected)
  for (const p of list)
    if (checked) ids.add(p.id)
    else ids.delete(p.id)
  emit('pick', [...ids])
}
const both = computed(() =>
  [true, false].map((checked) => {
    const rows = props.items.filter((p) => selected.value.has(p.id) === checked)
    const enabled = rows.filter((p) => p.a.row.enabled)
    const short = enabled.flatMap((p) => (p.short === null ? [] : [p.short]))
    const week = compare(rows)
    const dollars = enabled.flatMap((p) => {
      const value = props.estimates.get(p.id)?.available
      return value == null ? [] : [value]
    })
    return {
      ...week,
      enabled: enabled.length,
      dollars: dollars.length ? dollars.reduce((a, b) => a + b, 0) : null,
      valued: dollars.length,
      balances: [
        {
          label: '平均 5H 剩余',
          value: short.length ? short.reduce((a, b) => a + b, 0) / short.length : null,
          count: short.length,
        },
        { label: '平均周剩余', value: week.average, count: week.known },
      ],
    }
  }),
)
const unit = computed(() => (chart.value === 'requests' ? ' 次' : ' 个百分点'))
const matrix = computed(() =>
  visible.value.map((p) => ({
    p,
    cells: series(p.a, chart.value, props.end, props.usage).slice(-hours.value),
  })),
)
const peak = computed(() =>
  matrix.value.reduce((n, r) => Math.max(n, ...r.cells.map((c) => c.value ?? 0)), 0),
)
const pct = (n: number | null) => (n === null ? '—' : num(n) + '%')
const format = (n: number | null) => (n === null ? '—' : num(n))
const stamp = (i: number) => time(props.end + (i - hours.value) * hour)
const descCell = (p: Profile, i: number, n: number | null, reset: boolean) =>
  p.a.row.name +
  ' · ' +
  stamp(i) +
  ' 起 · ' +
  (n === null ? '缺测' : num(n) + unit.value) +
  (reset ? ' · 重置' : '')
const compact = useCompactTable(940)
const statusText = (p: Profile) => {
  if (p.a.state === '受限') {
    if (p.a.short.limited && p.a.week.limited) return '双窗受限'
    if (p.a.short.limited) return '5H 受限'
    if (p.a.week.limited) return '周窗受限'
  }
  return p.a.state === '有余量' && low(p) ? '余量偏低' : p.a.state
}
const quick = computed(() =>
  statuses.value.filter((s) => s.value === '全部' || s.value === status.value || s.count > 0),
)
function activityCaption(p: Profile, cells: ReturnType<typeof series>) {
  if (chart.value === 'requests')
    return p.last
      ? '最近 ' + time(p.last)
      : p.requests === 0
        ? '近 ' + hours.value + 'h 无请求'
        : '最近请求未知'
  if (!cells.some((c) => c.value !== null)) return '暂未观测'
  return '已观测 ' + num(cells.reduce((n, c) => n + (c.value ?? 0), 0)) + ' 个百分点'
}
const hourTitle = computed(
  () => ({ requests: '请求', week: '周增量', short: '短窗增量' })[chart.value],
)
const compactColumns: TableColumn[] = [
  { key: 'account', kind: 'custom', label: '账号', minWidth: 210 },
]
const columns = computed<TableColumn[]>(() => {
  const result: TableColumn[] = [
    { key: 'account', kind: 'custom', label: '账号', minWidth: 246 },
    { key: 'week', kind: 'custom', label: '窗口', sortable: true, minWidth: 193 },
    { key: 'money', kind: 'custom', label: '用量', align: 'right', minWidth: 133 },
    {
      key: 'requests',
      kind: 'custom',
      label: hourTitle.value + ' · ' + span.value + 'h',
      sortable: true,
      minWidth: 104,
    },
    { key: 'success', kind: 'custom', label: '质量', sortable: true, minWidth: 91 },
  ]
  if (!props.scoped && spending.value.size) {
    if (!hideTokens.value && hasTokens.value)
      result.push({ key: 'tokens', kind: 'numeric', label: 'Token', sortable: true, minWidth: 91 })
    result.push({ key: 'cost', kind: 'numeric', label: '成本', sortable: true, minWidth: 78 })
    if (hasPurchases.value && !hidePurchase.value)
      result.push({
        key: 'purchaseAmount',
        kind: 'numeric',
        label: '采购',
        sortable: true,
        minWidth: 82,
      })
    if (hasPurchases.value && !hideTerm.value)
      result.push({ key: 'elapsed', kind: 'numeric', label: '周期', sortable: true, minWidth: 84 })
  }
  return result
})
function sort(s?: TableSort) {
  order.value = s ? (s.key as keyof typeof fields) : 'requests'
  desc.value = s?.direction !== 'asc'
}

const pageKey = computed(() =>
  JSON.stringify([props.scope, term.value, status.value, order.value, desc.value]),
)
</script>
<template>
  <ZCard padding="compact">
    <div class="stack account-board">
      <div class="list-tools primary-tools">
        <div class="tool-group">
          <div class="query">
            <Search :size="15" aria-hidden="true" />
            <ZInput
              size="small"
              class="find"
              type="search"
              aria-label="查找账号"
              placeholder="搜索名称或 ID"
              v-model="term"
              clearable
            />
          </div>
          <ZSelect
            v-if="compact"
            size="small"
            class="states"
            aria-label="账号状态"
            v-model="status"
            :options="statuses"
          />
          <slot name="filters" />
        </div>
        <div v-if="!compact" class="quick" role="group" aria-label="快速查看">
          <button
            type="button"
            v-for="v in quick"
            :key="v.value"
            :aria-pressed="status === v.value"
            @click="status = v.value"
          >
            {{ v.value }} <span>{{ v.count }}</span>
          </button>
        </div>

        <div class="tool-group actions">
          <slot name="schedule" />
          <ZButton
            size="small"
            variant="text"
            aria-label="排序与图表"
            title="排序与图表"
            :aria-expanded="optionsOpen"
            @click="optionsOpen = !optionsOpen"
            ><SlidersHorizontal :size="15"
          /></ZButton>
          <div class="selection">
            <ZButton
              size="small"
              variant="link"
              aria-label="全选筛选结果"
              title="全选筛选结果"
              @click="toggle(visible, true)"
              :disabled="!visible.length"
              >全选</ZButton
            >
            <ZButton v-if="selected.size" size="small" class="compare" @click="dialog = '对比'"
              ><ChartNoAxesColumn :size="14" />对比 {{ selected.size }}
              <span class="visually-hidden"
                >已选 · {{ both[0].size }} 个，其余 · {{ both[1].size }} 个</span
              >
            </ZButton>
            <ZButton
              size="small"
              variant="text"
              v-if="selected.size"
              aria-label="清空选择"
              title="清空选择"
              @click="emit('pick', [])"
              ><X :size="15"
            /></ZButton>
          </div>
        </div>
      </div>
      <div v-if="optionsOpen" class="list-tools view-tools">
        <div class="tool-group">
          <ZSelect
            size="small"
            class="sort"
            aria-label="排序依据"
            v-model="order"
            @change="desc = !['reset', 'shortReset', 'recovery'].includes(order)"
            :options="Object.entries(fields).map(([value, label]) => ({ value, label }))"
          />
          <ZButton
            size="small"
            :aria-label="desc ? '从高到低' : '从低到高'"
            :title="desc ? '从高到低' : '从低到高'"
            @click="desc = !desc"
          >
            <ArrowDownWideNarrow v-if="desc" :size="15" /><ArrowUpNarrowWide v-else :size="15" />
          </ZButton>
        </div>
        <div class="tool-group graphs">
          <ZSegmented
            size="small"
            v-model="span"
            aria-label="请求时段"
            :options="[
              { value: '5', label: '近 5 小时' },
              { value: '24', label: '近 24 小时' },
            ]"
          />
          <ZSegmented
            aria-label="小时图指标"
            v-model="chart"
            size="small"
            :options="[
              { label: '请求量', value: 'requests' },
              { label: '周增量', value: 'week' },
              { label: '5H 增量', value: 'short' },
            ]"
          />
          <ZButton
            size="small"
            variant="text"
            aria-label="读图说明"
            title="读图说明"
            @click="dialog = '读图说明'"
            ><CircleHelp :size="16"
          /></ZButton>
        </div>
      </div>
      <ZDialog
        :model-value="!!dialog"
        :title="dialog === '对比' ? '账号对比' : '读图说明'"
        :width="dialog === '对比' ? '46rem' : '34rem'"
        :draggable="false"
        @update:model-value="
          (v) => {
            if (!v) dialog = undefined
          }
        "
      >
        <div v-if="dialog === '对比'" class="pair comparison">
          <div class="stat" v-for="(g, i) in both" :key="i">
            <div class="line">
              <b>{{ i ? '其余' : '已选' }} · {{ g.size }} 个</b>
              <small v-if="estimates.size"
                >预计可用 <b>{{ amount(g.dollars) }}</b> · {{ g.valued }}/{{
                  g.enabled
                }}
                个启用账号</small
              >
            </div>
            <div v-for="b in g.balances" :key="b.label" class="compare-bar">
              <span>{{ b.label }}</span>
              <span class="track"><i :style="{ width: (b.value ?? 0) + '%' }" /></span>
              <strong>{{ pct(b.value) }}</strong>
              <small :title="'有读数 / 启用账号'">{{ b.count }}/{{ g.enabled }}</small>
            </div>
            <span
              >24h 请求 {{ format(g.requests) }} 次 · {{ g.active }} 个活跃 · 命中
              {{ pct(g.hit) }}</span
            >
          </div>
        </div>

        <div v-else-if="dialog === '读图说明'" class="stack info-body">
          <b>近 {{ span }} 小时 · 每格一小时</b>
          <p>
            上行 5 小时，下行 7 天。用量为已计价金额 / 预计满额。≈ 表示推算，*
            表示计价不全。点击账号查看精确金额、重置时间和来源。
          </p>
          <p>
            质量、Token 和成本统计最近 24 小时。采购按账号累计净投入和日均投入展示，周期为已用天数 /
            预计天数。
          </p>
          <span class="legend"
            >0 <i v-for="i in 5" :key="i" :style="{ opacity: i / 5 }"></i>{{ num(peak)
            }}{{ unit }}</span
          >

          <p>
            柱越高，用量越大。斜纹为缺测，橙线为重置。使用左右方向键查看相邻小时，按回车打开账号详情。
          </p>
          <b>额度估算说明</b>
          <p>
            倒计时为距重置的时间。重置仅影响对应窗口，另一窗口仍可能限制使用。每行金额分别表示该窗口已计价的
            API 等价值和满窗估值，单位为美元。仅包含可匹配的 CPR
            记录，外部使用、模型组合和缓存会影响结果。5H
            斜纹优先按近期两窗共同消耗的比例计算，配对不足时依次参考每点 Token
            量和美元估值。美元可用值取两窗估值的较小值。
          </p>
          <p>
            按近 7 天匹配的用量折算，至少 5
            个百分点，优先本账号，再用同套餐。悬停金额查看依据。窗口重置时间不匹配时隐藏本窗金额。
          </p>
          <p>
            详情中的预计可用取 5H 和周窗剩余金额中较小者，停用或受限时为零。未启用 5H
            限额的套餐只看周窗。
          </p>

          <p>余量偏低指有余量的账号中，任一窗口剩余不超过 10%。一小时内重置按任一有效窗口计算。</p>
          <p>
            请求量与占比随请求时段切换，占比以筛选分组和套餐前为准。额度为账号共享。点账号查看最近请求、周增量与周利用率。—
            表示缺少可用数据。
          </p>
        </div>
      </ZDialog>
      <ZButton v-if="error" @click="emit('retry')">{{ error }} · 重试</ZButton>
      <p v-else-if="usage?.partial" class="warn">仅统计已读请求，未读到记录的账号不判为空闲。</p>
      <small v-if="issue && !issue.startsWith('正在')">{{ issue }}</small>
      <Paged :items="matrix" label="账号对比" :size="20" :key="pageKey" v-slot="{ rows }">
        <ZTable
          class="profiles"
          :stripe="false"
          :class="{ narrow: compact }"
          size="small"
          :columns="compact ? compactColumns : columns"
          :data="rows"
          :row-key="(r) => r.p.id"
          :selected-row-keys="props.selected"
          :sort="{ key: order, direction: desc ? 'desc' : 'asc' }"
          @sort-change="sort"
        >
          <template #account="{ row: { p, cells } }">
            <div class="account-name">
              <ZCheckbox
                :aria-label="'选择 ' + p.a.row.name"
                :model-value="selected.has(p.id)"
                @update:model-value="toggle([p], $event)"
              />

              <div class="identity">
                <button
                  type="button"
                  class="account-link"
                  :aria-label="p.name"
                  :title="p.name"
                  @click="emit('show', [p.id], '账号详情')"
                >
                  <span class="ellipsis">{{ p.a.row.name.split('@')[0] }}</span>
                  <span v-if="p.name.includes('@')" class="domain ellipsis"
                    >@{{ p.a.row.name.slice(p.a.row.name.indexOf('@') + 1) }}</span
                  >
                  <span v-if="p.name !== p.a.row.name" class="same-name">{{
                    p.name.slice(p.a.row.name.length)
                  }}</span>
                </button>
                <div class="identity-info">
                  <span
                    class="plan-flag"
                    :title="p.a.classified ? planName(p.a.plan) : p.a.planReason"
                    >{{ p.a.classified ? planName(p.a.plan) : '未知' }}</span
                  >
                  <span
                    class="status-mark"
                    :title="statusText(p)"
                    :aria-label="statusText(p)"
                    :data-state="p.a.state"
                    :class="{ low: low(p) }"
                  >
                    <i class="account-dot" :data-state="p.a.state" aria-hidden="true"></i>
                    <span v-if="p.a.state !== '有余量' || low(p)">{{ statusText(p) }}</span>
                  </span>
                  <span
                    v-if="p.available != null"
                    class="usable"
                    :class="{ muted: !p.available }"
                    :title="estimates.get(p.id)?.reason + ' · 预计可用 API 等价值'"
                  >
                    <span class="visually-hidden">可用 </span
                    ><b>{{ amount(p.available, '$', Number.isInteger(p.available) ? 0 : 2) }}</b>
                  </span>
                  <small
                    v-if="p.a.recovery"
                    class="recovery"
                    :title="time(p.a.recovery) + ' 可能恢复'"
                  >
                    {{
                      p.a.recovery - end < 24 * hour
                        ? time(p.a.recovery).slice(-5)
                        : time(p.a.recovery).split(' ')[0]
                    }}
                  </small>
                </div>
              </div>
            </div>
            <div v-if="compact" class="mobile-usage">
              <div class="mobile-windows">
                <WindowBalance
                  v-for="k in ['short', 'week'] as const"
                  :key="k"
                  :account="p.a"
                  :period="k"
                  :end="now"
                  :limit="estimates.get(p.id)"
                  mobile
                />
              </div>
              <HourCells
                :p="p"
                :cells="cells"
                :peak="peak"
                :desc-cell="descCell"
                @open="emit('show', [p.id], $event)"
              />
              <div class="compact-metrics">
                <span
                  >{{ span }}h <b>{{ format(p.requests) }}</b> · {{ pct(p.share) }}</span
                >
                <span>成功 {{ pct(p.success) }}</span
                ><span>缓存 {{ pct(p.hit) }}</span>
                <span v-if="p.cost != null">成本 {{ amount(p.cost, '¥') }}</span>
              </div>
            </div>
          </template>
          <template #header-week
            ><span title="上行 5 小时，下行 7 天 · 剩余与重置倒计时">窗口</span></template
          >
          <template #header-money
            ><span title="已计价 / 预计满额，* 表示部分计价">用量</span></template
          >
          <template #header-success
            ><span title="近 24 小时 · 上行请求成功率，下行缓存命中率">质量</span></template
          >
          <template #header-tokens
            ><span title="近 24 小时 · 输入含缓存与输出 / API 等价值">Token</span></template
          >
          <template #header-cost
            ><span title="近 24 小时 · 期间成本 / 扣除共享补贴后净支出">成本</span></template
          >
          <template #header-purchaseAmount
            ><span title="累计净投入 / 截至今日日均投入">采购</span></template
          >
          <template #header-elapsed><span title="使用天数 / 预计天数">周期</span></template>
          <template #week="{ row: { p } }">
            <div class="quota-lines">
              <WindowBalance
                v-for="k in ['short', 'week'] as const"
                :key="k"
                :account="p.a"
                :period="k"
                :end="now"
                :limit="estimates.get(p.id)"
              />
            </div>
          </template>
          <template #money="{ row: { p } }">
            <div class="amount-lines">
              <WindowBalance
                v-for="k in ['short', 'week'] as const"
                :key="k"
                money-only
                :account="p.a"
                :period="k"
                :end="now"
                :limit="estimates.get(p.id)"
              />
            </div>
          </template>
          <template #requests="{ row: { p, cells } }">
            <div class="activity" :title="activityCaption(p, cells)">
              <div class="counts">
                <b>{{ format(p.requests) }}</b
                ><span>{{ roundPct(p.share) }}</span>
              </div>
              <HourCells
                :p="p"
                :cells="cells"
                :peak="peak"
                :desc-cell="descCell"
                @open="emit('show', [p.id], $event)"
              />
            </div>
          </template>
          <template #success="{ row: { p } }">
            <div class="quality">
              <span :title="'成功率 ' + pct(p.success)" :aria-label="'成功率 ' + pct(p.success)"
                ><CircleCheck :size="12" /><b
                  :class="{ warn: p.success !== null && p.success < 99 }"
                  >{{ roundPct(p.success) }}</b
                ></span
              >
              <span :title="'缓存命中率 ' + pct(p.hit)" :aria-label="'缓存命中率 ' + pct(p.hit)"
                ><Database :size="12" />{{ roundPct(p.hit) }}</span
              >
            </div>
          </template>
          <template #purchaseAmount="{ row: { p } }">
            <div
              v-if="p.purchase"
              class="stacked-metric"
              :title="(p.purchase.estimated ? '估算' : '登记') + '净投入 / 日均投入'"
            >
              <b>{{ p.purchase.estimated ? '≈' : '' }}{{ compactPrice(p.purchase.amount) }}</b>
              <small>{{ amount(p.purchase.amount / p.purchase.elapsed, '¥') }}/日</small>
            </div>
            <span v-else>—</span>
          </template>
          <template #elapsed="{ row: { p } }">
            <div
              v-if="p.purchase"
              class="cycle-meter"
              :title="'已用 ' + p.elapsed + ' 天 · 预计 ' + p.purchase.term + ' 天'"
            >
              <span
                ><b>{{ p.elapsed }}</b> / {{ p.purchase.term }} 天</span
              >
              <small v-if="p.purchase.elapsed > p.purchase.term"
                >+{{ p.purchase.elapsed - p.purchase.term }} 天</small
              >
              <i v-else
                ><i :style="{ width: (100 * p.purchase.elapsed) / p.purchase.term + '%' }"
              /></i>
            </div>
            <span v-else>—</span>
          </template>
          <template #tokens="{ row: { p } }">
            <div
              v-if="p.tokens != null"
              class="stacked-metric"
              :title="format(p.tokens) + ' Token · 输入含缓存与输出'"
            >
              <b>{{ tokenCount.format(p.tokens) }}</b>
              <small
                v-if="p.totals?.priced"
                :title="'API 等价值 · 已计价 ' + p.totals.priced + ' / ' + p.totals.count"
                >{{ p.totals.priced === p.totals.count ? '' : '* '
                }}{{ amount(p.totals.reference) }}</small
              >
            </div>
            <span v-else>—</span>
          </template>
          <template #cost="{ row: { p } }">
            <div class="stacked-metric">
              <b>{{ amount(p.cost, '¥') }}</b>
              <small
                v-if="
                  p.totals &&
                  (p.totals.revenue > 0 || p.totals.priced + p.totals.resolved < p.totals.count)
                "
                :title="'共享补贴 ' + amount(p.totals.revenue, '¥')"
                >{{
                  p.cost != null && p.totals.priced + p.totals.resolved === p.totals.count
                    ? '净 ' + amount(p.cost - p.totals.revenue, '¥')
                    : '补贴待核'
                }}</small
              >
              <small v-else-if="hideTokens && p.tokens != null"
                >{{ tokenCount.format(p.tokens) }} Token</small
              >
            </div>
          </template>
        </ZTable>
      </Paged>
    </div></ZCard
  >
</template>

<style scoped>
.list-tools,
.tool-group,
.selection {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  min-width: 0;
}
.list-tools {
  justify-content: space-between;
  gap: 8px;
}
.tool-group > small {
  margin-right: 8px;
}
.find {
  width: 100%;
}
.states {
  width: 145px;
}
.sort {
  width: 122px;
}
.selection {
  flex-wrap: nowrap;
  gap: 3px;
  padding-left: 6px;
  border-left: 1px solid var(--edge);
}
.selection .compare {
  padding: 0 9px;
  min-width: 76px;
  color: var(--accent);
  background: color-mix(in srgb, var(--accent) 8%, var(--panel));
}
.visually-hidden {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
}
.query {
  position: relative;
  width: 185px;
  max-width: 100%;
}
.query > svg {
  position: absolute;
  left: 10px;
  top: 50%;
  transform: translateY(-50%);
  z-index: 1;
  color: var(--muted);
  pointer-events: none;
}
.query :deep(input) {
  padding-left: 22px;
}
.count {
  font-variant-numeric: tabular-nums;
}
.account-board {
  gap: 5px;
}
.quick {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}
.quick button {
  display: flex;
  align-items: center;
  gap: 7px;
  border: 0;
  color: var(--muted);
  cursor: pointer;
  background: none;
  padding: 4px 8px;
  font: inherit;
  font-size: 13px;
  border-radius: 7px;
}
.quick button span {
  font-size: 12px;
  font-weight: 600;
  background: var(--z-color-fill-secondary);
  padding: 0 6px;
  border-radius: 5px;
}
.quick button:hover {
  background: var(--tint);
}
.quick button[aria-pressed='true'] {
  background: color-mix(in srgb, var(--accent) 9%, var(--panel));
  color: var(--accent);
  font-weight: 600;
}
.quick button[aria-pressed='true'] span {
  background: color-mix(in srgb, var(--accent) 13%, var(--panel));
  color: var(--accent);
}
.primary-tools {
  justify-content: flex-start;
  gap: 14px;
}
.primary-tools .actions {
  margin-left: auto;
}
.view-tools {
  padding: 6px 10px;
  background: var(--tint);
  border-radius: 8px;
}
.quota-lines,
.amount-lines,
.quality,
.stacked-metric,
.activity,
.cycle-meter {
  display: grid;
  grid-template-rows: 18px 18px;
  align-items: center;
  gap: 2px;
  line-height: 1.15;
  font-size: 13px;
  font-variant-numeric: tabular-nums;
}
.account-board .profiles .stacked-metric {
  gap: 2px;
  line-height: 1.15;
}
.quota-lines {
  max-width: 226px;
}
.amount-lines {
  justify-items: end;
}
.quality {
  width: 78px;
}
.quality span {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12px;
  gap: 4px;
}
.quality svg {
  color: var(--muted);
}
.quality span:last-child {
  color: var(--teal);
}
.activity {
  width: min(100%, 94px);
}
.counts,
.compact-metrics {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.counts {
  justify-content: space-between;
  flex-wrap: nowrap;
  white-space: nowrap;
}
.counts span,
.cycle-meter span {
  font-size: 12px;
  color: var(--muted);
}
.cycle-meter {
  justify-items: end;
  white-space: nowrap;
}
.cycle-meter b {
  font-size: 13px;
  color: var(--fg);
}
.cycle-meter small {
  color: var(--teal);
  margin: 0;
}
.cycle-meter > i {
  width: 62px;
  height: 4px;
  background: var(--edge);
  border-radius: 4px;
  overflow: hidden;
}
.cycle-meter > i > i {
  height: 100%;
  display: block;
  background: var(--accent);
  opacity: 0.72;
}
.activity :deep(.cells) {
  width: 100%;
  max-width: 82px;
  gap: 3px;
}
.activity :deep(.cells:has(button:nth-child(6))) {
  gap: 1px;
}
.compact-metrics {
  justify-content: space-between;
  font-size: 12px;
}
@media (max-width: 1180px) {
  .primary-tools {
    gap: 4px;
  }
  .quick button {
    padding: 4px 6px;
  }
  .query {
    width: 154px;
  }
}
.domain {
  min-width: 0;
  flex: 1 1 0;
  text-align: left;
  font-weight: 400;
  color: var(--muted);
}
.account-link > span:first-child {
  flex: 0 1 auto;
  min-width: 0;
}
.account-board .account-link:hover .domain {
  color: inherit;
}
.account-board .profiles :deep(.window-head small),
.account-board .profiles :deep(td small) {
  color: color-mix(in srgb, var(--fg) 67%, var(--panel));
}
.account-board .profiles :deep(.limit-bar) {
  height: 6px;
  border-radius: 6px;
}
.account-board .profiles :deep(.limit-bar i:first-child) {
  border-radius: 6px;
}
.account-board .profiles :deep(.cells button:not(.blank)::after) {
  opacity: 0.78;
}
.account-board .profiles :deep(.cells button:not(.blank):hover::after) {
  opacity: 1;
}
.account-board .profiles :deep(.window-head b) {
  font-weight: 600;
}
.same-name {
  flex: none;
  white-space: pre;
  font-size: 12px;
  color: var(--muted);
}
.usable {
  white-space: nowrap;
  color: var(--muted);
  border-left: 1px solid var(--edge);
  padding-left: 7px;
  line-height: 1.1;
}
.usable b {
  color: var(--fg);
  font-weight: 650;
}
.usable.muted b {
  color: var(--muted);
}
.identity-info .recovery {
  white-space: nowrap;
  margin: 0;
}
.stacked-metric {
  display: grid;
  gap: 1px;
  line-height: 1.34;
}
.stacked-metric small {
  margin: 0;
  white-space: nowrap;
}
@media (min-width: 941px) and (max-width: 1320px) {
  .identity-info .recovery {
    display: none;
  }
}
@media (max-width: 1240px) {
  .profiles :deep(td) {
    padding-inline: 6px;
  }
  .account-link .domain {
    display: none;
  }

  .account-board .account-link {
    font-size: 13px;
  }
}
@media (max-width: 1070px) {
  .account-board .profiles :deep(td small) {
    font-size: 11px;
  }
}
@media (max-width: 940px) {
  .primary-tools .actions {
    margin-left: 0;
  }
  .graphs {
    justify-content: space-between;
  }
  .account-board .profiles :deep(td small) {
    font-size: 12px;
  }
  .account-board .account-link {
    font-size: 14px;
  }
  .account-board .account-link .domain {
    display: inline;
  }
  .identity-info {
    flex-wrap: wrap;
  }
  .profiles.narrow :deep(thead) {
    display: none;
  }
  .account-board .primary-tools {
    border: 0;
    padding: 0;
  }
}
.chart-label {
  font-size: 12px;
  color: var(--muted);
  margin-right: 3px;
}
.account-name {
  gap: 7px;
}
.identity {
  display: grid;
  gap: 1px;
  grid-template-columns: minmax(0, 1fr);
}
.identity-info,
.status-mark,
.account-link {
  display: flex;
  align-items: center;
}
.account-link {
  padding: 0;
  border: 0;
  background: none;
  min-width: 0;
  text-align: left;
  font: inherit;
  font-weight: 550;
  font-size: 13px;
  color: var(--fg);
  cursor: pointer;
  gap: 0;
}
.account-link:hover {
  color: var(--accent);
}
.identity-info {
  gap: 6px;
  color: var(--muted);
  font-size: 12px;
}
.status-mark {
  white-space: nowrap;
}
.status-mark[data-state='有余量'] {
  color: var(--teal);
}
.status-mark[data-state='受限'],
.status-mark[data-state='预计耗尽'],
.status-mark[data-state='待确认'],
.status-mark.low {
  color: var(--signal);
}
.status-mark .account-dot {
  background: currentColor;
  width: 6px;
  height: 6px;
}
.plan-flag {
  max-width: 50%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  line-height: 16px;
  padding: 0 6px;
  border-radius: 5px;
  background: var(--z-color-fill-secondary);
}
.profiles :deep(table) {
  --table-row-gap: 0px;
  border-spacing: 0;
  table-layout: fixed;
  width: 100%;
}
.profiles :deep(td),
.profiles :deep(th) {
  font-family: system-ui, sans-serif;
  letter-spacing: normal;
  font-variant-numeric: tabular-nums;
}
.profiles :deep(td) {
  padding: 2px 8px;
  line-height: 1.25;
  border-radius: 0;
  border-bottom: 1px solid var(--edge);
}
.profiles :deep(th) {
  padding-inline: 8px;
  font-size: 13px;
  color: var(--muted);
  font-weight: 500;
}
.profiles :deep(tbody tr:last-child td) {
  border-bottom: 0;
}
.profiles :deep(th:nth-child(2)) {
  text-align: left;
}
.profiles :deep(th:nth-child(2) button) {
  justify-content: flex-start;
}
.profiles :deep(.window-balance) {
  line-height: 1.2;
  gap: 4px;
  padding: 0;
}
.profiles :deep(.window-balance > small) {
  font-size: 12px;
  color: var(--muted);
}
.profiles :deep(.window-head b) {
  font-size: 13px;
}
.profiles :deep(.window-balance[data-period='week'] .limit-bar:not(.low) i:first-child) {
  background: var(--accent);
}
.profiles :deep(.cells button) {
  height: 15px;
}
.profiles :deep(.cells button:not(.blank)) {
  display: flex;
  align-items: end;
  background: none;
}
.profiles :deep(.cells button:not(.blank)::after) {
  content: '';
  width: 100%;
  border-radius: 2px 2px 0 0;
  height: var(--height);
  min-height: 2px;
  background: color-mix(in srgb, var(--accent) var(--level), var(--edge));
}
.profiles :deep(.cells button:not(.blank):hover::after) {
  background: var(--accent);
}
.profiles :deep(.cells button.reset::after) {
  margin-bottom: 3px;
  max-height: calc(100% - 3px);
}
.mobile-windows {
  display: grid;
  gap: 10px;
  grid-template-columns: repeat(auto-fit, minmax(min(155px, 100%), 1fr));
}
.mobile-usage {
  margin-top: 8px;
  gap: 7px;
}
.profiles.narrow :deep(td) {
  padding-block: 14px;
}
@media (max-width: 690px) {
  .query {
    flex: 1 1 145px;
  }

  .account-board {
    gap: 9px;
  }
  .profiles :deep(.window-head) {
    flex-wrap: wrap;
    gap: 2px;
  }
  .profiles :deep(.window-head b),
  .profiles :deep(.window-head span) {
    font-size: 12px;
  }
  .profiles :deep(.window-head small) {
    font-size: 11px;
  }
  .profiles :deep(.window-balance > small) {
    font-size: 11px;
  }
  .profiles :deep(.window-balance) {
    align-content: start;
  }
  .mobile-windows {
    align-items: start;
  }
  .mobile-usage {
    gap: 6px;
  }
  .mobile-usage > b {
    font-size: 13px;
  }
  .mobile-usage > small {
    font-size: 12px;
  }
  .profiles :deep(.cells button) {
    height: 24px;
  }
}
.comparison {
  padding: 12px;
  font-size: 13px;
}
@media (max-width: 690px) {
  .list-tools,
  .tool-group {
    width: 100%;
  }

  .sort,
  .states {
    flex: 1 1 90px;
    min-width: 0;
  }
  .actions {
    justify-content: space-between;
  }
  .selection {
    padding-left: 0;
    border: none;
  }
  .comparison {
    padding: 0;
    grid-template-columns: 1fr;
  }
  .comparison .stat + .stat {
    border-left: 0;
    padding-left: 0;
    border-top: 1px solid var(--edge);
    padding-top: 10px;
  }
}
</style>
