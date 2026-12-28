<script setup lang="ts">
import { dateText } from './lifespan'
import { computed, ref, watch } from 'vue'
import { ZCard, ZButton, ZSelect, ZSegmented, ZTable, ZEmpty, ZTag } from '@codex-proxy/ui'
import { ScopeError } from './data'
import { costs, recomputation, purchaseRevision } from './reports'
import { reasonLabels, amount, economics, factor, pct, type Report } from './economics'
import { num, time, type Account } from './metrics'
import { useCompactTable } from './layout'
import Paged from './Paged.vue'
import Efficiency from './Efficiency.vue'
import CyclePool from './CyclePool.vue'
import InfoDialog from './InfoDialog.vue'

const props = defineProps<{
  narrowed?: boolean
  efficiencyOnly?: boolean
  initialPeriod?: 1 | 7 | '5h'
  syncNumber: number
  scope: string
  accounts: Account[]
  initial: string
  clientKey: string
  keys: { id: string; name: string }[]
  end: number
  loading: boolean
  error: string
  partial: boolean
}>()
const emit = defineEmits<{
  show: [ids: string[], title: string]
  reset: []
  settings: []
  scopeKey: [id: string]
}>()
const compact = useCompactTable()
const page = ref(
  props.efficiencyOnly ? '额度效率' : props.initial === '账号交付' ? '账号交付' : '成本与收支',
)
const dimension = ref('业务 Key')
const days = ref<number | '5h'>(props.initialPeriod ?? 1)
const period = computed(() => (page.value === '额度效率' && days.value === '5h' ? 1 : days.value))
const mode = ref('自动估算')
const estimate = computed(() => mode.value !== '仅历史价')
const windowType = ref('week')
const report = ref<Report>()
const busy = ref(false),
  error = ref(''),
  reload = ref(0)
const ids = computed(() => props.accounts.map((a) => a.row.id).sort())
const query = computed(() =>
  JSON.stringify({
    scope: props.scope,
    ids: ids.value,
    estimate: estimate.value,
    current: mode.value === '按现设置',
    clientKeyId: props.clientKey || null,
    days: period.value,
    window: page.value === '额度效率' ? windowType.value : 'summary',
  }),
)
const reporting = computed(() => page.value !== '账号交付')
watch(
  [
    query,
    () => props.end,
    () => props.loading,
    () => props.error,
    reporting,
    reload,
    recomputation,
    purchaseRevision,
  ],
  async (values, previous, cleanup) => {
    let cancelled = false
    cleanup(() => (cancelled = true))
    if (values[0] !== previous?.[0] || !props.end || props.error || !reporting.value)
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
      const result = await costs(
        ids.value,
        props.clientKey,
        props.end,
        period.value,
        estimate.value,
        page.value === '额度效率' ? windowType.value : 'summary',
        false,
        mode.value === '按现设置',
      )
      if (!Array.isArray(result.groups) || !Array.isArray(result.samples)) throw Error()
      if (!cancelled) report.value = result
    } catch (e) {
      if (!cancelled && e instanceof ScopeError) report.value = undefined
      if (!cancelled)
        error.value =
          mode.value === '按现设置'
            ? '请先保存成本设置，或切换到自动估算。'
            : '核算读取失败，请重新读取或缩小范围。'
    } finally {
      if (!cancelled) busy.value = false
    }
  },
  { immediate: true },
)
const data = computed(() =>
  report.value ? economics(report.value, !!props.clientKey || props.partial) : undefined,
)
const lines = computed(() => {
  const d = data.value
  if (!d) return []
  const rows = dimension.value === '业务 Key' ? d.keys : d.models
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
        dimension.value === '业务 Key'
          ? (props.keys.find((k) => k.id === row.id)?.name || '历史 Key') + ' · ' + row.id.slice(-6)
          : row.id || '缺少模型',
    }))
})
const currency = (n: number | null) => amount(n, '¥')

const visibleCost = computed(() => !props.clientKey)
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
    partial:
      r.partial ||
      props.partial ||
      !!r.missingProfiles ||
      !!r.retiredGap ||
      !!r.retiredUsageGap ||
      !!r.retiredRevenueGap,
    singleKey: !!props.clientKey,
    priced: d.all.priced,
    count: d.all.count,
    estimate: estimate.value,
    current: mode.value === '按现设置',
    estimatedBefore: r.estimatedBefore ?? null,
    cprUSD: d.all.known ? d.all.hosted : null,
    cprRecords: d.all.known,
    visibleHistory: !!r.visibleHistory,
    unresolvedRecords: unpriced.value - d.all.resolved,
    substitutedRecords: d.all.fallback,
    reasons: r.reasons,
    apiUSD: d.all.priced ? d.all.reference : null,
    normalizedUSD: d.all.priced ? d.all.base : null,
    costCNY: d.cost,
    knownCostCNY: d.knownCost,
    revenueCNY: d.revenueReady && !props.partial ? d.all.revenue : null,
    netCNY: d.net,
    estimatedNetCNY: d.estimatedNet,
    ownUSD: d.own,
    personalRate: d.rate,
    pricedOnly: d.pricedOnly,
    sharedPercent: d.shared,
    ...(d.estimatedRate
      ? {
          visibleMetrics: {
            ownUSD: d.visible.own,
            sharedPercent: d.visible.shared,
            poolRate: d.visible.grossRate,
            personalRate: d.visible.rate,
            recoveryPercent: d.visible.recovery,
          },
        }
      : {}),
    profitCNY: d.profit,
    ...(page.value === '额度效率' && !props.clientKey
      ? {
          window: r.window,
          coverage: r.coverage,
          matchedIntervals: r.samples.reduce((n, s) => n + s.stats.intervals, 0),
        }
      : {}),
  }
}
defineExpose({ summary })
const views = [
  { value: '成本与收支', label: '成本与额度' },
  { value: '账号交付', label: '账号交付与采购台账' },
]
</script>
<template>
  <div class="stack subscription">
    <div class="line">
      <div class="controls">
        <ZSegmented
          v-if="!efficiencyOnly"
          size="small"
          v-model="page"
          aria-label="订阅视图"
          :options="views"
        />
      </div>
      <div class="controls" v-if="reporting">
        <ZSegmented
          size="small"
          v-model="mode"
          aria-label="估算方式"
          :options="[
            { label: '自动估算', value: '自动估算' },
            { label: '仅历史价', value: '仅历史价' },
            { label: '按现设置', value: '按现设置' },
          ]"
        />
        <ZSelect
          size="small"
          class="filter"
          v-if="page === '额度效率'"
          aria-label="额度窗口"
          v-model="windowType"
          :options="[
            { value: 'week', label: '周额度' },
            { value: 'short', label: '5H 额度' },
          ]"
        />
        <ZSelect
          size="small"
          class="filter"
          aria-label="核算时段"
          :model-value="String(period)"
          @update:model-value="days = $event === '5h' ? '5h' : Number($event)"
          :options="[
            ...(page === '额度效率' ? [] : [{ value: '5h', label: '近 5 小时' }]),
            { value: '1', label: '近 24 小时' },
            { value: '7', label: '近 7 天' },
          ]"
        />
      </div>
    </div>
    <template v-if="page === '账号交付'">
      <div v-if="clientKey" class="line">
        <small>账号周期以整个账号为单位，需使用全部 Key。</small
        ><ZButton @click="emit('reset')">切换到全部账号</ZButton>
      </div>
      <div v-else-if="narrowed || partial" class="line">
        <small>到期核对、补号和历史账目需要完整账号名单。</small
        ><ZButton @click="emit('reset')">清除筛选</ZButton>
      </div>
      <CyclePool
        :full="!narrowed && !partial"
        :sync-number="syncNumber"
        :partial="partial"
        v-if="!clientKey"
        :accounts="accounts"
        :loading="loading"
        :error="props.error"
        :end="end"
      />
    </template>
    <template v-if="reporting">
      <p v-if="props.error || error" class="warn">
        <span v-if="report">显示 {{ time(report.end) }} 的统计。</span>
        {{ props.error || error }}
        <ZButton variant="link" @click="reload++" v-if="!props.error">重试核算</ZButton>
      </p>
      <p v-if="(busy || loading) && !report && !props.error" aria-live="polite">
        正在对齐额度观测与用量…
      </p>
      <ZEmpty v-else-if="!ids.length" title="当前筛选没有账号" />
      <template v-else-if="report && data">
        <div class="line">
          <div class="controls">
            <span :title="'当前范围 ' + ids.length + ' 个，付费套餐 ' + accountsCount + ' 个'"
              >付费 {{ accountsCount }}</span
            >
            <small v-if="report.freeCount">Free {{ report.freeCount }} · 已排除</small>
            <small v-if="ids.length > accountsCount + (report.freeCount ?? 0)"
              >其他 {{ ids.length - accountsCount - (report.freeCount ?? 0) }}</small
            >
            <small v-if="report.retiredCount"
              >历史 {{ report.retiredCount }} · {{ currency(report.retiredCost ?? 0) }}</small
            >
            <ZTag>{{ report.version === null ? '目录价预览' : '价格版本 ' + report.version }}</ZTag>
            <ZTag v-if="report.visibleHistory">按可见记录估算</ZTag>
            <ZTag v-if="report.current" type="warning">按最新设置模拟全时段</ZTag>
            <ZTag v-if="data.pricedOnly" type="warning">倍率与占比仅按已计价用量</ZTag>
            <ZTag v-if="report.estimatedBefore" type="warning">含首版价格回算</ZTag>
            <ZTag v-if="data.all.fallback" type="warning"
              >补贴含 {{ data.all.fallback }} 条 CPR 估算</ZTag
            >
            <ZTag v-if="unpriced" type="warning">{{ num(unpriced) }} 条未按 Token 计价</ZTag>
          </div>
          <div class="controls">
            <InfoDialog title="计价详情">
              <p v-if="report.inferred || report.registered">
                在册付费账号 · 实付 {{ report.registered ?? 0 }} · 设置价 {{ report.inferred ?? 0 }}
              </p>
              <p v-if="report.retiredCount">
                历史账号 {{ report.retiredCount }} 个，含设置价估算
                {{ report.historicalInferred ?? 0 }} 个。历史补贴仅计所选时段内可核对的付费期用量。
              </p>
              <p v-if="(report.commonCost ?? 0) > 0.000001">
                公共开销 {{ currency(report.commonCost ?? 0) }}，已计入全池。
              </p>
              <p v-if="report.retiredUsageGap">历史用量覆盖不全，交付指标仅含可见记录。</p>
              <p v-if="!clientKey && mode === '自动估算'">
                自动估算优先采用账号实付。按约定期限摊销，超期不再摊首购，提前结束当天结清。未填期限按
                30
                天估算，退款在到账日冲减。未登记账号按成本设置分摊。历史价与按现设置只使用保存的价格版本。
              </p>
              <p>
                个人净支出 = 期间成本 − 共享补贴。自用倍率 = 净支出 ÷ 自用 API
                等价值。自用包含未选为共享 Key 的全部用量。倍率按每美元等价值的人民币成本显示。
              </p>
              <p>
                共享占比按 API 等价值估计，无法直接推算每个 Key
                的额度消耗。补贴按设置估算，未核实实际收款。
              </p>
              <p>
                {{ time(report.start) }} – {{ time(report.end) }} · 仅统计有付费套餐的 OAuth
                账号，包含停用账号。
              </p>
              <p>
                API 等价值按已保存的模型单价和 Token 重算。未保存价格时，使用 CPR 目录预览。CPR
                记录金额单独汇总已知美元记录，可能包含其他费用或倍率。
              </p>
              <p>
                「按现设置」使用最近一次保存的采购价、模型价格、共享 Key
                与单价模拟整个时段。适合比较更改共享范围的影响，不会修改历史。
              </p>
              <p v-if="data.pricedOnly">
                倍率和共享占比按可见的已计价用量计算。历史补贴不全时只扣已知补贴，估算倍率可能偏高。可见请求的补贴仍未定价时，不计算自用倍率。
              </p>
              <p v-if="report.estimatedBefore">
                早于 {{ time(report.estimatedBefore) }} 的时段按首版价格、共享 Key
                和成员回算。切换「仅历史价」可关闭回算。
              </p>
              <p v-if="estimate">
                共享 Key 无法按 Token 计价时，用 CPR 已知美元金额乘补贴单价估算补贴。该金额不加入
                API 等价值和额度效率。
              </p>
              <div v-if="unpriced" class="stack">
                <b>未按 Token 计价 · {{ num(unpriced) }} 条</b>
                <div class="line">
                  <span>在册 / 历史</span
                  ><b
                    >{{
                      num(unpriced - ((report.past?.count ?? 0) - (report.past?.priced ?? 0)))
                    }}
                    / {{ num((report.past?.count ?? 0) - (report.past?.priced ?? 0)) }}</b
                  >
                </div>
                <div class="line">
                  <span>无需补贴 / CPR 补算 / 待核对</span
                  ><b
                    >{{ num(data.all.resolved - data.all.fallback) }} /
                    {{ num(data.all.fallback) }} / {{ num(unpriced - data.all.resolved) }}</b
                  >
                </div>
              </div>
              <p v-if="data.all.fallback">
                替代计价 {{ data.all.fallback }} 条，合计 {{ amount(data.all.substitute) }}。
              </p>
              <div class="line" v-for="(n, reason) in report.reasons" :key="reason">
                <span>{{ reasonLabels[reason] || reason }}</span
                ><b>{{ num(n) }} 条</b>
              </div>
              <p v-if="!clientKey && data.cost === null">
                自动估算按登记金额或设置价计算一次采购。缺少起算日、价格或存在周期外请求时，保留已知小计。
              </p>
              <p>
                长输入 {{ num(data.all.long) }} 条 · 去加价
                {{ money(data.all.base, data.all.priced) }} · 差额
                {{ money(reference - data.all.base, data.all.priced) }}
              </p>
              <p>
                共享 Key 等价值
                {{ report.version !== null ? money(charged, data.all.priced) : '—' }} · 每 $1 成本
                {{
                  data.cost !== null && data.complete && reference
                    ? amount(data.cost / reference, '¥', 4)
                    : '—'
                }}
              </p>
              <p v-if="data.cost !== null && data.complete && charged">
                抵扣全部成本所需单价 {{ amount(data.cost / charged, '¥', 4) }} / $1
              </p>
            </InfoDialog>
            <ZButton v-if="!clientKey && data.cost === null" @click="emit('settings')"
              >查看成本设置</ZButton
            >
          </div>
        </div>
        <p v-if="report.partial || partial || report.missingProfiles" class="warn">
          扫描、筛选或账号资料不完整。只显示已读部分，不推算个人净支出。资料缺失
          {{ report.missingProfiles }} 个。
        </p>
        <div class="line" v-if="clientKey">
          <small
            >单个 Key 仅统计自身用量与补贴。查看整池成本、Key 分摊和额度效率需使用全部 Key。</small
          >
          <ZButton @click="emit('reset')">切换到全部账号</ZButton>
        </div>
        <details
          v-if="!efficiencyOnly && report.gaps?.length"
          class="audit"
          :class="{ informational: !report.retiredGap }"
        >
          <summary>
            {{ report.retiredGap ? '历史采购资料不足' : '历史补贴仅计可见记录' }} ·
            {{ report.gaps.length }} 个账号
          </summary>
          <div v-for="(g, i) in report.gaps" :key="i" class="controls">
            <b>尾号 {{ g.suffix }}</b>
            <span v-if="g.linked" class="linked">已关联补号</span>
            <span v-if="g.missing">缺采购价或起算日</span>
            <span v-else>期间成本 {{ currency(g.cost) }}</span>
            <small v-if="g.shared">用量记录不全 · {{ time(g.from) }} – {{ time(g.to) }}</small>
          </div>
          <small v-if="report.retiredRevenueGap"
            >仅扣除可核实的共享补贴，缺失记录可能使净支出估算偏高。</small
          >
          <ZButton v-if="report.retiredGap" variant="link" @click="page = '账号交付'"
            >核对采购资料</ZButton
          >
        </details>
        <ZEmpty
          v-if="!accountsCount && !report.retiredCount"
          title="范围内没有可核算的订阅"
          description="API Key 上游、免费套餐和资料缺失的账号不计入订阅池。"
        />
        <template v-else>
          <Efficiency
            v-if="page === '额度效率' && !clientKey && !partial"
            :report="report"
            @show="(ids, title) => emit('show', ids, title)"
          />
          <template v-if="page === '成本与收支'">
            <ZCard title="个人使用成本">
              <template #actions>
                <div class="controls">
                  <ZButton variant="link" @click="emit('settings')">成本设置</ZButton>
                </div>
              </template>
              <div class="stack">
                <details
                  v-if="
                    !clientKey &&
                    !partial &&
                    !report.partial &&
                    !report.missingProfiles &&
                    report.version !== null &&
                    data.cost === null
                  "
                >
                  <summary>检查成本缺口</summary>
                  <p>请核对账号的起止日期、可见成功请求和价格。历史账号的缺口见上方。</p>
                  <div v-for="a in data.accounts.filter((a) => a.cost === null)" :key="a.id">
                    {{ accounts.find((item) => item.row.id === a.id)?.row.name || a.id }} · 已覆盖
                    {{ num((report.participation?.[a.id]?.[1] ?? 0) / 3600000) }} 小时
                  </div>
                </details>
                <div class="money-grid finance-grid">
                  <div v-if="!clientKey">
                    <span>{{
                      report.visibleHistory || data.estimatedNet !== null
                        ? '估算净支出'
                        : '个人净支出'
                    }}</span
                    ><strong>{{ currency(data.net ?? data.estimatedNet) }}</strong
                    ><small v-if="data.visible.rate !== null"
                      >自用倍率 {{ data.estimatedRate ? '≈' : ''
                      }}{{ factor(data.visible.rate) }}</small
                    >
                    <small v-else-if="data.visible.own === 0">无已计价自用量</small>
                    <small v-else-if="data.visible.net === null">净额未确定</small>
                    <small v-else>缺少自用计价</small>
                  </div>
                  <div v-if="!clientKey">
                    <span>{{
                      data.cost === null && data.knownCost !== null
                        ? '已知期间成本'
                        : '期间成本（估算）'
                    }}</span
                    ><strong>{{ currency(data.cost ?? data.knownCost) }}</strong
                    ><small>{{
                      data.cost === null
                        ? report.partial || partial || report.missingProfiles
                          ? '资料不完整'
                          : report.version === null
                            ? '待设置采购价'
                            : '成本记录不全 · ' +
                              (data.accounts.filter((a) => a.cost === null).length +
                                (report.gaps?.filter((g) => g.missing).length ?? 0)) +
                              ' 个账号'
                        : data.visible.grossRate === null
                          ? '无可用 API 等价值'
                          : '全池倍率 ' +
                            (data.pricedOnly ? '≈' : '') +
                            factor(data.visible.grossRate)
                    }}</small>
                  </div>
                  <div>
                    <span>{{
                      !data.revenueReady && (data.all.revenue > 0 || data.estimatedNet !== null)
                        ? '已知共享补贴'
                        : '共享补贴'
                    }}</span
                    ><strong>{{
                      currency(
                        !partial &&
                          (data.revenueReady || data.all.revenue > 0 || data.estimatedNet !== null)
                          ? data.all.revenue
                          : null,
                      )
                    }}</strong
                    ><small v-if="!clientKey && data.visible.recovery !== null"
                      >{{ data.knownCredit ? '已知抵扣' : '抵扣' }}
                      {{ pct(data.visible.recovery) }}</small
                    >
                    <small v-else-if="!clientKey">{{
                      data.cost == null
                        ? '期间成本未确定'
                        : data.cost <= 0
                          ? '成本非正，未折算'
                          : '补贴未确定'
                    }}</small>
                  </div>
                  <div>
                    <span>API 等价值</span><strong>{{ money(reference, data.all.priced) }}</strong
                    ><small>已计价 {{ num(data.all.priced) }} / {{ num(data.all.count) }} 条</small>
                  </div>
                  <div>
                    <span>CPR 记录金额</span
                    ><strong>{{ money(data.all.hosted, data.all.known) }}</strong
                    ><small>{{ num(data.all.known) }} / {{ num(data.all.count) }} 条 USD</small>
                  </div>
                </div>
                <small v-if="!clientKey && data.cost !== null && mode === '自动估算'"
                  >摊销与开销 {{ currency(data.cost - (report.adjustments ?? 0)) }} ·
                  卡费、结清与退款 {{ currency(report.adjustments ?? 0) }}</small
                >
                <details v-if="!partial && report.calendar?.length">
                  <summary>本地自然日收支 · 含截止日</summary>
                  <small
                    >截止日只计至报表时刻。滚动 7
                    天还包含首日的部分时段。历史补贴不全的日期只扣已知补贴，缺少成本依据时留空。</small
                  >
                  <div v-for="d in report.calendar" :key="d.day" class="line">
                    <b>{{ dateText(d.day) }}</b>
                    <small
                      >摊销 {{ currency(d.regular) }} · 调整 {{ currency(d.adjustment) }} · 固定
                      {{ currency(d.fixed) }} · 补贴 {{ currency(d.credit) }}</small
                    >
                    <b v-if="d.estimatedNet != null">估算净支出 {{ currency(d.estimatedNet) }}</b>
                    <b v-else>净支出 {{ currency(d.net) }}</b>
                  </div>
                </details>
                <div v-if="data.visible.net !== null" class="line cost-note">
                  <span v-if="period === 7"
                    >近 7 天日均净支出 {{ currency(data.visible.net / 7) }}</span
                  >
                  <span v-else-if="period === '5h'">仅计近 5 小时，不外推全天</span>
                  <span
                    >{{ currency(data.cost) }} 成本 − {{ currency(data.all.revenue) }}
                    {{ data.knownCredit ? '已知补贴' : '共享补贴' }} =
                    {{ currency(data.visible.net) }}
                    {{ data.knownCredit ? '估算净支出' : '净支出' }}</span
                  ><span v-if="data.visible.own !== null"
                    >自用等价值 {{ amount(data.visible.own) }}</span
                  >
                </div>
              </div>
            </ZCard>
            <ZCard v-if="!clientKey && data.visible.shared !== null" title="共享影响">
              <template #actions
                ><ZButton variant="link" @click="dimension = '业务 Key'"
                  >按 Key 查看</ZButton
                ></template
              >
              <div class="stack">
                <div>
                  <div
                    class="track split-track"
                    role="img"
                    :aria-label="
                      (data.pricedOnly ? '已计价共享占比 ' : '共享占比 ') + pct(data.visible.shared)
                    "
                  >
                    <i :style="{ width: 100 - data.visible.shared + '%' }" />
                  </div>
                  <div class="line">
                    <b>自用 {{ amount(data.visible.own) }} · {{ pct(100 - data.visible.shared) }}</b
                    ><span>共享 {{ amount(charged) }} · {{ pct(data.visible.shared) }}</span>
                  </div>
                </div>
                <p v-if="data.cost !== null && data.visible.own && data.visible.rate !== null">
                  假设自用量与采购不变，停止共享后自用倍率为
                  {{ data.pricedOnly ? '≈' : '' }}{{ factor(data.cost / data.visible.own) }}，当前
                  {{ data.estimatedRate ? '≈' : '' }}{{ factor(data.visible.rate) }}。
                </p>
                <p>
                  占比按{{ data.pricedOnly ? '可见已计价记录的' : '' }} API 等价值计算，周额度由各
                  Key 共用。
                </p>
              </div></ZCard
            >
            <ZCard v-if="!clientKey && data.cost !== null" title="采购效率">
              <template #actions
                ><InfoDialog title="单位成本怎么算">
                  <p>
                    同一笔期间采购成本（含闲置、准备金与固定开销），分别除以全池的非缓存读取输入、输出和
                    API 等价值。分母不同，结果不能相加。共享补贴只影响净支出。
                  </p>
                  <p>
                    输入按总输入扣除缓存读取，保留写入。每元采购价值以美元等值计，不是现金收入。计价或资料不全时不折算。
                  </p>
                </InfoDialog></template
              >
              <div class="purchase-units" v-if="data.complete">
                <div>
                  <small>每百万非缓存输入</small><b>{{ amount(data.units.input, '¥', 4) }}</b>
                </div>
                <div>
                  <small>每百万输出</small><b>{{ amount(data.units.output, '¥', 4) }}</b>
                </div>
                <div>
                  <small>每 $100 等价值</small><b>{{ amount(data.units.hundred, '¥', 3) }}</b>
                </div>
                <div>
                  <small>每 ¥1 采购价值</small><b>{{ amount(data.units.value) }}</b>
                </div>
              </div>
              <small v-else>计价或资料不完整，暂不折算单位成本。</small>
            </ZCard>
            <ZCard title="用量与成本">
              <template #actions
                ><ZSegmented
                  aria-label="收支维度"
                  v-model="dimension"
                  size="small"
                  :options="['业务 Key', '模型'].map((value) => ({ value, label: value }))"
              /></template>
              <div class="stack">
                <small v-if="dimension === '业务 Key'"
                  >按同一账号去加价后的等价值分摊成本，含自用。没有可分配用量的成本
                  {{ currency(data.idle) }} 留在池内。</small
                >
                <small v-if="dimension === '模型'"
                  >按各账号去长上下文加价后的 API 等价值分摊采购成本，未分摊
                  {{ currency(data.idle) }}。Token 含未计价记录。</small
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
                            { key: 'hosted', label: 'CPR 金额', kind: 'numeric' },
                            { key: 'revenue', label: '共享补贴', kind: 'numeric' },
                            ...(visibleCost
                              ? [
                                  {
                                    key: 'cost',
                                    label: '分摊成本',
                                    kind: 'numeric' as const,
                                  },
                                  { key: 'net', label: '净支出', kind: 'numeric' as const },
                                ]
                              : []),
                          ]
                    "
                  >
                    <template #name="{ row }">
                      <ZButton
                        v-if="
                          dimension === '业务 Key' &&
                          !clientKey &&
                          keys.some((k) => k.id === row.id)
                        "
                        variant="link"
                        :title="'只查看 ' + row.name"
                        @click="emit('scopeKey', row.id)"
                        >{{ row.name }}</ZButton
                      >
                      <span v-else :title="row.name">{{ row.name }}</span>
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
                          >补贴 {{ currency(row.income) }}
                          <template v-if="visibleCost">
                            · 成本 {{ currency(row.cost) }} · 净支出
                            {{
                              currency(
                                row.cost !== null && row.income !== null
                                  ? row.cost - row.income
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
                        row.cost !== null && row.income !== null ? row.cost - row.income : null,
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

<style scoped>
.purchase-units {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(180px, 100%), 1fr));
  gap: 14px;
}
.purchase-units div {
  display: grid;
  gap: 5px;
  font-variant-numeric: tabular-nums;
}
.purchase-units b {
  font-size: 19px;
  overflow-wrap: anywhere;
}
</style>

<style scoped>
.audit {
  padding: 8px 12px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--signal) 6%, var(--panel));
}
.audit summary {
  color: var(--signal);
  cursor: pointer;
  font-size: 13px;
}
.audit.informational {
  background: var(--tint);
}
.audit.informational summary {
  color: var(--muted);
}
.audit .linked {
  color: var(--teal);
}
.audit .controls {
  margin-top: 8px;
  gap: 14px;
  font-size: 13px;
}
</style>
