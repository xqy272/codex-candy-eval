<script setup lang="ts">
import { computed, ref, shallowRef, watch } from 'vue'
import { ZButton, ZCard, ZEmpty, ZSelect, ZSegmented, ZTag } from '@codex-proxy/ui'
import { readReport, recomputation } from './reports'
import { ScopeError } from './data'
import { amount, pct } from './economics'
import { num, planName, time, hour, type Account } from './metrics'
import {
  compareModels,
  dimensions,
  measured,
  type Dimension,
  type ResearchReport,
} from './research'
import InfoDialog from './InfoDialog.vue'
import Paged from './Paged.vue'

const props = defineProps<{
  accounts: Account[]
  end: number
  clientKey: string
  loading: boolean
  error: string
  partial: boolean
}>()
const emit = defineEmits<{ reset: [] }>()
const days = ref(14),
  windowType = ref<'short' | 'week'>('week')
const metric = ref<Dimension>('current')
const plan = ref(''),
  tier = ref(''),
  selected = ref('')
const busy = ref(false),
  warning = ref(''),
  retry = ref(0)
const report = shallowRef<ResearchReport>()
const ids = computed(() => props.accounts.map((a) => a.row.id).sort())
const scope = computed(() =>
  JSON.stringify([ids.value, props.clientKey, windowType.value, days.value]),
)
watch(
  [
    scope,
    () => props.end,
    () => props.loading,
    () => props.error,
    () => props.partial,
    retry,
    recomputation,
  ],
  async (_, old, cleanup) => {
    let stopped = false
    cleanup(() => {
      stopped = true
    })
    if (old?.[0] !== scope.value || props.error || props.partial) {
      report.value = undefined
      selected.value = ''
    }
    busy.value = false
    warning.value = ''
    if (
      props.loading ||
      props.error ||
      props.partial ||
      props.clientKey ||
      !props.end ||
      !ids.value.length
    )
      return
    if (ids.value.length > 1000) {
      warning.value = '请筛选至 1,000 个账号以内。'
      return
    }
    busy.value = true
    try {
      const data = await readReport<ResearchReport>(
        'research',
        { ids: ids.value, end: props.end, days: days.value, window: windowType.value },
        props.end,
        old?.[5] !== undefined && old[5] !== retry.value,
      )
      if (stopped) return
      if (data.partial) {
        warning.value = '用量或分组超出统计范围，无法完成对比。请缩短时段或减少账号。'
        return
      }
      if (
        data.window !== windowType.value ||
        data.days !== days.value ||
        data.end !== props.end ||
        !Array.isArray(data.rows) ||
        !Array.isArray(data.groups) ||
        !Array.isArray(data.cycles)
      )
        throw Error()
      report.value = data
      if (!data.groups.some((g) => g.plan === plan.value)) plan.value = ''
      if (!data.groups.some((g) => g.tier === tier.value)) tier.value = ''
    } catch (e) {
      if (stopped) return
      if (e instanceof ScopeError) {
        report.value = undefined
        selected.value = plan.value = tier.value = ''
        warning.value = '账号范围或权限已变化，请重新读取。'
      } else warning.value = '模型对比读取失败。'
    } finally {
      if (!stopped) busy.value = false
    }
  },
  { immediate: true },
)
const rows = computed(() => (report.value ? compareModels(report.value, metric.value) : []))
const filtered = computed(() =>
  rows.value.filter(
    (g) => (!plan.value || g.plan === plan.value) && (!tier.value || g.tier === tier.value),
  ),
)
const focus = computed(
  () => filtered.value.find((g) => g.key === selected.value) ?? filtered.value[0],
)
const valid = computed(() => rows.value.reduce((total, g) => total + g.stats.records, 0))
const period = 7 * 24 * hour
const dates = computed(() =>
  Array.from({ length: days.value / 7 }, (_, i) => {
    const t = (report.value?.start ?? 0) + i * period
    return {
      label: i === days.value / 7 - 1 ? '近 7 天' : time(t).split(' ')[0] + ' 起',
      hint: time(t) + ' – ' + time(t + period),
    }
  }),
)
const metrics = Object.entries(dimensions).map(([value, label]) => ({ value, label }))
const labels: Record<string, string> = {
  standard: '标准',
  fast: '快速',
  ultrafast: '极速',
  flex: 'Flex',
}
const tierName = (v: string) => (Object.hasOwn(labels, v) ? labels[v] : v)
function options(key: 'plan' | 'tier') {
  const names = Array.from(new Set(rows.value.map((g) => g[key]))).sort()
  return [
    { label: key === 'plan' ? '全部套餐' : '全部服务档', value: '' },
    ...names.map((v) => ({ label: key === 'plan' ? planName(v) : tierName(v), value: v })),
  ]
}
const monetary = computed(() => metric.value === 'current' || metric.value === 'historical')
const format = (v: number | null) => (v === null ? '—' : monetary.value ? amount(v) : num(v))
const movement = (v: number | null) => (v === null ? '—' : (v > 0 ? '+' : '') + pct(v))
const peak = computed(() =>
  Math.max(0, ...filtered.value.flatMap((r) => r.weeks.map((w) => w.value ?? 0))),
)
const breakdown = computed(() =>
  metrics.map((m) => ({
    ...m,
    amount: focus.value ? measured(focus.value.stats, m.value as Dimension) : null,
  })),
)
</script>

<template>
  <div class="stack research">
    <div class="line" v-if="clientKey">
      <span>模型额度由整个账号共享，需使用全部 Key。</span
      ><ZButton @click="emit('reset')">切换到全部账号</ZButton>
    </div>
    <p v-else-if="error || partial" class="warn">{{ error || '账号范围不完整，暂时无法对比。' }}</p>
    <template v-else>
      <ZCard title="模型容量对比" description="同套餐、同服务档分别统计。每点代表 1 个额度百分点。">
        <template #actions>
          <div class="controls">
            <InfoDialog title="样本与算法">
              <p>
                仅保留同账号、同套餐、同一重置周期的有效观测段。连续观测按结束时间归入 10
                分钟分组。含多个模型或服务档、模型缺失、Token 不完整或含图像的分组不拆分。
              </p>
              <p>
                按观测段结束时间归入滚动 7 天。累计至少 5 点才折算。每点 Token = 对应用量 ÷
                消耗点数，普通输入已扣除缓存读写。满窗等值 = 匹配 API 金额 ÷ 点数 × 100。
              </p>
              <p>
                基准价用同一份最新保存的价格重算所有周，未保存时采用当前目录。历史价按用量发生时的版本计算。任一记录缺价，对应金额留空，Token
                指标保留。
              </p>
              <p>
                相邻两周只比较两周各自至少 5
                点、所选指标可用的相同账号，合计后按点数加权。周期中位数取完整落入时段且已结束、有效段未混用且至少
                5 点的账号周期，逐周期折算后等权统计。
              </p>
              <p>
                样本可能受缓存、上下文和外部用量影响。这里的金额用于比较订阅容量，采购成本与补贴在「成本与收支」查看。
              </p>
            </InfoDialog>
            <ZSegmented
              size="small"
              aria-label="对比窗口"
              v-model="windowType"
              :options="[
                { value: 'week', label: '周额度' },
                { value: 'short', label: '5H 额度' },
              ]"
            />
            <ZSelect
              size="small"
              class="filter"
              aria-label="对比时段"
              v-model="days"
              :options="[7, 14, 28].map((value) => ({ value, label: '近 ' + value + ' 天' }))"
            />
          </div>
        </template>
        <div class="stack">
          <div v-if="warning" class="line">
            <span class="warn">{{ warning }} {{ report ? '仍显示上次结果。' : '' }}</span
            ><ZButton variant="link" @click="retry++">重试对比</ZButton>
          </div>
          <template v-if="report">
            <div class="line">
              <div class="controls">
                <ZSelect
                  size="small"
                  class="filter"
                  aria-label="容量指标"
                  v-model="metric"
                  :options="metrics"
                />
                <ZSelect
                  size="small"
                  class="filter"
                  aria-label="对比套餐"
                  v-model="plan"
                  :options="options('plan')"
                />
                <ZSelect
                  size="small"
                  class="filter"
                  aria-label="对比服务档"
                  v-model="tier"
                  :options="options('tier')"
                />
              </div>
              <small aria-live="polite"
                >{{ busy || loading ? '正在更新 · ' : '' }}{{ time(report.end) }} ·
                {{
                  report.version === null ? '当前目录价' : '基准价格版本 ' + report.version
                }}</small
              >
            </div>
            <div class="coverage">
              <div class="line">
                <b>独立归因 {{ num(valid) }} / {{ num(report.total) }} 条</b>
                <small
                  >全部套餐和档位 · 混合 {{ num(report.mixed) }} · 字段不足或图像
                  {{ num(report.invalid) }} · 未匹配
                  {{ num(report.total - valid - report.mixed - report.invalid) }}</small
                >
              </div>
              <div class="track" v-if="report.total">
                <i :style="{ width: (100 * valid) / report.total + '%' }" /><i
                  class="mixed"
                  :style="{ width: (100 * report.mixed) / report.total + '%' }"
                />
              </div>
              <small class="warn" v-if="report.missing || report.skipped"
                >账号资料缺失 {{ report.missing }} 个，额度历史不完整
                {{ report.skipped }} 个。仅统计已读样本。</small
              >
            </div>
            <template v-if="filtered.length">
              <div class="matrix" :style="{ '--weeks': dates.length }">
                <div class="grid heading">
                  <span>模型与样本</span>
                  <span v-for="d in dates" :key="d.hint" :title="d.hint">{{ d.label }}</span>
                  <span v-if="days > 7">全时段</span><span v-if="days > 7">同账号变化</span>
                </div>
                <Paged
                  :items="filtered"
                  label="模型容量"
                  :key="plan + tier"
                  v-slot="{ rows: batch }"
                >
                  <button
                    type="button"
                    v-for="g in batch"
                    :key="g.key"
                    class="grid model"
                    :aria-pressed="focus?.key === g.key"
                    @click="selected = g.key"
                  >
                    <span class="name"
                      ><b>{{ g.model }}</b
                      ><small
                        >{{ planName(g.plan) }} · {{ tierName(g.tier) }} ·
                        {{ num(g.stats.points) }} 点</small
                      ></span
                    >
                    <span
                      class="cell"
                      v-for="(w, i) in g.weeks"
                      :key="i"
                      :title="
                        dates[i].hint +
                        ' · ' +
                        num(w.stats.points) +
                        ' 点 · ' +
                        num(w.stats.records) +
                        ' 条'
                      "
                      :style="{
                        '--level': (peak && w.value ? 8 + (24 * w.value) / peak : 0) + '%',
                      }"
                    >
                      <small>{{ dates[i].label }}</small
                      >{{ format(w.value) }}
                    </span>
                    <b v-if="days > 7"><small>全时段</small>{{ format(g.amount) }}</b>
                    <span v-if="days > 7"><small>同账号变化</small>{{ movement(g.change) }}</span>
                  </button>
                </Paged>
              </div>
              <small
                >点击模型查看折算依据。颜色越深，所选指标越高。空值表示不足 5
                点、缺价或没有可比样本。</small
              >
            </template>
            <ZEmpty
              v-else
              title="当前范围没有可比较的模型"
              description="可更换套餐、服务档或延长对比时段。"
            />
          </template>
          <p v-else-if="loading || busy" aria-live="polite">正在匹配额度与模型用量…</p>
          <ZEmpty v-else-if="!warning" title="当前范围没有可比较的账号" />
        </div>
      </ZCard>
      <ZCard
        v-if="focus"
        :title="focus.model"
        :description="
          planName(focus.plan) +
          ' · ' +
          tierName(focus.tier) +
          ' · ' +
          (windowType === 'week' ? '周额度' : '5H 额度')
        "
      >
        <template #actions
          ><ZTag
            >{{ focus.accounts }} 个账号 · {{ num(focus.stats.points) }} 点 ·
            {{ num(focus.stats.blocks) }} 段</ZTag
          ></template
        >
        <div class="stack">
          <div class="detail">
            <div
              v-for="item in breakdown"
              :key="item.value"
              :class="{ chosen: metric === item.value }"
            >
              <small>{{ item.label }}</small>
              <strong>{{
                item.value === 'current' || item.value === 'historical'
                  ? amount(item.amount)
                  : item.amount === null
                    ? '—'
                    : num(item.amount)
              }}</strong>
            </div>
          </div>
          <small
            >独立归因 {{ num(focus.stats.records) }} / {{ num(focus.count) }} 条 · 其中基准价覆盖
            {{ num(focus.stats.priced) }} 条，历史价覆盖 {{ num(focus.stats.archived) }} 条。</small
          >
          <div class="detail analysis">
            <div v-if="days > 7">
              <small>同账号近两周 · {{ focus.pairs }} 个可比账号</small>
              <strong
                >{{ format(focus.old) }} → {{ format(focus.recent) }}　{{
                  movement(focus.change)
                }}</strong
              >
            </div>
            <div>
              <small>{{ dimensions[metric] }} · {{ focus.cycles.count }} 个已结束周期</small>
              <strong>中位数 {{ format(focus.cycles.median) }}</strong>
              <small v-if="focus.cycles.count >= 4"
                >中间 50%　{{ format(focus.cycles.low) }} – {{ format(focus.cycles.high) }}</small
              >
              <small v-else>少于 4 个有效周期，暂不显示分布范围。</small>
            </div>
          </div>
        </div>
      </ZCard>
    </template>
  </div>
</template>

<style scoped>
.research {
  container-type: inline-size;
  overflow-wrap: anywhere;
}
.coverage {
  display: grid;
  gap: 8px;
}
.coverage .track {
  display: flex;
  height: 6px;
}
.coverage .mixed {
  background: var(--signal);
}
.grid {
  display: grid;
  grid-template-columns: minmax(175px, 2fr) repeat(var(--weeks), minmax(0, 1fr));
  grid-auto-flow: column;
  grid-auto-columns: minmax(0, 1fr);
  align-items: center;
  text-align: right;
  gap: 8px;
  padding: 10px 12px;
}
.heading {
  color: var(--muted);
  font-size: 13px;
}
.grid > :first-child {
  text-align: left;
}
.model {
  color: inherit;
  font: inherit;
  font-variant-numeric: tabular-nums;
  cursor: pointer;
  background: transparent;
  border: 1px solid transparent;
  border-top-color: var(--edge);
  width: 100%;
}
.model:hover,
.model[aria-pressed='true'] {
  background: var(--tint);
  border-radius: 8px;
}
.model[aria-pressed='true'] {
  box-shadow: inset 3px 0 var(--accent);
}
.model:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
.cell {
  background: color-mix(in srgb, var(--accent) var(--level), transparent);
  border-radius: 6px;
  padding: 7px;
}
.model > :not(.name) small {
  display: none;
}
.detail {
  display: grid;
  grid-template-columns: repeat(6, minmax(0, 1fr));
  gap: 6px;
}
.detail > div {
  padding: 10px;
  border-radius: 8px;
}
.detail strong {
  font-size: 16px;
}
.chosen,
.analysis > div {
  background: var(--tint);
}
.analysis {
  grid-template-columns: repeat(auto-fit, minmax(min(240px, 100%), 1fr));
}
@container (max-width:1040px) {
  .heading {
    display: none;
  }
  .model {
    grid-template-columns: repeat(3, minmax(0, 1fr));
    grid-auto-flow: row;
    text-align: left;
  }
  .model > :not(.name) small {
    display: block;
  }
  .name {
    grid-column: 1/-1;
  }
  .detail:not(.analysis) {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
}
@container (max-width:620px) {
  .model,
  .detail:not(.analysis) {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .model {
    padding: 10px;
  }
  .detail > div {
    padding: 6px;
  }
}
</style>
