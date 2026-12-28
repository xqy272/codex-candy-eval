<script setup lang="ts">
import {
  ZButton,
  ZCard,
  ZSegmented,
  ZPagination,
  ZSelect,
  ZTable,
  ZTag,
  ZEmpty,
} from '@codex-proxy/ui'
import { useCompactTable } from './layout'
import ModelResearch from './ModelResearch.vue'
import Trends from './Trends.vue'
import Journal from './Journal.vue'
import Subscription from './Subscription.vue'
import InfoDialog from './InfoDialog.vue'
import Paged from './Paged.vue'
import { computed, ref, watch } from 'vue'
import { num, time, label, windows, planName, hour, type Account } from './metrics'
import { post, type Usage, type Counts } from './data'
import Sites from './Sites.vue'
const props = defineProps<{
  scope: string
  partial: boolean
  accounts: Account[]
  end: number
  loading: boolean
  usage?: Usage
  keys: { id: string; name: string }[]
  error: string
  narrowed: boolean
  clientKey: string
}>()
const emit = defineEmits<{
  show: [ids: string[], title: string]
  retry: []
  reset: []
  settings: []
}>()
const section = defineModel<string>('section', { required: true })
const groupMap = {
  用量: ['缓存分布', '低命中请求', '模型用量与效率'],
  趋势: ['趋势'],
  公益站: ['公益站'],
} as const
const analysisGroups = Object.keys(groupMap).map((value) => ({ value, label: value }))
const analysisGroup = ref<keyof typeof groupMap>('用量')
const analysisDetails = computed(() =>
  groupMap[analysisGroup.value].map((value) => ({ value, label: value })),
)
watch(
  () => section.value,
  (value) => {
    const group = (Object.keys(groupMap) as (keyof typeof groupMap)[]).find((key) =>
      groupMap[key].includes(value as never),
    )
    if (group) analysisGroup.value = group
  },
  { immediate: true },
)
watch(analysisGroup, (group) => {
  if (!groupMap[group].includes(section.value as never)) section.value = groupMap[group][0]
})
const research = ref(false)
const journal = ref(false)
watch(section, () => {
  research.value = false
  journal.value = false
})
const expanded = ref<string[]>([])
function toggle(name: string) {
  expanded.value = expanded.value.includes(name)
    ? expanded.value.filter((v) => v !== name)
    : [...expanded.value, name]
}
const by = ref<'model' | 'key' | 'transport' | 'size' | 'plan'>('model')
const dimensions = {
  model: '实际模型',
  key: '业务 Key',
  transport: '客户端传输',
  size: '输入规模',
  plan: '最近套餐',
}
const sizes = ['未知', '< 10k', '10k – 100k', '≥ 100k']
const keyName = (key: string) => props.keys.find((v) => v.id === key)?.name || key
const hit = (c: Counts) => (c.input ? num((100 * c.cached) / c.input) + '%' : '不可计算')
const accounts = computed(() => new Map(props.accounts.map((a) => [a.row.id, a])))
const historyStats = computed(() => {
  const histories = props.accounts.flatMap((a) => windows.map((k) => a[k].history))
  return histories.reduce(
    (out, h) => {
      out.merged += h?.mergedResets ?? 0
      out.omitted += h?.omittedEnds ?? 0
      out.incomplete += Number(!!h?.readIncomplete)
      return out
    },
    { merged: 0, omitted: 0, incomplete: 0 },
  )
})
// Round outward so formatting cannot overstate a bound.
const lower = (n: number) => num(Math.floor(n * 100) / 100)
const upperBound = (n: number) => num(Math.ceil(n * 100) / 100)
function bounds(reason: string, upper: number | null) {
  return (
    reason ||
    (upper === null
      ? '无有效读数'
      : '已用 ≥ ' + lower(100 - upper) + '% · 未用 ≤ ' + upperBound(upper) + '%')
  )
}
const cycles = computed(() => {
  const result = new Map<
    string,
    {
      id: string
      reset: number
      distance: number
      upper: number | null
      reason: string
      incomplete: boolean
    }[]
  >()
  for (const a of props.accounts)
    for (const k of windows) {
      for (const [reset, distance, upper, plan, reason] of a[k].history?.ends ?? []) {
        const name = planName(plan) + ' · ' + label[k]
        if (!result.has(name)) result.set(name, [])
        result.get(name)!.push({
          id: a.row.id,
          reset,
          distance,
          upper,
          reason,
          incomplete: !!a[k].history?.readIncomplete,
        })
      }
    }
  return [...result].map(([name, items]) => {
    items.sort((a, b) => b.reset - a.reset)
    const breakdown = new Map<string, number>()
    for (const item of items) {
      const group =
        item.reason ||
        (item.distance <= 300000
          ? '≤ 5 分钟'
          : item.distance <= hour
            ? '5 分钟至 1 小时'
            : '> 1 小时')
      breakdown.set(group, (breakdown.get(group) ?? 0) + 1)
    }
    const usable = items.filter((i) => i.upper !== null)
    return {
      name,
      items,
      breakdown: [...breakdown],
      incomplete: items.filter((i) => i.incomplete).length,
      eligible: usable.length,
      util: usable.length
        ? lower(100 - usable.reduce((s, i) => s + i.upper!, 0) / usable.length) + '%'
        : '未知',
    }
  })
})
const distribution = computed(() => {
  const groups = new Map<string, Counts>()
  for (const g of props.usage?.groups ?? []) {
    const a = accounts.value.get(g.account)
    const v =
      by.value === 'size'
        ? sizes[g.size]
        : by.value === 'plan'
          ? planName(a?.classified ? a.plan : '')
          : g[by.value]
    const row = groups.get(v)
    if (!row) groups.set(v, { ...g.counts })
    else for (const field of Object.keys(row) as (keyof Counts)[]) row[field] += g.counts[field]
  }
  return [...groups].sort((a, b) => b[1].input - a[1].input)
})
const hours = computed(() =>
  Array.from({ length: 24 }, (_, i) => {
    const v = props.usage?.hours[i]
    return v?.comparable ? v.input - v.cached : null
  }),
)
const hover = ref<number>()
const peak = computed(() => Math.max(1, ...hours.value.map((v) => v ?? 0)))
const threshold = ref('10000')
const size = computed(() => Number(threshold.value))
const page = ref(1)
const perPage = ref(10)
const start = computed(() => (page.value - 1) * perPage.value)
const offset = computed(() => Math.floor(start.value / 100) * 100)
const clock = new Intl.DateTimeFormat('zh-CN', {
  month: 'numeric',
  day: 'numeric',
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
  hour12: false,
})
const list = ref<Pick<Usage, 'anomalies' | 'anomalyCount' | 'partial'>>()
const pending = ref(false),
  failed = ref(false)
const selection = computed(() =>
  JSON.stringify([
    props.scope,
    props.clientKey,
    size.value,
    props.narrowed ? props.accounts.map((a) => a.row.id) : null,
  ]),
)
const retry = ref(0)
const batches = new Map<number, NonNullable<typeof list.value>>()
const displayed = computed(
  () =>
    list.value?.anomalies.slice(
      start.value - offset.value,
      start.value - offset.value + perPage.value,
    ) ?? [],
)
watch(perPage, () => {
  page.value = 1
})
watch(
  () => props.usage?.end,
  () => batches.clear(),
)
watch(selection, () => {
  page.value = 1
  batches.clear()
})
watch(
  () => list.value?.anomalyCount,
  (n) => {
    if (n != null) page.value = Math.min(page.value, Math.max(1, Math.ceil(n / perPage.value)))
  },
)
watch(
  [selection, offset, section, retry, () => props.usage?.anomalyCount, () => props.usage?.end],
  async (current, previous, invalidate) => {
    let stale = false
    invalidate(() => (stale = true))
    if (
      !props.usage ||
      current[0] !== previous?.[0] ||
      current[1] !== previous?.[1] ||
      current[2] !== previous?.[2]
    )
      list.value = undefined
    failed.value = false
    pending.value = false
    const u = props.usage
    if (!u || section.value !== '低命中请求') return
    const cached = batches.get(offset.value)
    if (cached) {
      list.value = cached
      return
    }
    if (!offset.value && ((!props.narrowed && size.value === 10000) || u.anomalyCount <= 100)) {
      const rows = u.anomalies.filter((a) => a.input >= size.value)
      list.value = {
        anomalies: rows,
        anomalyCount: u.anomalyCount <= 100 ? rows.length : u.anomalyCount,
        partial: u.partial,
      }
      return
    }
    pending.value = true
    try {
      const data = await post<Pick<Usage, 'anomalies' | 'anomalyCount' | 'partial'>>('usage', {
        clientKeyId: props.clientKey || null,
        end: u.end,
        anomalies: {
          minimum: size.value,
          offset: offset.value,
          ids: props.narrowed ? props.accounts.map((a) => a.row.id) : null,
        },
      })
      if (!stale) {
        list.value = data
        if (!data.partial) {
          batches.set(offset.value, data)
          if (batches.size > 4) batches.delete(batches.keys().next().value!)
        }
      }
    } catch {
      if (!stale) failed.value = true
    } finally {
      if (!stale) pending.value = false
    }
  },
  { immediate: true },
)
const compact = useCompactTable()
</script>
<template>
  <div class="analysis-switcher">
    <ZSegmented
      class="analysis-groups"
      aria-label="分析分组"
      v-model="analysisGroup"
      size="small"
      :options="analysisGroups"
    />
    <ZSelect
      v-if="analysisDetails.length > 1"
      class="analysis-detail"
      size="small"
      aria-label="分析内容"
      v-model="section"
      :options="analysisDetails"
    />
  </div>
  <template v-if="section === '公益站'">
    <div class="line" v-if="clientKey || narrowed">
      <small>站点统计需要全部 Key 和账号。</small><ZButton @click="emit('reset')">清除筛选</ZButton>
    </div>
    <Sites v-else :accounts="props.accounts" />
  </template>
  <template v-else-if="section === '模型用量与效率'">
    <details class="breakdown" @toggle="research = ($event.target as HTMLDetailsElement).open">
      <summary>长期模型对比 · 7 / 14 / 28 天</summary>
      <ModelResearch
        v-if="research"
        :key="scope"
        :accounts="props.accounts"
        :end="end"
        :client-key="clientKey"
        :loading="loading"
        :error="error"
        :partial="partial"
        @reset="emit('reset')"
      />
    </details>
    <Subscription
      efficiency-only
      :sync-number="0"
      initial="额度效率"
      :scope="scope"
      :narrowed="narrowed"
      :accounts="props.accounts"
      :end="end"
      :client-key="clientKey"
      :keys="keys"
      :loading="loading"
      :error="error"
      :partial="partial"
      @show="(ids, title) => emit('show', ids, title)"
      @reset="emit('reset')"
      @settings="emit('settings')"
    />
  </template>
  <template v-else-if="section === '趋势'">
    <details class="breakdown" @toggle="journal = ($event.target as HTMLDetailsElement).open">
      <summary>全池日趋势</summary>
      <template v-if="journal">
        <Journal v-if="!clientKey && !narrowed" />
        <div v-else class="line">
          <span>每日汇总仅适用于全池。</span
          ><ZButton @click="emit('reset')">切换到全部账号</ZButton>
        </div>
      </template>
    </details>
    <Trends
      :key="scope"
      :accounts="props.accounts"
      :client-key="clientKey"
      :loading="loading"
      :end="end"
      :error="error"
      @reset="emit('reset')"
    />
    <details class="breakdown">
      <summary>已结束窗口 · 近 7 天</summary>
      <ZCard>
        <div class="stack">
          <p>按有效周期等权平均。最后观测后仍可能消耗，离重置越远，已用下界越保守。</p>
          <small v-if="historyStats.merged || historyStats.omitted || historyStats.incomplete">
            合并重置偏移 {{ historyStats.merged }} 次 · 省略较早周期 {{ historyStats.omitted }} 个 ·
            读取不完整 {{ historyStats.incomplete }} 个窗口
          </small>
          <ZEmpty v-if="!cycles.length" title="暂无周期证据" size="small" />
          <div class="cycle stack" v-for="c in cycles" :key="c.name">
            <div class="line">
              <h3>{{ c.name }}</h3>
              <div class="controls">
                <span
                  >有效周期 <b>{{ c.eligible }} / {{ c.items.length }}</b></span
                >
                <span v-if="c.eligible * 2 >= c.items.length"
                  >样本利用率 <b>≥ {{ c.util }}</b></span
                >
                <ZTag v-else type="warning">有效不足一半</ZTag>
                <ZTag :type="c.items.length > c.eligible ? 'warning' : 'default'"
                  >异常 {{ c.items.length - c.eligible }}</ZTag
                >
                <ZButton
                  size="small"
                  :aria-expanded="expanded.includes(c.name)"
                  @click="toggle(c.name)"
                  >{{ expanded.includes(c.name) ? '收起' : '查看周期' }}</ZButton
                >
              </div>
            </div>
            <div v-if="expanded.includes(c.name)" class="stack">
              <div class="cycle-breakdown">
                <span v-if="c.eligible && c.eligible * 2 < c.items.length"
                  >仅 {{ c.eligible }} 个有效周期平均已用 ≥ {{ c.util }}，不代表整组</span
                >
                <span v-for="[reason, n] in c.breakdown" :key="reason">{{ reason }} · {{ n }}</span>
                <small v-if="c.incomplete">其中 {{ c.incomplete }} 个周期仅读取到部分历史</small>
              </div>
              <Paged :items="c.items" :label="c.name" v-slot="{ rows }">
                <ZTable
                  :data="rows"
                  :row-key="(row, index) => JSON.stringify([row.id, row.reset, index])"
                  :columns="
                    compact
                      ? [{ key: 'name', kind: 'custom', minWidth: 200, label: '账号与观测结果' }]
                      : [
                          { key: 'name', label: '账号', minWidth: 175 },
                          { key: 'reset', label: '重置时间', minWidth: 150 },
                          { key: 'distance', label: '提前观测', minWidth: 130 },
                          { key: 'used', label: '观测结果', minWidth: 255 },
                        ]
                  "
                >
                  <template #name="{ row }"
                    ><ZButton
                      variant="link"
                      type="primary"
                      class="account-link ended"
                      @click="emit('show', [row.id], c.name)"
                      ><span class="ellipsis">{{
                        accounts.get(row.id)?.row.name || row.id
                      }}</span></ZButton
                    >
                    <div v-if="compact">
                      <small
                        >{{ time(row.reset) }} 重置 · 提前 {{ num(row.distance / 60000) }} 分钟观测
                        {{ row.incomplete ? ' · 部分历史' : '' }}</small
                      >{{ bounds(row.reason, row.upper) }}
                    </div></template
                  >
                  <template #reset="{ row }"
                    >{{ time(row.reset) }}<small v-if="row.incomplete">部分历史</small></template
                  >
                  <template #distance="{ row }">{{ num(row.distance / 60000) }} 分钟</template>
                  <template #used="{ row }">{{ bounds(row.reason, row.upper) }}</template>
                </ZTable>
              </Paged>
            </div>
          </div>
        </div>
      </ZCard>
    </details></template
  >
  <ZButton v-else-if="error" @click="emit('retry')">{{ error }} · 重试</ZButton>
  <p v-else-if="!usage">正在读取用量…</p>
  <ZCard
    v-if="section === '缓存分布' && usage"
    title="输入与缓存"
    :description="'近 24 小时 · 截至 ' + time(usage.end)"
  >
    <template #actions>
      <div class="controls">
        <InfoDialog title="缓存统计说明"
          ><p>
            按请求发生时的 Key
            统计。套餐来自当前资料或近期历史，可能与请求当时不同。客户端传输方式可能与上游不同。跨请求恢复无法关联，未缓存输入含新增内容。
          </p></InfoDialog
        >
        <ZSelect
          size="small"
          class="filter"
          aria-label="统计维度"
          v-model="by"
          :options="Object.entries(dimensions).map(([value, label]) => ({ value, label }))"
        />
      </div>
    </template>
    <div class="stack">
      <span>{{ narrowed ? '只计可关联到筛选账号的记录' : '含已移出账号' }}</span>
      <p v-if="usage.partial" class="warn">扫描未完成，下列仅为已读部分</p>
      <div class="pair">
        <div class="stat">
          <span>加权缓存命中率</span><strong>{{ hit(usage.total) }}</strong
          ><small>缓存 {{ num(usage.total.cached) }} / 可比输入 {{ num(usage.total.input) }}</small>
        </div>
        <div class="stat">
          <span>未缓存输入 · Token</span
          ><strong>{{
            usage.total.comparable ? num(usage.total.input - usage.total.cached) : '未知'
          }}</strong
          ><small
            >已知输入 {{ num(usage.total.knownInput) }} · 可比 {{ usage.total.comparable }} / 计量
            {{ usage.total.counted }}</small
          >
        </div>
      </div>
      <p>
        <template v-if="!narrowed"
          >原生统计请求 {{ usage.nativeRequests ?? '未知' }} · 唯一记录 {{ usage.unique }} · 重复
          {{ usage.duplicates }} ·</template
        >
        明细请求 {{ usage.total.requests }} · 输入或缓存未知 {{ usage.total.unknown }} · 无效
        {{ usage.total.invalid }} · 失败或未完成 {{ usage.total.failed }} · 恢复标记
        {{ usage.total.recovered }}
      </p>
      <template v-if="!narrowed"
        ><div class="line">
          <h3>每小时未缓存输入</h3>
          <small>{{
            hover === undefined
              ? '峰值 ' +
                (hours.every((v) => v === null)
                  ? '未知'
                  : num(Math.max(...hours.map((v) => v ?? 0))))
              : time(usage.end + (hover - 24) * hour) +
                ' · ' +
                (hours[hover] === null ? '未知' : num(hours[hover]!))
          }}</small>
        </div>
        <div class="bars" @mouseleave="hover = undefined">
          <div
            v-for="(n, i) in hours"
            :key="i"
            tabindex="0"
            role="img"
            :aria-label="time(usage.end + (i - 24) * hour) + ' · 未缓存输入 ' + (n ?? '未知')"
            :class="{ missing: n === null }"
            @mouseenter="hover = i"
            @focus="hover = i"
            @blur="hover = undefined"
          >
            <i v-if="n !== null" :style="{ height: (100 * n) / peak + '%' }" />
          </div>
        </div>
      </template>
      <h3>消耗分布</h3>
      <Paged :items="distribution" :key="by" label="消耗分布" v-slot="{ rows }">
        <ZTable
          :data="rows"
          :columns="
            compact
              ? [{ key: 'group', kind: 'custom', minWidth: 200, label: dimensions[by] }]
              : [
                  { key: 'group', label: dimensions[by], minWidth: 200 },
                  { key: 'requests', label: '请求', kind: 'numeric' },
                  { key: 'comparable', label: '可比请求', kind: 'numeric' },
                  { key: 'input', label: '可比输入', kind: 'numeric', minWidth: 155 },
                  { key: 'fresh', label: '未缓存输入', kind: 'numeric', minWidth: 155 },
                  { key: 'hit', label: '命中率', kind: 'numeric' },
                ]
          "
        >
          <template #group="{ row: [v, c] }">
            <span :title="v">{{ by === 'key' ? keyName(v) + ' · ' + v.slice(-6) : v }}</span>
            <span class="track"
              ><i :style="{ width: (100 * c.input) / (usage.total.input || 1) + '%' }"></i
            ></span>
            <div v-if="compact">
              命中率 {{ hit(c) }} · 请求 {{ num(c.requests) }} 次<small
                >可比请求 {{ num(c.comparable) }} · 可比输入 {{ num(c.input) }} · 未缓存
                {{ num(c.input - c.cached) }}</small
              >
            </div>
          </template>
          <template #requests="{ row }">{{ num(row[1].requests) }}</template>
          <template #comparable="{ row }">{{ num(row[1].comparable) }}</template>
          <template #input="{ row }">{{ num(row[1].input) }}</template>
          <template #fresh="{ row }">{{ num(row[1].input - row[1].cached) }}</template>
          <template #hit="{ row }"
            ><b>{{ hit(row[1]) }}</b></template
          >
        </ZTable>
      </Paged>
    </div>
  </ZCard>
  <ZCard
    v-if="section === '低命中请求' && usage"
    title="低命中请求"
    description="近 24 小时 · 命中率低于 50% · 最新在前"
  >
    <template #actions>
      <div class="controls">
        <span>输入 Token</span>
        <ZSegmented
          size="small"
          aria-label="异常输入规模"
          v-model="threshold"
          :options="[
            { value: '10000', label: '≥ 10K' },
            { value: '100000', label: '≥ 100K' },
          ]"
        />
      </div>
    </template>
    <div class="stack">
      <p v-if="pending && !list">正在筛选全部低命中记录…</p>
      <ZButton v-else-if="failed" @click="retry++">明细读取失败 · 重试</ZButton>
      <template v-else-if="list">
        <p v-if="list.partial" class="warn">仅展示已扫描的部分记录</p>
        <ZEmpty v-if="!list.anomalyCount" size="small" title="当前范围没有低命中请求" />
        <template v-else>
          <div class="line compact-caption" v-if="compact">
            <span
              >{{ num(start + 1) }}–{{ num(start + displayed.length) }} /
              {{ num(list.anomalyCount) }} 条</span
            >
          </div>
          <ZTable
            :data="displayed"
            :columns="
              compact
                ? [{ key: 'hit', kind: 'custom', minWidth: 200, label: '请求与命中率' }]
                : [
                    { key: 'time', label: '请求时间 ↓', minWidth: 145 },
                    { key: 'key', label: '业务 Key', minWidth: 145 },
                    { key: 'model', label: '实际模型', minWidth: 200 },
                    { key: 'transport', label: '客户端传输', minWidth: 155 },
                    { key: 'counts', label: '缓存 / 输入', kind: 'numeric', minWidth: 200 },
                    { key: 'hit', label: '命中率', minWidth: 115, align: 'right' },
                  ]
            "
          >
            <template #time="{ row }">{{ clock.format(row.time) }}</template>
            <template #key="{ row }">{{ keyName(row.key) }}</template>
            <template #transport="{ row }"
              >{{ row.transport }} {{ row.recovered ? '恢复标记' : '' }}</template
            >
            <template #counts="{ row }">{{ num(row.cached) }} / {{ num(row.input) }}</template>
            <template #hit="{ row }">
              <div v-if="compact">
                <b>{{ row.model }}</b
                ><small
                  >{{ clock.format(row.time) }} · {{ keyName(row.key) }} · {{ row.transport }}
                  {{ row.recovered ? '恢复标记' : '' }}</small
                ><small>缓存 / 输入 {{ num(row.cached) }} / {{ num(row.input) }}</small>
              </div>
              <ZButton
                v-if="row.account && accounts.has(row.account)"
                variant="link"
                :type="row.cached ? 'primary' : 'warning'"
                @click="emit('show', [row.account], '请求记录 · 无法关联换号')"
              >
                {{ row.cached ? num((100 * row.cached) / row.input) + '%' : '零命中' }}
              </ZButton>
              <span v-else title="账号已不在当前范围">{{
                row.cached ? num((100 * row.cached) / row.input) + '%' : '零命中'
              }}</span>
            </template>
          </ZTable>
          <div v-if="list.anomalyCount > 10" role="group" aria-label="低命中请求分页">
            <ZPagination
              v-model:current-page="page"
              v-model:page-size="perPage"
              :page-sizes="[10, 20, 50, 100]"
              :total="list.anomalyCount"
            />
          </div>
          <span v-else-if="!compact" class="compact-caption">共 {{ list.anomalyCount }} 条</span>
        </template>
      </template>
    </div>
  </ZCard>
</template>

<style scoped>
.breakdown > summary {
  cursor: pointer;
  font-size: 13px;
  color: var(--accent);
  padding: 6px 0;
  font-weight: 550;
}
</style>
