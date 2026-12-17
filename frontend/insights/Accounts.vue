<script setup lang="ts">
import {
  ZButton,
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
import { num, time, planName, hour } from './metrics'
import { series, compare, type Profile, type Series } from './portfolio'
import type { Usage } from './data'
import { useCompactTable } from './layout'
import InfoDialog from './InfoDialog.vue'
import WindowBalance from './WindowBalance.vue'
import type { Limits } from './limits'
import { amount } from './economics'
import HourCells from './HourCells.vue'
import Paged from './Paged.vue'
const props = defineProps<{
  scope?: string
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
const term = ref(''),
  status = ref('全部'),
  chart = ref<Series>('requests')
const fields = {
  available: '预计可用',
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
  p.a.state !== '受限' &&
  [p.short, p.week].some((v) => v !== null && v > 0 && v <= 10)
const soon = (p: Profile) =>
  p.a.row.enabled &&
  [p.a.short, p.a.week].some(
    (w) => w.left !== null && w.reset && w.reset > props.now && w.reset <= props.now + hour,
  )
const filters = [
  { label: '全部', match: () => true },
  { label: '受限', match: (p: Profile) => p.a.state === '受限' },
  { label: '余量偏低', match: low, hint: '启用且未受限，任一窗口剩余不超过 10%' },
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
const counts = computed(() => filters.map((f) => matched.value.filter(f.match).length))
const visible = computed(() => {
  const filter = filters.find((f) => f.label === status.value)
  return matched.value
    .filter((p) => (filter ? filter.match(p) : !status.value || p.a.state === status.value))
    .map((p) => ({
      ...p,
      available: props.estimates.get(p.id)?.available ?? null,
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
  visible.value.map((p) => ({ p, cells: series(p.a, chart.value, props.end, props.usage) })),
)
const peak = computed(() =>
  matrix.value.reduce((n, r) => Math.max(n, ...r.cells.map((c) => c.value ?? 0)), 0),
)
const pct = (n: number | null) => (n === null ? '—' : num(n) + '%')
const format = (n: number | null) => (n === null ? '—' : num(n))
const stamp = (i: number) => time(props.end + (i - 24) * hour)
const descCell = (p: Profile, i: number, n: number | null, reset: boolean) =>
  p.name +
  ' · ' +
  stamp(i) +
  ' 起 · ' +
  (n === null ? '缺测' : num(n) + unit.value) +
  (reset ? ' · 重置' : '')
const compact = useCompactTable(1070)
const compactColumns: TableColumn[] = [
  { key: 'account', kind: 'custom', label: '账号与近 24 小时用量', minWidth: 210 },
]
const columns: TableColumn[] = [
  { key: 'account', label: '账号 / 套餐', minWidth: 175 },
  { key: 'pattern', label: '过去 24 小时', minWidth: 190 },
  { key: 'short', label: '5H 剩余', minWidth: 157 },
  { key: 'week', label: '周剩余', minWidth: 157 },
  { key: 'available', label: '预计可用', minWidth: 108 },
  { key: 'requests', label: '请求 / 占比', minWidth: 108 },
  { key: 'success', label: '成功 / 命中', minWidth: 111 },
].map(
  (c): TableColumn =>
    c.key in fields ? { ...c, kind: 'numeric', sortable: true } : { ...c, kind: 'custom' },
)
function sort(s?: TableSort) {
  order.value = s ? (s.key as keyof typeof fields) : 'requests'
  desc.value = s?.direction !== 'asc'
}

const focus = ref('')

watch([() => props.end, () => props.items.length, () => props.scope], () => (focus.value = ''))
const pageKey = computed(() =>
  JSON.stringify([props.scope, term.value, status.value, order.value, desc.value]),
)
</script>
<template>
  <ZCard title="账号对比" :description="visible.length + ' / ' + items.length + ' 个账号'">
    <template #actions>
      <div class="controls account-tools">
        <ZInput
          class="search"
          type="search"
          aria-label="查找账号"
          placeholder="名称或账号 ID"
          v-model="term"
          clearable
        />
        <ZSelect
          class="filter"
          aria-label="账号状态"
          v-model="status"
          :options="
            ['全部', '有余量', '可参考', '受限', '待确认', '停用', '余量偏低', '1 小时内重置'].map(
              (value) => ({
                value,
                label: value === '全部' ? '全部状态' : value,
              }),
            )
          "
        />
        <ZSelect
          class="filter"
          aria-label="排序依据"
          v-model="order"
          @change="desc = !['reset', 'shortReset', 'recovery'].includes(order)"
          :options="Object.entries(fields).map(([value, label]) => ({ value, label }))"
        />
        <ZButton @click="desc = !desc">{{ desc ? '从高到低 ↓' : '从低到高 ↑' }}</ZButton>
      </div>
    </template>
    <div class="stack account-board">
      <div class="line">
        <div class="account-quick" role="group" aria-label="关注账号">
          <button
            v-for="(filter, i) in filters"
            :key="filter.label"
            type="button"
            :title="filter.hint"
            :aria-pressed="status === filter.label"
            @click="status = status === filter.label ? '全部' : filter.label"
          >
            <span>{{ filter.label }}</span
            ><b>{{ counts[i] }}</b>
          </button>
        </div>
        <div class="controls">
          <ZButton @click="toggle(visible, true)" :disabled="!visible.length">全选筛选结果</ZButton>
          <ZButton v-if="selected.size" @click="emit('pick', [])">清空选择</ZButton>

          <small v-if="selected.size">已选 {{ selected.size }} 个</small>
        </div>
      </div>
      <small v-if="status === '余量偏低' || status === '1 小时内重置'">{{
        filters.find((f) => f.label === status)?.hint
      }}</small>
      <ZButton v-if="error" @click="emit('retry')">{{ error }} · 重试</ZButton>
      <p v-else-if="!usage">正在读取请求记录…</p>
      <p v-else-if="usage.partial" class="warn">仅统计已读请求，未读到记录的账号不判为空闲。</p>
      <div v-if="selected.size" class="pair compare">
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
            >请求 {{ format(g.requests) }} 次 · {{ g.active }} 个活跃 · 命中 {{ pct(g.hit) }}</span
          >
        </div>
      </div>
      <div class="line">
        <div class="controls">
          <ZSegmented
            aria-label="热力图指标"
            v-model="chart"
            size="small"
            @change="focus = ''"
            :options="[
              { label: '请求量', value: 'requests' },
              { label: '周增量', value: 'week' },
              { label: '5H 增量', value: 'short' },
            ]"
          />
        </div>
        <span class="legend"
          >0 <i v-for="i in 5" :key="i" :style="{ opacity: i / 5 }"></i>{{ num(peak)
          }}{{ unit }}</span
        >
        <small v-if="issue">{{ issue }}</small>
        <div v-else class="controls">
          <small>本窗已计价 / 预计满额 · 斜纹为受限余量</small>
          <InfoDialog title="额度估算说明">
            <p>
              右上角为距重置的时间。重置仅影响对应窗口，另一窗口仍可能限制使用。下方是本窗口已计价的
              API 等价值和满窗估值，单位为美元。仅包含可匹配的 CPR
              记录，外部使用、模型组合和缓存会影响结果。5H
              斜纹优先按近期两窗共同消耗的比例计算，配对不足才按美元估值换算。美元可用值取两窗估值的较小值。
            </p>
            <p>
              按近 7 天匹配的用量折算，至少 5
              个百分点，优先本账号，再用同套餐。悬停金额查看依据。窗口重置时间不匹配时隐藏本窗金额。
            </p>
            <p>
              预计可用取 5H 和周窗剩余金额中较小者，停用或受限时为零。未启用 5H 限额的套餐只看周窗。
            </p>
          </InfoDialog>
        </div>
      </div>
      <small class="cell-info">{{
        focus || '过去 24 小时 · 每格一小时 · 斜纹为缺测，橙线为重置'
      }}</small>
      <Paged :items="matrix" label="账号对比" :size="20" :key="pageKey" v-slot="{ rows }">
        <ZTable
          class="profiles"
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
                :aria-label="'选择 ' + p.name"
                :model-value="selected.has(p.id)"
                @update:model-value="toggle([p], $event)"
              />
              <div>
                <ZButton
                  variant="link"
                  type="primary"
                  class="account-link"
                  :title="p.name"
                  @click="emit('show', [p.id], '账号详情')"
                >
                  <span class="ellipsis">{{ p.name }}</span>
                </ZButton>
                <div class="account-meta">
                  <small
                    ><i class="account-dot" :data-state="p.a.state"></i
                    >{{ p.a.classified ? planName(p.a.plan) : p.a.planReason }} ·
                    {{ p.a.state }}</small
                  >
                  <small class="account-id" :title="p.id">#{{ p.id.slice(-6) }}</small>
                </div>
              </div>
            </div>
            <div v-if="compact" class="mobile-usage">
              <WindowBalance
                v-for="k in ['short', 'week'] as const"
                :key="k"
                :account="p.a"
                :period="k"
                :end="now"
                :limit="estimates.get(p.id)"
                mobile
              />
              <b v-if="estimates.has(p.id)"
                >预计可用 {{ amount(p.available) }} · {{ estimates.get(p.id)?.reason }}</b
              >
              <small v-if="p.a.recovery">可能恢复 {{ time(p.a.recovery) }}</small>
              <HourCells
                :p="p"
                :cells="cells"
                :peak="peak"
                :desc-cell="descCell"
                @describe="focus = $event"
                @open="emit('show', [p.id], $event)"
              />
              <small>请求 {{ format(p.requests) }} 次 · 占比 {{ pct(p.share) }}</small>
              <small>成功率 {{ pct(p.success) }} · 缓存命中 {{ pct(p.hit) }}</small>
              <small
                >周重置 {{ time(p.reset) }} · 周增量 24h / 7天 {{ format(p.delta) }} /
                {{ format(p.seven) }}</small
              >
            </div>
          </template>
          <template #header-pattern
            ><div class="ticks">
              <span v-for="i in [0, 6, 12, 18]" :key="i">{{ stamp(i).slice(-5) }}</span>
            </div></template
          >
          <template #pattern="{ row: { p, cells } }">
            <HourCells
              :p="p"
              :cells="cells"
              :peak="peak"
              :desc-cell="descCell"
              @describe="focus = $event"
              @open="emit('show', [p.id], $event)"
            />
            <small class="heat-caption">周增量 {{ format(p.delta) }} / {{ format(p.seven) }}</small>
          </template>
          <template v-for="k in ['short', 'week'] as const" :key="k" #[k]="{ row: { p } }">
            <WindowBalance :account="p.a" :period="k" :end="now" :limit="estimates.get(p.id)" />
          </template>
          <template #available="{ row: { p } }">
            <div
              class="limit-amount"
              :class="{
                warn: estimates.get(p.id)?.reason === '周窗限制',
                unavailable: !p.available,
              }"
            >
              <strong>{{ amount(p.available) }}</strong>
              <small v-if="p.a.recovery" :title="'可能恢复 ' + time(p.a.recovery)"
                >约
                {{
                  p.a.recovery - end < 24 * hour
                    ? time(p.a.recovery).slice(-5)
                    : time(p.a.recovery).split(' ')[0]
                }}
                恢复</small
              >
              <small v-else>{{ estimates.get(p.id)?.reason ?? '—' }}</small>
            </div>
          </template>
          <template #requests="{ row: { p } }"
            ><b>{{ format(p.requests) }}</b
            ><small>{{ pct(p.share) }}</small></template
          >
          <template #success="{ row: { p } }">
            <b title="成功率">{{ pct(p.success) }}</b>
            <small title="缓存命中率">{{ pct(p.hit) }}</small>
          </template>
        </ZTable>
      </Paged>
      <small
        >请求按所选 Key 的近 24
        小时记录统计，占比以筛选分组和套餐前为准。额度为账号共享。周增量依次为近 24 小时和近 7
        天的百分点，点账号查看最近请求和周利用率。— 表示缺少可用数据。</small
      >
    </div></ZCard
  >
</template>
