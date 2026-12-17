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
  status = ref(''),
  chart = ref<Series>('requests')
const fields = {
  available: '预计可用',
  requests: '请求量',
  last: '最近请求',
  share: '请求占比',
  week: '周剩余',
  short: '5H 剩余',
  reset: '周重置',
  delta: '24h 周增量',
  seven: '7 天周增量',
  utilization: '周利用率',
  success: '成功率',
  hit: '缓存命中',
}
const order = ref<keyof typeof fields>('requests'),
  desc = ref(true)
const selected = computed(() => new Set(props.selected))
const visible = computed(() => {
  const q = term.value.trim().toLowerCase()
  return props.items
    .map((p) => ({ ...p, available: props.estimates.get(p.id)?.available ?? null }))
    .filter(
      (p) =>
        (!status.value || p.a.state === status.value) &&
        [p.id, p.name].some((s) => s.toLowerCase().includes(q)),
    )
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
  [true, false].map((checked) =>
    compare(props.items.filter((p) => selected.value.has(p.id) === checked)),
  ),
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

watch(
  () => [props.end, props.items.length],
  () => (focus.value = ''),
)
const pageKey = computed(() => [term.value, status.value, order.value, desc.value].join('/'))
</script>
<template>
  <ZCard title="账号对比" :description="visible.length + ' / ' + items.length + ' 个账号'">
    <template #actions>
      <div class="controls">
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
            ['', '有余量', '可参考', '受限', '待确认', '停用'].map((value) => ({
              value,
              label: value || '全部状态',
            }))
          "
        />
        <ZSelect
          class="filter"
          aria-label="排序依据"
          v-model="order"
          :options="Object.entries(fields).map(([value, label]) => ({ value, label }))"
        />
        <ZButton @click="desc = !desc">{{ desc ? '从高到低 ↓' : '从低到高 ↑' }}</ZButton>
      </div>
    </template>
    <div class="stack">
      <ZButton v-if="error" @click="emit('retry')">{{ error }} · 重试</ZButton>
      <p v-else-if="!usage">正在读取请求记录…</p>
      <p v-else-if="usage.partial" class="warn">仅统计已读请求，未读到记录的账号不判为空闲。</p>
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
          <ZButton @click="toggle(visible, true)" :disabled="!visible.length">全选筛选结果</ZButton>
          <ZButton v-if="selected.size" @click="emit('pick', [])">清空选择</ZButton>
        </div>
        <small v-if="selected.size">已选 {{ selected.size }} 个 · 可跨页勾选</small>
        <span v-else class="legend"
          >0 <i v-for="i in 5" :key="i" :style="{ opacity: i / 5 }"></i>{{ num(peak)
          }}{{ unit }}</span
        >
      </div>
      <small v-if="issue">{{ issue }}</small>
      <div v-else class="controls">
        <small>本窗已计价 / 预计满额 · 斜纹为受限余量</small>
        <InfoDialog title="额度估算说明">
          <p>
            右上角为快照时距重置的时间。下方是本窗口已计价的 API
            等价值和满窗估值，单位为美元。仅包含可匹配的 CPR
            记录，外部使用、模型组合和缓存会影响结果。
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
      <div v-if="selected.size" class="pair compare">
        <div class="stat" v-for="(g, i) in both" :key="i">
          <b>{{ i ? '其余' : '已选' }} · {{ g.size }} 个</b>
          <span
            >请求 {{ format(g.requests) }} 次 · {{ g.active }} 个活跃 · 命中 {{ pct(g.hit) }}</span
          >
          <small>平均周剩余 {{ pct(g.average) }} · {{ g.known }} 个启用账号有读数</small>
        </div>
      </div>
      <small class="cell-info">{{
        focus || '过去 24 小时 · 每格一小时 · 斜纹为缺测，橙线为重置'
      }}</small>
      <Paged :items="matrix" label="账号对比" :size="10" :key="pageKey" v-slot="{ rows }">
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
                :end="end"
                :limit="estimates.get(p.id)"
                mobile
              />
              <b v-if="estimates.has(p.id)"
                >预计可用 {{ amount(p.available) }} · {{ estimates.get(p.id)?.reason }}</b
              >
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
            <WindowBalance :account="p.a" :period="k" :end="end" :limit="estimates.get(p.id)" />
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
              <small>{{ estimates.get(p.id)?.reason ?? '—' }}</small>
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
