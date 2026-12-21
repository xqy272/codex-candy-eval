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
import { computed, ref, shallowRef, watch } from 'vue'
import {
  ArrowDownWideNarrow,
  ArrowUpNarrowWide,
  ChartNoAxesColumn,
  CircleCheck,
  Database,
  CalendarDays,
  Clock3,
  HandCoins,
  CircleHelp,
  Search,
  SlidersHorizontal,
  X,
} from '@lucide/vue'
import { trackDialogViewport } from '../src/dialogViewport'
import { num, time, planName, hour } from './metrics'
import { series, requestWindow, compare, type Profile, type Series } from './portfolio'
import type { Usage } from './data'
import { useCompactTable } from './layout'
import WindowBalance from './WindowBalance.vue'
import type { Limits } from './limits'
import { amount, accountTotals, type Report } from './economics'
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
const summary = shallowRef<Report>()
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
  () => new Map(summary.value ? accountTotals(summary.value, false).map((a) => [a.id, a]) : []),
)
function tokens(id: string) {
  const stats = spending.value.get(id)?.stats
  return stats && (stats.input || stats.output) ? stats.input + stats.output : null
}
const span = ref('12')
const absolute = ref(false)
const hours = computed(() => Number(span.value))
const requestTotals = computed(() => requestWindow(props.usage, hours.value))
function requests(p: Profile) {
  const { data, total } = requestTotals.value
  const row = data.get(p.id)
  const count = hours.value === 24 ? p.requests : (row?.count ?? (p.requests === 0 ? 0 : null))
  return {
    requests: count,
    share: count == null || !total || props.usage?.partial ? null : (100 * count) / total,
    success:
      count && row?.ok != null ? (100 * row.ok) / count : hours.value === 24 ? p.success : null,
    failed: row?.failed,
  }
}
function financial(id: string) {
  const item = spending.value.get(id)
  if (!item || !summary.value) return
  const s = item.stats
  const revenue =
    summary.value.version != null && s.priced + s.resolved === s.count ? s.revenue : null
  return {
    cost: item.cost,
    revenue,
    net: item.cost != null && revenue != null ? item.cost - revenue : null,
  }
}
defineExpose({ financial, span })
const hasPurchases = computed(() => Object.keys(summary.value?.plans ?? {}).length > 0)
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
  net: '24h 净支出',
  daily: '采购日均',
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

const daily = (p?: NonNullable<Report['purchases']>[string]) =>
  p && p.elapsed > 0 ? p.amount / p.elapsed : null
const names = new Intl.Collator('zh-CN', { numeric: true })
const visible = computed(() => {
  const filter = filters.find((f) => f.label === status.value)
  return matched.value
    .filter((p) => (filter ? filter.match(p) : !status.value || p.a.state === status.value))
    .map((p) => {
      const finance = financial(p.id)
      return {
        ...p,
        ...requests(p),
        purchase: summary.value?.purchases?.[p.id],
        purchaseAmount: summary.value?.purchases?.[p.id]?.amount ?? null,
        elapsed: summary.value?.purchases?.[p.id]?.elapsed ?? null,
        available: props.estimates.get(p.id)?.available ?? null,
        tokens: tokens(p.id),
        daily: daily(summary.value?.purchases?.[p.id]),
        finance,
        net: finance?.net ?? null,
        totals: spending.value.get(p.id)?.stats,
        reset: p.week !== null ? p.reset : null,
        shortReset: p.short !== null ? (p.a.short.reset ?? null) : null,
        recovery: p.a.recovery,
      }
    })
    .sort((a, b) => {
      const x = a[order.value],
        y = b[order.value]
      if (x === y) return names.compare(a.name, b.name)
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
    cells:
      chart.value === 'requests'
        ? undefined
        : series(p.a, chart.value, props.end, props.usage, hours.value),
  })),
)
const peak = computed(() =>
  matrix.value.reduce(
    (n, r) =>
      Math.max(
        n,
        r.cells
          ? r.cells.reduce((max, c) => Math.max(max, c.value ?? 0), 0)
          : (requestTotals.value.data.get(r.p.id)?.peak ?? 0),
      ),
    0,
  ),
)
const pct = (n: number | null) => (n === null ? '—' : num(n) + '%')
const format = (n: number | null) => (n === null ? '—' : num(n))
const compact = useCompactTable(940)
const tight = useCompactTable(1110)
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
const hourTitle = computed(
  () => ({ requests: '请求', week: '周增量', short: '短窗增量' })[chart.value],
)
const compactColumns: TableColumn[] = [
  { key: 'available', kind: 'custom', label: '账号', minWidth: 210 },
]
const columns = computed<TableColumn[]>(() => {
  const result: TableColumn[] = [
    {
      key: 'available',
      kind: 'custom',
      label: props.scoped ? '周剩余' : '预计可用',
      sortable: true,
      minWidth: 435,
    },
    {
      key: 'requests',
      kind: 'custom',
      label: hourTitle.value + ' · ' + span.value + 'h',
      sortable: true,
      minWidth: tight.value ? 135 : 126,
    },
    { key: 'success', kind: 'numeric', label: '质量', sortable: true, minWidth: 96 },
  ]
  if (!props.scoped && spending.value.size) {
    if (hasTokens.value)
      result.push({ key: 'tokens', kind: 'numeric', label: 'Token', sortable: true, minWidth: 88 })
    if (!tight.value)
      result.push({ key: 'net', kind: 'numeric', label: '净支出', sortable: true, minWidth: 94 })
    if (hasPurchases.value)
      result.push({
        key: 'daily',
        kind: 'numeric',
        label: '采购日均',
        sortable: true,
        minWidth: tight.value ? 145 : 165,
      })
  }
  return result
})
function sort(s?: TableSort) {
  order.value = s
    ? s.key === 'available' && props.scoped
      ? 'week'
      : (s.key as keyof typeof fields)
    : 'requests'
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
              { value: '12', label: '近 12 小时' },
              { value: '24', label: '近 24 小时' },
            ]"
          />
          <ZButton
            size="small"
            variant="text"
            :aria-pressed="absolute"
            @click="absolute = !absolute"
            >{{ absolute ? '重置时刻' : '重置倒计时' }}</ZButton
          >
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
            左侧 5 小时，右侧 7 天。用量为已计价金额 / 预计满额。≈ 表示推算，*
            表示计价不全。点击账号查看精确金额、重置时间和来源。
          </p>
          <p>
            成功率和请求时段一致。缓存、Token 和补贴按近 24
            小时统计。图标表示有共享补贴，详情见账号概况。采购为累计净投入和截至今日日均，周期为已用天数
            / 预计天数。
          </p>
          <span class="legend"
            >0 <i v-for="i in 5" :key="i" :style="{ opacity: i / 5 }"></i>{{ num(peak)
            }}{{ unit }}</span
          >

          <p>
            柱越高，用量越大。请求图中暖色表示有失败、取消或未完成，进行中的请求单列。斜纹为缺测，橙线为重置。使用左右方向键查看相邻小时，按回车打开账号详情。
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
            预计可用取 5H 和周窗剩余金额中较小者，停用或受限时为零。未启用 5H 限额的套餐只看周窗。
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
          :sort="{
            key: scoped && order === 'week' ? 'available' : order,
            direction: desc ? 'desc' : 'asc',
          }"
          @sort-change="sort"
        >
          <template #header-available>
            <span class="paired-label" title="左侧 5 小时，右侧 7 天 · 已用 / 预计满额（美元）"
              ><span>账号</span><span>{{ scoped ? '周剩余' : '预计可用' }}</span></span
            >
          </template>
          <template #available="{ row: { p, cells } }">
            <div class="account-name">
              <ZCheckbox
                :aria-label="'选择 ' + p.name"
                :model-value="selected.has(p.id)"
                @update:model-value="toggle([p], $event)"
              />
              <div class="identity">
                <div class="identity-info">
                  <span
                    class="plan-flag"
                    :class="{
                      warn: low(p) || ['受限', '预计耗尽'].includes(p.a.state),
                      muted: !p.a.classified || !p.a.row.enabled,
                    }"
                    :title="statusText(p) + ' · ' + p.a.planReason"
                    ><i />{{ p.a.classified ? planName(p.a.plan) : '未知' }}</span
                  >
                  <button
                    type="button"
                    class="account-link"
                    :aria-label="p.name"
                    :title="p.name"
                    @click="emit('show', [p.id], '账号详情')"
                  >
                    <span class="ellipsis">{{ p.a.row.name }}</span
                    ><span v-if="p.name !== p.a.row.name" class="same-name">{{
                      p.name.slice(p.a.row.name.length)
                    }}</span>
                  </button>
                  <span class="status-mark" :class="{ warn: p.a.state !== '有余量' || low(p) }">
                    <template v-if="p.a.state !== '有余量' || low(p)">{{ statusText(p) }}</template>
                    <template v-else-if="p.available != null">
                      <CalendarDays
                        v-if="estimates.get(p.id)?.reason === '周窗限制'"
                        :size="13"
                        aria-label="周窗限制"
                      />
                      <Clock3
                        v-else-if="estimates.get(p.id)?.reason === '5H 限制'"
                        :size="13"
                        aria-label="5 小时限制"
                      />
                    </template>
                    <span
                      v-if="p.available != null"
                      class="usable"
                      :title="estimates.get(p.id)?.reason + ' · 预计可用 API 等价值'"
                      ><span class="visually-hidden">可用 </span
                      ><b>{{ amount(p.available) }}</b></span
                    >
                  </span>
                </div>
                <div class="quota-lines" :class="{ 'mobile-usage': compact }">
                  <WindowBalance
                    v-for="k in ['short', 'week'] as const"
                    :key="k"
                    :account="p.a"
                    :period="k"
                    :end="now"
                    :limit="estimates.get(p.id)"
                    :absolute="absolute"
                  />
                </div>
              </div>
            </div>
            <div v-if="compact" class="mobile-data">
              <HourCells
                interactive
                :usage="usage"
                :hours="hours"
                :p="p"
                :cells="cells"
                :peak="peak"
                :end="end"
                :unit="unit"
                @open="emit('show', [p.id], $event)"
              >
                <div class="compact-metrics">
                  <span>{{ span }}h {{ format(p.requests) }} 次</span
                  ><span>成功 {{ pct(p.success) }}</span
                  ><span>缓存 {{ pct(p.hit) }}</span>
                </div>
              </HourCells>
              <small v-if="p.purchase"
                >采购 {{ compactPrice(p.purchase.amount) }} · 日均 {{ amount(p.daily, '¥') }} ·
                {{ p.purchase.elapsed }} / {{ p.purchase.term }} 天</small
              >
            </div>
          </template>
          <template #requests="{ row: { p, cells } }">
            <div class="activity">
              <HourCells
                interactive
                :usage="usage"
                :hours="hours"
                :p="p"
                :cells="cells"
                :peak="peak"
                :end="end"
                :unit="unit"
                @open="emit('show', [p.id], $event)"
              >
                <div class="counts">
                  <b>{{ format(p.requests) }}</b
                  ><span>{{ roundPct(p.share) }}</span
                  ><span v-if="p.failed" class="warn">失败 {{ p.failed }}</span>
                </div>
              </HourCells>
            </div>
          </template>
          <template #header-success
            ><span :title="'成功率 · 近 ' + span + 'h / 缓存命中率 · 24h'">质量</span></template
          >
          <template #header-tokens
            ><span title="近 24 小时 · 输入含缓存和输出 / API 等价值">Token</span></template
          >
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
          <template #header-net><span title="近 24 小时成本减共享补贴">净支出</span></template>
          <template #net="{ row: { p } }">
            <button
              type="button"
              class="net-cost"
              v-if="p.finance && p.finance.cost != null"
              :title="
                '近 24 小时 · 成本 ' +
                amount(p.finance.cost, '¥') +
                ' · 共享补贴 ' +
                amount(p.finance.revenue, '¥')
              "
              @click="emit('show', [p.id], '账号详情')"
            >
              <b>{{ amount(p.finance.net, '¥') }}</b>
              <small v-if="p.finance.revenue == null">成本 {{ amount(p.finance.cost, '¥') }}</small>
              <small v-else-if="p.finance.revenue > 0" class="credit"
                ><HandCoins :size="12" /> {{ amount(p.finance.revenue, '¥') }}</small
              >
            </button>
            <span v-else>—</span>
          </template>
          <template #header-daily>
            <span class="paired-label" title="按日均投入排序 · 累计净投入 / 已用天数日均"
              ><span>采购</span><span>日均</span></span
            >
          </template>
          <template #daily="{ row: { p } }">
            <div v-if="p.purchase" class="purchase-cycle">
              <div
                class="price-pair"
                :title="
                  (p.purchase.estimated ? '设置价估算' : '已登记') + ' · 累计净投入 / 已用天数日均'
                "
              >
                <b>{{ p.purchase.estimated ? '≈' : '' }}{{ compactPrice(p.purchase.amount) }}</b>
                <span>{{ amount(p.daily, '¥') }}</span>
              </div>
              <div
                class="cycle-meter"
                :title="'已用 ' + p.purchase.elapsed + ' 天 · 预计 ' + p.purchase.term + ' 天'"
              >
                <span v-if="p.purchase.replacement" class="replacement">{{
                  p.purchase.replacement === 'free' ? '免费补号' : '补差价'
                }}</span>
                <span>{{ p.purchase.elapsed }} / {{ p.purchase.term }} 天</span>
                <b v-if="p.purchase.elapsed > p.purchase.term" class="overtime"
                  >+{{ p.purchase.elapsed - p.purchase.term }} 天</b
                >
                <span v-else-if="p.purchase.closed">已结束</span>
                <i v-else
                  ><i :style="{ width: (100 * p.purchase.elapsed) / p.purchase.term + '%' }"
                /></i>
              </div>
            </div>
            <span v-else class="muted">—</span>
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

.paired-label {
  display: flex;
  justify-content: space-between;
  align-items: center;
  width: 100%;
}
.profiles :deep(th:has(.paired-label) button),
.profiles :deep(th:has(.paired-label) button > span:first-child) {
  width: 100%;
}
.profiles :deep(th:last-child:has(.paired-label) button) {
  max-width: 190px;
}
.profiles :deep(th:first-child .paired-label) {
  padding-left: 24px;
}
.net-cost {
  display: inline-grid;
  align-items: center;
  grid-template-rows: 20px 20px;
  vertical-align: middle;
  justify-items: end;
  gap: 4px;
  cursor: pointer;
  border: 0;
  background: none;
  padding: 0;
  color: var(--fg);
  font: inherit;
  font-size: 13px;
  font-variant-numeric: tabular-nums;
}
.net-cost:hover b {
  color: var(--accent);
}
.net-cost small {
  color: var(--muted);
  font-size: 11.5px;
}
.net-cost .credit {
  display: flex;
  align-items: center;
  gap: 5px;
  color: var(--teal);
}
.profiles :deep(table) {
  table-layout: fixed;
  width: 100%;
  border-spacing: 0;
}
.profiles :deep(td),
.profiles :deep(th) {
  font-variant-numeric: tabular-nums;
  font-family: system-ui, sans-serif;
  letter-spacing: normal;
  padding-inline: clamp(7px, 1vw, 16px);
}
.profiles :deep(td) {
  height: 68px;
  padding-block: 6px;
  line-height: 1.25;
  border-radius: 0;
  border-bottom: 1px solid var(--edge);
}
.profiles :deep(tbody tr td) {
  border-top: none;
}
.profiles :deep(th) {
  font-size: 12px;
  color: var(--muted);
}
.profiles :deep(th:first-child button) {
  justify-content: start;
}
.account-name {
  gap: 8px;
  min-width: 0;
}
.identity {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 5px;
}
.identity-info,
.plan-flag,
.status-mark,
.account-link,
.counts,
.compact-metrics,
.price-pair,
.cycle-meter,
.quality span {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
}
.account-link {
  padding: 0;
  border: 0;
  cursor: pointer;
  background: none;
  font: inherit;
  font-weight: 580;
  color: var(--fg);
  text-align: left;
  font-size: 13px;
  line-height: 20px;
}
.account-link:hover {
  color: var(--accent);
}
.same-name {
  flex: none;
  font-size: 11px;
  color: var(--muted);
}
.plan-flag {
  font-size: 11px;
  gap: 4px;
  flex: none;
  padding: 2px 6px;
  line-height: 14px;
  color: var(--teal);
  background: color-mix(in srgb, currentColor 9%, var(--panel));
  border-radius: 5px;
  max-width: 28%;
  overflow: hidden;
  white-space: nowrap;
}
.plan-flag i {
  background: currentColor;
  height: 5px;
  width: 5px;
  border-radius: 50%;
  flex: none;
}
.status-mark {
  white-space: nowrap;
  font-size: 11px;
  margin-left: auto;
  color: var(--muted);
  flex: none;
  gap: 5px;
}
.status-mark .usable {
  font-size: 13px;
  color: var(--fg);
}
.status-mark.warn,
.warn .usable,
.plan-flag.warn {
  color: var(--signal);
}
.plan-flag.muted {
  color: var(--muted);
}
.quota-lines {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
}
.counts {
  height: 18px;
  line-height: 18px;
  font-size: 13px;
  gap: 5px;
}
.counts span {
  font-size: 11px;
  color: var(--muted);
}
.counts .warn {
  margin-left: auto;
  color: var(--signal);
}
.activity {
  max-width: 130px;
}
.quality,
.stacked-metric,
.purchase-cycle {
  display: grid;
  grid-template-rows: 20px 20px;
  gap: 4px;
  align-items: center;
  font-size: 13px;
  line-height: 1.2;
  font-variant-numeric: tabular-nums;
}
.quality {
  width: max-content;
  margin-left: auto;
}
.quality span {
  justify-content: space-between;
  min-width: 65px;
  gap: 8px;
  font-size: 12px;
}
.quality svg {
  color: var(--muted);
  flex: none;
}
.quality span:last-child,
.overtime {
  color: var(--teal);
}
.stacked-metric small,
.cycle-meter {
  color: var(--muted);
  font-size: 11.5px;
}
.stacked-metric {
  white-space: nowrap;
}
.purchase-cycle {
  max-width: 190px;
  margin-left: auto;
}
.price-pair,
.cycle-meter {
  justify-content: space-between;
  white-space: nowrap;
  gap: 5px;
}
.price-pair {
  height: 22px;
  font-size: 13px;
}
.price-pair span {
  margin-left: auto;
  color: var(--fg);
}
.cycle-meter > i {
  flex: 1;
  height: 4px;
  background: var(--edge);
  border-radius: 4px;
  overflow: hidden;
}
.cycle-meter > i > i {
  display: block;
  height: 100%;
  background: var(--teal);
  opacity: 0.7;
}
.replacement {
  font-size: 11px;
  color: var(--teal);
}
.narrow :deep(thead) {
  display: none;
}
.narrow :deep(td) {
  padding-block: 12px;
}
.mobile-data {
  display: grid;
  gap: 5px;
  margin-top: 8px;
}
.compact-metrics {
  justify-content: space-between;
  font-size: 12px;
  flex-wrap: wrap;
}
@media (max-width: 1160px) {
  .profiles :deep(td),
  .profiles :deep(th) {
    padding-inline: 6px;
  }
  .primary-tools {
    gap: 5px;
  }
  .query {
    width: 160px;
  }
  .quick button {
    padding: 4px 5px;
  }
  .quota-lines {
    gap: 6px;
  }
  .status-mark {
    gap: 3px;
  }
  .price-pair,
  .cycle-meter {
    font-size: 11px;
    gap: 3px;
    padding-inline: 3px;
  }
  .counts {
    gap: 3px;
  }
}
@media (max-width: 690px) {
  .primary-tools .actions {
    margin-left: 0;
  }
  .status-mark {
    flex-wrap: wrap;
    max-width: 42%;
    justify-content: end;
  }
  .identity-info {
    gap: 4px;
  }
  .account-link {
    font-size: 12.5px;
  }
  .quota-lines {
    gap: 4px;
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
