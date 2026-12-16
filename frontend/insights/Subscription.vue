<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ZCard, ZButton, ZSelect, ZSegmented, ZTable, ZEmpty, ZTag } from '@codex-proxy/ui'
import { post } from './data'
import { amount, economics, type Report } from './economics'
import { num, time, planName, type Account } from './metrics'
import { useCompactTable } from './layout'
import Paged from './Paged.vue'
import Efficiency from './Efficiency.vue'
import CyclePool from './CyclePool.vue'
import InfoDialog from './InfoDialog.vue'
import Pricing from './Pricing.vue'
const props = defineProps<{
  accounts: Account[]
  directory: Account[]
  clientKey: string
  keys: { id: string; name: string }[]
  end: number
  loading: boolean
  error: string
  partial: boolean
}>()
const emit = defineEmits<{ show: [ids: string[], title: string]; reset: [] }>()
const compact = useCompactTable()
const page = ref('订阅经济性')
const dimension = ref('账号')
const days = ref(1)
const mode = ref('自动估算')
const estimate = computed(() => mode.value === '自动估算')
const windowType = ref('week')
const report = ref<Report>()
const busy = ref(false),
  error = ref(''),
  reload = ref(0)
const ids = computed(() => props.accounts.map((a) => a.row.id).sort())
const query = computed(() =>
  JSON.stringify({
    ids: ids.value,
    estimate: estimate.value,
    clientKeyId: props.clientKey || null,
    days: days.value,
    window: page.value === '资源效率' ? windowType.value : 'summary',
  }),
)
const settings = ref(false)
const reporting = computed(() => ['订阅经济性', '资源效率'].includes(page.value))
watch(page, (p) => {
  if (p === '成本设置') settings.value = true
})
watch(
  [query, () => props.end, () => props.loading, () => props.error, reporting, reload],
  async (_, __, cleanup) => {
    let cancelled = false
    cleanup(() => (cancelled = true))
    report.value = undefined
    error.value = ''
    busy.value = false
    if (!reporting.value || props.loading || !props.end || props.error || !ids.value.length) return
    if (ids.value.length > 1000) {
      error.value = '一次最多核算 1,000 个账号，请先缩小范围。'
      return
    }
    busy.value = true
    try {
      const result = await post<Report>('economics', JSON.parse(query.value))
      if (!Array.isArray(result.groups) || !Array.isArray(result.samples)) throw Error()
      if (!cancelled) report.value = result
    } catch {
      if (!cancelled) error.value = '核算读取失败，请重新读取或缩小范围。'
    } finally {
      if (!cancelled) busy.value = false
    }
  },
  { immediate: true },
)
const data = computed(() =>
  report.value ? economics(report.value, !!props.clientKey || props.partial) : undefined,
)
const accountMap = computed(() => new Map(props.accounts.map((a) => [a.row.id, a.row.name])))
const lines = computed(() => {
  const d = data.value
  if (!d) return []
  const rows =
    dimension.value === '账号' ? d.accounts : dimension.value === '业务 Key' ? d.keys : d.models
  return [...rows]
    .sort((a, b) => b.stats.reference - a.stats.reference || b.stats.hosted - a.stats.hosted)
    .map((row) => ({
      ...row,
      income:
        report.value?.version != null &&
        !report.value.partial &&
        !props.partial &&
        row.stats.priced + row.stats.resolved === row.stats.count
          ? row.stats.revenue
          : null,
      name:
        dimension.value === '账号'
          ? accountMap.value.get(row.id) || row.id
          : dimension.value === '业务 Key'
            ? (props.keys.find((k) => k.id === row.id)?.name || '历史 Key') +
              ' · ' +
              row.id.slice(-6)
            : row.id || '缺少模型',
    }))
})
const reasonLabels: Record<string, string> = {
  history: '早于首版价格',
  catalog: '价格目录为空',
  model: '型号缺价或未知',
  tier: '服务档或长输入档缺价',
  tokens: 'Token 缺失或不一致',
  image: '包含图像用量',
}
const currency = (n: number | null) => amount(n, '¥')
const profit = computed(() => data.value?.profit ?? null)
const visibleCost = computed(() => dimension.value !== '模型' && !props.clientKey)
const reference = computed(() => data.value?.all.reference ?? 0)
const charged = computed(() => data.value?.all.billed ?? 0)
const accountsCount = computed(() => data.value?.accounts.length ?? 0)
const unpriced = computed(() => (data.value?.all.count ?? 0) - (data.value?.all.priced ?? 0))
const money = (n: number, priced: number) => (priced ? amount(n) : '—')
function summary() {
  const r = report.value,
    d = data.value
  if (!r || !d) return undefined
  return {
    start: new Date(r.start).toISOString(),
    end: new Date(r.end).toISOString(),
    version: r.version,
    accounts: d.accounts.length,
    partial: r.partial || props.partial || !!r.missingProfiles,
    singleKey: !!props.clientKey,
    priced: d.all.priced,
    count: d.all.count,
    estimate: estimate.value,
    estimatedBefore: r.estimatedBefore ?? null,
    cprUSD: d.all.known ? d.all.hosted : null,
    cprRecords: d.all.known,
    substitutedRecords: d.all.fallback,
    reasons: r.reasons,
    apiUSD: d.all.priced ? d.all.reference : null,
    normalizedUSD: d.all.priced ? d.all.base : null,
    costCNY: d.cost,
    revenueCNY: d.revenueReady && !props.partial ? d.all.revenue : null,
    profitCNY: d.profit,
    ...(page.value === '资源效率' && !props.clientKey
      ? {
          window: r.window,
          coverage: r.coverage,
          matchedIntervals: r.samples.reduce((n, s) => n + s.stats.intervals, 0),
        }
      : {}),
  }
}
defineExpose({ summary })
const views = ['订阅经济性', '资源效率', '账号周期', '成本设置'].map((value) => ({
  value,
  label: value,
}))
</script>
<template>
  <div class="stack subscription">
    <div class="line">
      <ZSegmented size="small" v-model="page" aria-label="订阅视图" :options="views" />
      <div class="controls" v-if="reporting">
        <ZSegmented
          v-model="mode"
          aria-label="估算方式"
          :options="[
            { label: '自动估算', value: '自动估算' },
            { label: '仅历史价', value: '仅历史价' },
          ]"
        />
        <ZSelect
          class="filter"
          v-if="page === '资源效率'"
          aria-label="额度窗口"
          v-model="windowType"
          :options="[
            { value: 'week', label: '周额度' },
            { value: 'short', label: '5H 额度' },
          ]"
        />
        <ZSelect
          class="filter"
          aria-label="核算时段"
          v-model="days"
          :options="[
            { value: 1, label: '近 24 小时' },
            { value: 7, label: '近 7 天' },
          ]"
        />
      </div>
    </div>
    <Pricing
      v-if="settings"
      v-show="page === '成本设置'"
      :accounts="directory"
      :keys="keys"
      :scoped="!!clientKey"
      :disabled="loading || !!props.error"
      @saved="reload++"
      @reset="emit('reset')"
    />
    <template v-if="page === '账号周期'">
      <div v-if="clientKey" class="line">
        <small>账号周期以整个账号为单位，需使用全部 Key。</small
        ><ZButton @click="emit('reset')">切换到全部账号</ZButton>
      </div>
      <CyclePool
        :partial="partial"
        v-else
        :accounts="accounts"
        :loading="loading"
        :error="props.error"
        :end="end"
      />
    </template>
    <template v-if="reporting">
      <p v-if="props.error || error" class="warn">
        {{ props.error || error }}
        <ZButton variant="link" @click="reload++" v-if="!props.error">重试核算</ZButton>
      </p>
      <p v-else-if="busy || loading" aria-live="polite">正在对齐额度观测与用量…</p>
      <ZEmpty v-else-if="!ids.length" title="当前筛选没有账号" />
      <template v-else-if="report && data">
        <div class="line">
          <div class="controls">
            <span>{{ accountsCount }} / {{ ids.length }} 个账号纳入</span>
            <ZTag>{{ report.version === null ? '目录价预览' : '价格版本 ' + report.version }}</ZTag>
            <ZTag v-if="report.estimatedBefore" type="warning">含首版价格回算</ZTag>
            <ZTag v-if="data.all.fallback" type="warning"
              >收入含 {{ data.all.fallback }} 条 CPR 估算</ZTag
            >
            <ZTag v-if="unpriced" type="warning">{{ num(unpriced) }} 条未按 Token 计价</ZTag>
          </div>
          <div class="controls">
            <InfoDialog title="计价详情">
              <p>
                {{ time(report.start) }} – {{ time(report.end) }} · 仅统计有付费套餐的 OAuth
                账号，包含停用账号。
              </p>
              <p>
                API 等价值按已保存的模型单价和 Token 重算。未保存价格时，使用 CPR 目录预览。CPR
                记录金额单独汇总已知美元记录，可能包含其他费用或倍率。
              </p>
              <p v-if="report.estimatedBefore">
                早于 {{ time(report.estimatedBefore) }} 的时段按首版价格、收费 Key
                和成员回算。切换「仅历史价」可关闭回算。
              </p>
              <p v-if="estimate">
                收费 Key 无法按 Token 计价时，用 CPR 已知美元金额乘收费单价估算收入。该金额不加入
                API 等价值和资源效率。
              </p>
              <p v-if="data.all.fallback">
                替代计价 {{ data.all.fallback }} 条，合计 {{ amount(data.all.substitute) }}。
              </p>
              <div class="line" v-for="(n, reason) in report.reasons" :key="reason">
                <span>{{ reasonLabels[reason] || reason }}</span
                ><b>{{ num(n) }} 条</b>
              </div>
              <p v-if="!clientKey && data.cost === null">
                期间成本需价格和成员覆盖完整时段。新增订阅账号后请重新保存价格。
              </p>
              <p>
                长输入 {{ num(data.all.long) }} 条 · 去加价
                {{ money(data.all.base, data.all.priced) }} · 差额
                {{ money(reference - data.all.base, data.all.priced) }}
              </p>
              <p>
                收费 Key 等价值
                {{ report.version !== null ? money(charged, data.all.priced) : '—' }} · 每 $1 成本
                {{
                  data.cost !== null && data.complete && reference
                    ? amount(data.cost / reference, '¥', 4)
                    : '—'
                }}
              </p>
              <p v-if="data.cost !== null && data.complete && charged">
                保本单价 {{ amount(data.cost / charged, '¥', 4) }} / $1
              </p>
            </InfoDialog>
            <ZButton v-if="!clientKey && data.cost === null" @click="page = '成本设置'"
              >查看成本设置</ZButton
            >
          </div>
        </div>
        <p v-if="report.partial || partial || report.missingProfiles" class="warn">
          扫描、筛选或账号资料不完整。只显示已读部分，不推算整池毛利。资料缺失
          {{ report.missingProfiles }} 个。
        </p>
        <div class="line" v-if="clientKey">
          <small
            >单个 Key 仅统计自身用量与收入。查看整池成本、Key 分摊和额度效率需使用全部 Key。</small
          >
          <ZButton @click="emit('reset')">切换到全部账号</ZButton>
        </div>
        <ZEmpty
          v-if="!accountsCount"
          title="范围内没有可核算的订阅"
          description="API Key 上游、免费套餐和资料缺失的账号不计入订阅池。"
        />
        <template v-else>
          <Efficiency
            v-if="page === '资源效率' && !clientKey && !partial"
            :report="report"
            @show="(ids, title) => emit('show', ids, title)"
          />
          <template v-if="page === '订阅经济性'">
            <ZCard title="订阅收支">
              <div class="money-grid finance-grid">
                <div>
                  <span>CPR 记录金额</span
                  ><strong>{{ money(data.all.hosted, data.all.known) }}</strong
                  ><small>{{ num(data.all.known) }} / {{ num(data.all.count) }} 条 USD</small>
                </div>
                <div>
                  <span>API 等价值</span><strong>{{ money(reference, data.all.priced) }}</strong
                  ><small>已计价 {{ num(data.all.priced) }} / {{ num(data.all.count) }} 条</small>
                </div>
                <div v-if="!clientKey">
                  <span>期间成本</span><strong>{{ currency(data.cost) }}</strong
                  ><small v-if="data.cost === null">{{
                    report.version === null ? '待设置采购价' : '成本记录不全'
                  }}</small>
                </div>
                <div>
                  <span>{{
                    !data.revenueReady && data.all.revenue > 0 ? '已知收入' : '预计收入'
                  }}</span
                  ><strong>{{
                    currency(
                      !partial && (data.revenueReady || data.all.revenue > 0)
                        ? data.all.revenue
                        : null,
                    )
                  }}</strong>
                </div>
                <div v-if="!clientKey">
                  <span>预计毛利</span
                  ><strong :class="{ warn: profit !== null && profit < 0 }">{{
                    currency(profit)
                  }}</strong>
                  <small v-if="profit !== null && data.all.revenue"
                    >毛利率 {{ num((profit / data.all.revenue) * 100) }}%</small
                  >
                </div>
              </div>
            </ZCard>
            <ZCard title="收支明细">
              <template #actions
                ><ZSegmented
                  aria-label="收支维度"
                  v-model="dimension"
                  size="small"
                  :options="['账号', '业务 Key', '模型'].map((value) => ({ value, label: value }))"
              /></template>
              <div class="stack">
                <small v-if="dimension === '业务 Key'"
                  >按同一账号去加价后的等价值分摊成本，含自用。没有可分配用量的成本
                  {{ currency(data.idle) }} 留在池内。</small
                >
                <small v-if="dimension === '模型'">Token 按可见字段累计，含未计价记录。</small>
                <Paged
                  :items="lines"
                  :key="dimension"
                  :label="dimension + '收支'"
                  v-slot="{ rows }"
                >
                  <ZTable
                    :data="rows"
                    :columns="
                      compact
                        ? [{ key: 'name', label: dimension, kind: 'custom', minWidth: 185 }]
                        : [
                            { key: 'name', label: dimension, kind: 'custom', minWidth: 180 },
                            { key: 'count', label: '计价 / 用量', align: 'right', minWidth: 114 },
                            {
                              key: 'reference',
                              label: 'API 等价值',
                              kind: 'numeric',
                              minWidth: 124,
                            },
                            { key: 'hosted', label: 'CPR 金额', kind: 'numeric' },
                            { key: 'revenue', label: '预计收入', kind: 'numeric' },
                            ...(visibleCost
                              ? [
                                  { key: 'cost', label: '期间成本', kind: 'numeric' as const },
                                  { key: 'net', label: '毛利', kind: 'numeric' as const },
                                ]
                              : []),
                          ]
                    "
                  >
                    <template #name="{ row }">
                      <ZButton
                        v-if="dimension === '账号'"
                        class="account-link"
                        variant="link"
                        type="primary"
                        :title="row.name"
                        @click="emit('show', [row.id], '订阅账号详情')"
                        ><span class="ellipsis">{{ row.name }}</span></ZButton
                      >
                      <span v-else :title="row.name">{{ row.name }}</span>
                      <small v-if="compact && dimension === '账号'"
                        >{{ planName(report.plans[row.id]) }} · #{{ row.id.slice(-6) }}</small
                      >
                      <small v-if="dimension === '模型'"
                        >输入 {{ num(row.stats.input) }} · 缓存 {{ num(row.stats.cached) }} · 输出
                        {{ num(row.stats.output) }}</small
                      >
                      <template v-if="compact">
                        <small
                          >计价 {{ row.stats.priced }} / {{ row.stats.count }} · CPR
                          {{ money(row.stats.hosted, row.stats.known) }} · 等值
                          {{ money(row.stats.reference, row.stats.priced) }}</small
                        >
                        <small
                          >收入 {{ currency(row.income) }}
                          <template v-if="visibleCost">
                            · 成本 {{ currency(row.cost) }} · 毛利
                            {{
                              currency(
                                row.cost !== null && row.income !== null
                                  ? row.income - row.cost
                                  : null,
                              )
                            }}</template
                          ></small
                        >
                      </template>
                    </template>
                    <template #count="{ row }"
                      >{{ row.stats.priced }} / {{ row.stats.count }}</template
                    >
                    <template #reference="{ row }"
                      ><span :title="'去加价 ' + money(row.stats.base, row.stats.priced)">{{
                        money(row.stats.reference, row.stats.priced)
                      }}</span></template
                    >
                    <template #hosted="{ row }">{{
                      money(row.stats.hosted, row.stats.known)
                    }}</template>
                    <template #revenue="{ row }">{{ currency(row.income) }}</template>
                    <template #cost="{ row }">{{ currency(row.cost) }}</template>
                    <template #net="{ row }">{{
                      currency(
                        row.cost !== null && row.income !== null ? row.income - row.cost : null,
                      )
                    }}</template>
                  </ZTable>
                </Paged>
              </div>
            </ZCard>
          </template>
        </template>
      </template>
    </template>
  </div>
</template>
