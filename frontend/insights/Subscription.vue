<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ZCard, ZButton, ZSelect, ZSegmented, ZTable, ZEmpty, ZTag } from '@codex-proxy/ui'
import { post } from './data'
import { amount, economics, type Report } from './economics'
import { num, time, planName, type Account } from './metrics'
import { useCompactTable } from './layout'
import Paged from './Paged.vue'
import Efficiency from './Efficiency.vue'
import Lifespan from './Lifespan.vue'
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
const windowType = ref('week')
const report = ref<Report>()
const busy = ref(false),
  error = ref(''),
  reload = ref(0)
const ids = computed(() => props.accounts.map((a) => a.row.id).sort())
const query = computed(() =>
  JSON.stringify({
    ids: ids.value,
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
    .sort((a, b) => b.stats.reference - a.stats.reference)
    .map((row) => ({
      ...row,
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
    apiUSD: d.all.priced ? d.all.reference : null,
    normalizedUSD: d.all.priced ? d.all.base : null,
    costCNY: d.cost,
    revenueCNY: r.version !== null && d.complete && !props.partial ? d.all.revenue : null,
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
  <div class="stack">
    <div class="line">
      <ZSegmented size="small" v-model="page" aria-label="订阅视图" :options="views" />
      <div class="controls" v-if="reporting">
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
      <Lifespan v-else :accounts="accounts" :loading="loading" :error="props.error" :end="end" />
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
          <small
            >{{ time(report.start) }} – {{ time(report.end) }} · {{ accountsCount }} /
            {{ ids.length }} 个账号纳入 · 仅计有套餐的 OAuth 订阅，含停用账号</small
          >
          <ZTag size="small" :type="report.version === null ? 'warning' : 'success'">{{
            report.version === null ? '目录价预览' : '价格版本 ' + report.version
          }}</ZTag>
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
          <div
            class="line"
            v-if="
              report.version === null ||
              unpriced ||
              (!clientKey && data.accounts.some((a) => a.cost === null))
            "
          >
            <small class="warn" v-if="report.version === null"
              >尚未保存成本。当前按 CPR 目录价预览，不计算收入与利润。<template v-if="unpriced"
                >有 {{ unpriced }} 条缺价或 Token 不完整。</template
              ></small
            >
            <small class="warn" v-else
              ><template v-if="unpriced"
                >{{ unpriced }} 条用量缺少价格或完整 Token，等价值仅计已知部分。</template
              >价格或成员历史未覆盖整个时段时，对应成本与毛利留空。</small
            >
            <ZButton size="small" @click="page = '成本设置'">查看成本设置</ZButton>
          </div>
          <Efficiency
            v-if="page === '资源效率' && !clientKey && !partial"
            :report="report"
            @show="(ids, title) => emit('show', ids, title)"
          />
          <template v-if="page === '订阅经济性'">
            <ZCard
              title="订阅收支"
              :description="
                '已计价 ' +
                data.all.priced +
                ' / ' +
                data.all.count +
                ' 条 · 长输入 ' +
                data.all.long +
                ' 条'
              "
            >
              <div class="stack">
                <div class="money-grid">
                  <div>
                    <small>API 等价值</small><strong>{{ money(reference, data.all.priced) }}</strong
                    ><small>去长上下文加价 {{ money(data.all.base, data.all.priced) }}</small>
                  </div>
                  <div>
                    <small>期间成本</small><strong>{{ currency(data.cost) }}</strong
                    ><small
                      >每 $1 成本
                      {{
                        data.cost !== null && data.complete && reference
                          ? amount(data.cost / reference, '¥', 4)
                          : '—'
                      }}</small
                    >
                  </div>
                  <div>
                    <small>预计收入</small
                    ><strong>{{
                      report.version !== null && data.complete && !partial
                        ? currency(data.all.revenue)
                        : '—'
                    }}</strong
                    ><small
                      >收费 Key 等价值 {{ report.version !== null ? amount(charged) : '—' }}</small
                    >
                  </div>
                  <div>
                    <small>扣除范围内成本后</small
                    ><strong :class="{ warn: profit !== null && profit < 0 }">{{
                      currency(profit)
                    }}</strong
                    ><small
                      >毛利率
                      {{
                        profit !== null && data.all.revenue
                          ? num((profit / data.all.revenue) * 100) + '%'
                          : '—'
                      }}</small
                    >
                  </div>
                </div>
                <div class="line">
                  <small
                    >长上下文差额 {{ money(reference - data.all.base, data.all.priced) }} · CPR 记录
                    {{ data.all.known ? amount(data.all.hosted) : '—' }}（{{ data.all.known }} 条
                    USD）</small
                  >
                  <ZTag v-if="data.cost !== null && data.complete && charged" type="info"
                    >保本单价 {{ amount(data.cost / charged, '¥', 4) }} / $1</ZTag
                  >
                </div>
                <small
                  >按 CPR 内置与同步目录的 Token 单价估算，优先采用已保存的分析价格。不含工具费和
                  CPR 人工倍率。实际账单以 CPR 为准。</small
                >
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
                <small v-if="dimension === '模型'"
                  >每个模型仅统计已计价的 Token
                  与等价值。没有可靠的独立额度读数时，不按调用比例分割额度。</small
                >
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
                            { key: 'base', label: '去加价', kind: 'numeric' },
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
                      <small v-if="dimension === '账号'"
                        >{{ planName(report.plans[row.id]) }} · #{{ row.id.slice(-6) }}</small
                      >
                      <small v-if="dimension === '模型'"
                        >输入 {{ num(row.stats.input) }} · 缓存 {{ num(row.stats.cached) }} · 输出
                        {{ num(row.stats.output) }}</small
                      >
                      <template v-if="compact">
                        <small
                          >计价 {{ row.stats.priced }} / {{ row.stats.count }} · 等值
                          {{ money(row.stats.reference, row.stats.priced) }} · 去加价
                          {{ money(row.stats.base, row.stats.priced) }}</small
                        >
                        <small
                          >预计收入
                          {{
                            report.version !== null &&
                            !report.partial &&
                            row.stats.priced === row.stats.count
                              ? currency(row.stats.revenue)
                              : '—'
                          }}
                          <template v-if="visibleCost"
                            >· 成本 {{ currency(row.cost) }} · 毛利
                            {{
                              currency(
                                row.cost !== null && row.stats.priced === row.stats.count
                                  ? row.stats.revenue - row.cost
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
                    <template #reference="{ row }">{{
                      money(row.stats.reference, row.stats.priced)
                    }}</template>
                    <template #base="{ row }">{{
                      money(row.stats.base, row.stats.priced)
                    }}</template>
                    <template #revenue="{ row }">{{
                      report.version !== null &&
                      !report.partial &&
                      row.stats.priced === row.stats.count
                        ? currency(row.stats.revenue)
                        : '—'
                    }}</template>
                    <template #cost="{ row }">{{ currency(row.cost) }}</template>
                    <template #net="{ row }">{{
                      currency(
                        row.cost !== null && row.stats.priced === row.stats.count
                          ? row.stats.revenue - row.cost
                          : null,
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
