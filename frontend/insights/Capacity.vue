<script setup lang="ts">
import { ZCard, ZDialog, ZInputNumber, ZButton, ZTag } from '@codex-proxy/ui'
import { computed, ref, nextTick, watch } from 'vue'
import { effectiveTotals, type Limits } from './limits'
import { amount } from './economics'
import Timeline from './Timeline.vue'
import { trackDialogViewport } from '../src/dialogViewport'
import { Info, ChevronRight } from '@lucide/vue'
import type { Usage } from './data'
import { forecast, label, num, planName, summarize, time, windows, type Account } from './metrics'
const props = defineProps<{
  demandScope: import('./metrics').DemandScope
  scenario?: string
  estimates: Limits
  usage?: Usage
  rows: Account[]
  plan: string
  end: number
  mode: string
  horizon: number
}>()
const emit = defineEmits<{ show: [ids: string[], title: string] }>()
const effective = computed(() => effectiveTotals(props.rows, props.estimates))
const reasons = computed(() => {
  const counts = new Map<string, number>()
  for (const { planReason } of props.rows) counts.set(planReason, (counts.get(planReason) ?? 0) + 1)
  return [...counts].map(([reason, n]) => reason + ' ' + n + ' 个').join('、')
})
const historical = computed(() =>
  props.rows.filter((a) => a.classified && a.origin === '额度历史' && !a.current),
)
const dialog = ref<'basis' | 'gaps' | null>(null)
watch(dialog, (value, _, cleanup) => {
  if (value) cleanup(trackDialogViewport())
})
let selection: { ids: string[]; title: string } | undefined
function drill(ids: string[], title: string) {
  selection = { ids, title }
  dialog.value = null
}
function openSelection() {
  const item = selection
  selection = undefined
  if (item) void nextTick(() => emit('show', item.ids, item.title))
}
const custom = ref(1)
const planning = ref(false)
const retire = ref<string[]>([])
const after = ref(24),
  extra = ref(2),
  price = ref(0)
watch(planning, (open, _, cleanup) => {
  if (open) {
    cleanup(trackDialogViewport())
    retire.value = []
  }
})
const budget = computed(() => {
  const rows = props.rows.filter((a) => a.week.reset && a.week.left !== null && !a.anonymous)
  const reset = Math.min(...rows.map((a) => a.week.reset!))
  if (!rows.length || reset <= props.end) return null
  const days = (reset - props.end) / (24 * 3600000)
  const stock = rows.reduce((n, a) => n + a.week.left! / 100, 0)
  return { reset, stock, days, daily: stock / days, count: rows.length }
})
const comparisons = computed(() =>
  planning.value
    ? [...new Set([0, 1, 3, 5, Math.min(100, Math.max(0, Math.round(extra.value || 0)))])]
        .sort((a, b) => a - b)
        .map((n) => {
          const p = forecast(
            props.rows,
            props.end,
            props.horizon,
            props.mode,
            custom.value,
            props.usage?.partial ? undefined : props.usage?.activity,
            props.estimates,
            props.scenario,
            props.demandScope,
            { extra: n, retire: retire.value, after: Math.min(168, Math.max(0, after.value || 0)) },
          )
          return { n, gap: p.gaps[0], missing: p.points.at(-1)?.gap }
        })
    : [],
)
const bottleneck = (g: NonNullable<(typeof comparisons.value)[number]['gap']>) =>
  g.short.length && g.week.length
    ? '双窗'
    : g.short.length
      ? '5H'
      : g.week.length
        ? '周窗'
        : '已退役'

const stats = computed(() => windows.map((k) => ({ k, ...summarize(props.rows, k, props.end) })))
const past = computed(() =>
  windows.map((k) =>
    props.rows.filter((a) => a[k].previous !== null && !a[k].reference).map((a) => a[k]),
  ),
)
const project = (horizon: number) =>
  forecast(
    props.rows,
    props.end,
    horizon,
    props.mode,
    custom.value,
    props.usage?.partial ? undefined : props.usage?.activity,
    props.estimates,
    props.scenario,
    props.demandScope,
  )
const projection = computed(() => project(props.horizon))
const shortProjection = computed(() => (props.horizon === 5 ? projection.value : project(5)))
const states = computed(() =>
  [...new Set(props.rows.map((a) => a.state))].map((state) => ({
    state,
    ids: props.rows.filter((a) => a.state === state).map((a) => a.row.id),
  })),
)
const sharedBasis = computed(
  () =>
    props.plan &&
    stats.value[0].references > 0 &&
    props.rows.every(
      (a) => a.week.basis === a.short.basis && (a.week.left === null) === (a.short.left === null),
    ),
)
const bins = computed(() => {
  if (props.horizon === 24) return stats.value[0].bins
  const daily = props.horizon === 168
  const out = Array.from({ length: daily ? 7 : 5 }, () => ({ points: 0, ids: new Set<string>() }))
  for (const a of props.rows) {
    if (!a.week.applies) continue
    const h = a.week.history
    for (const [slot, plan, delta] of (daily ? h?.daily : h?.recent) ?? []) {
      if (plan !== a.plan || !out[slot]) continue
      out[slot].points += delta
      out[slot].ids.add(a.row.id)
    }
  }
  return out
})
const risk = computed(() => projection.value.gaps[0])
const last = computed(() => projection.value.points.at(-1))
const partial = computed(() => projection.value.included < projection.value.total)
const horizonText = computed(() => (props.horizon === 168 ? '7 天' : props.horizon + ' 小时'))
const coverage = computed(() => {
  const q = projection.value
  return q.demand > 0 && last.value
    ? Math.min(100, Math.max(0, 100 * (1 - last.value.gap / q.demand)))
    : null
})
const recent = computed(() =>
  props.rows.filter((a) => windows.some((k) => a[k].basis === '近期观测')),
)
const limitedEvidence = computed(
  () =>
    recent.value.length ||
    partial.value ||
    projection.value.demandSource.partial ||
    projection.value.reserves.length ||
    projection.value.unmatched.length ||
    (projection.value.sparse && props.mode !== 'custom'),
)
const caption = computed(() => {
  const q = projection.value
  if (props.mode === 'rhythm' && !q.requestCount) return '缺少完整的分时请求记录'
  if (['median', 'high'].includes(props.mode) && q.demandSource.days < 3)
    return '周消耗记录不足 3 天'
  if (!last.value)
    return props.scenario && !q.included
      ? '缺少该模型的可比样本'
      : q.excluded.has('5H 换算样本不足')
        ? '5H 换算样本不足'
        : props.mode === 'custom'
          ? '请检查每日周份额和可用余量'
          : q.included
            ? '未观测到正消耗'
            : '可用历史不足'
  if (risk.value)
    return (
      (partial.value ? '样本内 · ' : '') +
      (risk.value.start === props.end
        ? '当前预计出现缺口'
        : '约 ' + waitTime(risk.value.start - props.end) + ' 后出现缺口')
    )
  if (!q.demand) return '所选时段没有预计需求'
  if (limitedEvidence.value) return '未来 ' + horizonText.value + ' 暂未见缺口'
  return '预计可覆盖未来 ' + horizonText.value
})
const reason = (gap: (typeof projection.value.gaps)[number]) =>
  [
    gap.short.length ? '5H 用尽 ' + gap.short.length + ' 个' : '',
    gap.week.length ? '周额度用尽 ' + gap.week.length + ' 个' : '',
  ]
    .filter(Boolean)
    .join(' · ')
const blockedIds = (gap: (typeof projection.value.gaps)[number]) => [
  ...new Set([...gap.short, ...gap.week]),
]
const waitTime = (ms: number) => {
  const mins = Math.ceil(ms / 60000)
  return mins < 60
    ? mins + ' 分钟'
    : Math.floor(mins / 60) + ' 小时' + (mins % 60 ? ' ' + (mins % 60) + ' 分钟' : '')
}
const shares = (v: number) => (v > 0 && v < 0.01 ? '<0.01' : num(v))

const next = computed(
  () => props.rows.filter((a) => a.recovery).sort((a, b) => a.recovery! - b.recovery!)[0],
)
</script>
<template>
  <ZCard class="capacity brief" padding="compact">
    <div class="stack supply">
      <p v-if="!plan">{{ reasons }}。仅对有效账号等权平均，不折算套餐份数。</p>
      <section class="outlook" aria-label="供需预测">
        <h3>{{ planName(plan) }}</h3>
        <div class="verdict" v-if="plan">
          <i
            :class="{ alert: risk || !last, unsure: !risk && limitedEvidence }"
            aria-hidden="true"
          />
          <strong :class="{ warn: risk }">{{ caption }}</strong>
          <ZButton
            v-if="limitedEvidence"
            variant="text"
            size="small"
            class="quality"
            aria-haspopup="dialog"
            @click="dialog = 'basis'"
            >{{ partial ? '覆盖不全' : '样本有限' }}</ZButton
          >
        </div>
        <div class="controls state-breakdown">
          <ZButton
            v-for="c in states"
            :key="c.state"
            variant="text"
            size="small"
            :type="c.state === '有余量' ? 'success' : c.state === '受限' ? 'danger' : 'warning'"
            @click="emit('show', c.ids, c.state)"
            >{{ c.state }} {{ c.ids.length }}</ZButton
          >
        </div>
        <div class="demand" v-if="risk && plan">
          <span>{{ risk.recovered ? time(risk.recovered) + ' 预计恢复' : '本时段内未恢复' }}</span>
          <ZButton size="small" variant="link" aria-haspopup="dialog" @click="dialog = 'gaps'"
            >{{ projection.gaps.length }} 次缺口<ChevronRight :size="14"
          /></ZButton>
        </div>
        <ZButton
          v-else-if="next"
          size="small"
          variant="link"
          @click="
            emit(
              'show',
              rows.filter((a) => a.recovery === next?.recovery).map((a) => a.row.id),
              '下一次可能恢复',
            )
          "
          >{{ time(next.recovery) }} 有账号可恢复<ChevronRight :size="14"
        /></ZButton>
        <span v-else-if="rows.some((a) => a.state === '受限')" class="warn">恢复时间未知</span>
        <div class="controls">
          <ZButton
            v-if="plan"
            variant="text"
            size="small"
            aria-haspopup="dialog"
            @click="dialog = 'basis'"
            ><Info :size="14" />预测依据</ZButton
          >
          <div class="controls" v-if="mode === 'custom' && plan">
            周份额 / 天
            <ZInputNumber
              class="daily"
              aria-label="周份额 / 天"
              v-model="custom"
              :min="0.01"
              :step="0.1"
            />
          </div>
        </div>
      </section>
      <div v-if="plan" class="limit-summary">
        <div>
          <small
            >预计可用估值<span
              v-if="effective.usd.count && effective.usd.count < effective.total"
              class="warn"
              :title="'仅覆盖 ' + effective.usd.count + ' / ' + effective.total + ' 个账号'"
            >
              · 部分</span
            ></small
          >
          <strong>{{ amount(effective.usd.value) }}</strong>
        </div>
        <div>
          <small>有效 5H 余量</small>
          <strong>{{
            effective.shares.value == null ? '—' : num(effective.shares.value) + ' 份'
          }}</strong>
        </div>
        <div>
          <small>周剩余估值</small>
          <strong>{{ amount(effective.week.value) }}</strong>
        </div>
        <div>
          <small>预计需求覆盖</small>
          <strong :class="{ warn: risk }">{{
            coverage === null ? '—' : (risk && coverage > 99.9 ? '>99.9' : num(coverage)) + '%'
          }}</strong>
        </div>
      </div>
      <div v-if="plan && budget" class="planbar">
        <span>至 {{ time(budget.reset) }} 首次周重置</span>
        <span
          >周窗预算 <b>{{ num(budget.daily) }} 份 / 天</b></span
        >
        <span v-if="projection.weekly"
          >情景需求
          <b :class="{ warn: projection.weekly * 24 > budget.daily }"
            >{{ num(projection.weekly * 24) }} 份 / 天</b
          ></span
        >
        <small v-if="budget.count !== rows.length">仅 {{ budget.count }} 个已知周窗</small>
        <ZButton size="small" variant="link" @click="planning = true"
          >补号与退役模拟<ChevronRight :size="14"
        /></ZButton>
      </div>
      <small class="warn" v-if="demandScope.constrained"
        >近 7 天曾观测到本套餐全部启用账号受限。已交付用量可能低于实际需求。</small
      >
      <div class="pair balances">
        <div class="stat" v-for="(s, index) in stats" :key="s.k">
          <div class="line">
            <ZButton
              variant="link"
              type="primary"
              @click="
                emit(
                  'show',
                  rows.map((a) => a.row.id),
                  label[s.k] + ' · 观测依据',
                )
              "
            >
              <span
                >{{ label[s.k] }} ·
                {{
                  plan
                    ? (s.k === 'short' ? '账面' : '') + (s.references ? '预计余量' : '实测余量')
                    : '平均剩余'
                }}</span
              ></ZButton
            >
            <strong>{{
              !plan && s.average !== null
                ? num(s.average) + '%'
                : plan && s.references
                  ? num(s.estimatedShares) + ' 份'
                  : s.known
                    ? num(s.shares) + ' 份'
                    : past[index].length === 1 && s.applicable === 1
                      ? '上次 ' + num(past[index][0].previous!) + '%'
                      : s.applicable || s.unknown
                        ? '未知'
                        : '不适用'
            }}</strong>
          </div>
          <span v-if="s.average !== null || (plan && s.references)" class="track quota-track">
            <i
              :style="{
                width: (plan ? (100 * s.shares) / (s.applicable || 1) : (s.average ?? 0)) + '%',
              }"
            />
            <i
              v-if="plan && s.references"
              class="inferred"
              :style="{ width: (100 * s.referenceShares) / (s.applicable || 1) + '%' }"
            />
          </span>
          <div v-if="s.references && !sharedBasis" class="compact-caption">
            <ZButton
              variant="link"
              @click="
                emit(
                  'show',
                  rows.filter((a) => a[s.k].reference).map((a) => a.row.id),
                  label[s.k] + ' · 推算依据',
                )
              "
              >实测 {{ s.known }} 个 · {{ s.breakdown
              }}{{ plan ? ' · 约 ' + num(s.referenceShares) + ' 份' : '' }}</ZButton
            >
            <span v-if="s.references === 1">
              · {{ rows.find((a) => a[s.k].reference)?.[s.k].age }}</span
            >
          </div>
          <small v-else-if="!sharedBasis && (!plan || s.known < s.applicable || s.unknown)"
            >实测 {{ s.known }} / {{ s.applicable
            }}<template v-if="s.unknown"> · 未知 {{ s.unknown }}</template></small
          >
          <small v-if="past[index].length" class="reference-amount"
            >{{
              past[index].length === 1
                ? '上次剩余 ' + num(past[index][0].previous!) + '% · ' + past[index][0].age
                : past[index].length + ' 个旧读数，点此查看时间'
            }}
            · 未计入实测</small
          >
        </div>
      </div>

      <div class="line balance-caption" v-if="sharedBasis || $slots.default">
        <ZButton
          v-if="sharedBasis"
          variant="link"
          size="small"
          @click="
            emit(
              'show',
              rows.filter((a) => a.week.reference).map((a) => a.row.id),
              '两窗推算依据',
            )
          "
          >实测 {{ stats[0].known }} 个 · {{ stats[0].breakdown }} · 斜纹为推算余量</ZButton
        >
        <small v-else-if="plan && stats.every((s) => s.known === rows.length)"
          >双窗实测 {{ rows.length }} 个</small
        >
        <small v-if="recent.length" class="warn">{{ recent.length }} 个账号部分消耗未扣减</small>
        <small v-else-if="plan && bins.some((b) => !b.ids.size)" class="missing-key"
          >图中灰色斜纹为缺测时段</small
        >
        <slot />
      </div>
      <div v-if="plan" class="timeline">
        <Timeline
          kind="past"
          :bins="bins"
          :projection="projection"
          :end="end"
          :horizon="horizon"
          @show="(ids, t) => emit('show', ids, t)"
        />
        <Timeline
          kind="short"
          :projection="shortProjection"
          :end="end"
          :horizon="5"
          @show="(ids, t) => emit('show', ids, t)"
        />
        <Timeline
          kind="week"
          :projection="projection"
          :end="end"
          :horizon="horizon"
          @show="(ids, t) => emit('show', ids, t)"
        />
      </div>
    </div>
  </ZCard>
  <ZDialog
    :model-value="dialog !== null"
    @closed="openSelection"
    :title="planName(plan) + (dialog === 'gaps' ? ' · 供给缺口' : ' · 预测依据')"
    width="40rem"
    :draggable="false"
    @update:model-value="
      (v) => {
        if (!v) dialog = null
      }
    "
  >
    <div v-if="dialog === 'gaps'" class="outages stack info-body">
      <div v-if="last" class="line">
        <b>未来 {{ horizonText }} · 共缺 {{ shares(last.gap) }} 周份额</b>
        <span v-if="risk && risk.start > end">还可持续约 {{ waitTime(risk.start - end) }}</span>
      </div>
      <article v-for="g in projection.gaps" :key="g.start">
        <div class="line">
          <b>{{ time(g.start) }} 出现缺口</b
          ><span class="warn">缺 {{ shares(g.missing) }} 周份额</span>
        </div>
        <ZButton variant="link" @click="drill(blockedIds(g), time(g.start) + ' · ' + reason(g))"
          >{{ reason(g) }} <ChevronRight :size="14"
        /></ZButton>
        <div v-if="g.recovered" class="line">
          <span
            >{{ time(g.recovered) }} 恢复 · {{ g.estimatedReset ? '模拟重置' : '已知重置' }}</span
          >
          <ZButton variant="link" @click="drill(g.restored, '恢复供给的账号')"
            >等待 {{ waitTime(g.recovered - g.start) }} · {{ g.restored.length }} 个账号</ZButton
          >
        </div>
        <span v-else>本时段内未恢复</span>
      </article>
    </div>
    <div v-else-if="dialog === 'basis'" class="stack info-body">
      <div class="line">
        <b>未来 {{ horizonText }} · {{ projection.dual ? '5H 与周额度' : '周额度' }}</b
        ><ZTag>{{ projection.included }} / {{ projection.total }} 个账号</ZTag>
      </div>
      <p v-if="scenario">按相同 Token 量模拟 {{ scenario }}</p>
      <p v-if="last">
        预计需求 {{ shares(projection.demand) }} 周份额，预计可满足
        {{ shares(projection.demand - last.gap) }} 份，期末周余量 {{ shares(last.left) }} 份。
      </p>
      <p>
        近 24 小时观测消耗
        {{ num(projection.demandSource.total) }} 份，其中已停用、转档或移除的账号贡献
        {{ num(projection.demandSource.former) }} 份。近 7 天有
        {{ projection.demandSource.days }} 天观测。缺测和额度受限时段可能导致低估。
      </p>
      <p v-if="projection.dual">
        同时检查两窗 {{ projection.dualCount }} 个账号。{{
          projection.inferred ? '含模拟重置。' : ''
        }}
      </p>
      <div v-if="projection.reserves.length">
        <ZButton variant="link" @click="drill(projection.reserves, '闲置供给')">
          {{ projection.reserves.length }} 个闲置账号仅提供余量，不外推需求
        </ZButton>
      </div>
      <div v-if="projection.unmatched.length">
        <ZButton variant="link" @click="drill(projection.unmatched, '5H 配对样本不足')"
          >{{ projection.unmatched.length }} 个自身配对不足，按有限样本、同套餐或估值换算</ZButton
        >
      </div>
      <p v-if="projection.sparse && mode !== 'custom'" class="warn">
        {{ projection.sparse }} 个账号周额度观测不足 12 小时，{{
          mode === 'observed' ? '外推可能偏高' : '消耗可能低估'
        }}。
      </p>
      <p v-if="historical.length">
        {{ historical.length }} 个账号按历史套餐归类，最早记录
        {{ time(Math.min(...historical.map((a) => a.at!))) }}。
      </p>
      <div class="controls exclusions" v-if="partial">
        <span>未覆盖整组</span>
        <ZButton
          type="primary"
          variant="link"
          v-for="[reason, ids] in projection.excluded"
          :key="reason"
          @click="drill(ids, '未纳入推演 · ' + reason)"
        >
          {{ reason }} · {{ ids.length }} 个
        </ZButton>
      </div>

      <b>额度与估值</b>
      <p v-if="recent.length">
        {{ recent.length }} 个账号采用最近 30 分钟内的观测，已扣除可换算的用量，实际余量可能更低。
      </p>
      <div v-for="s in stats" :key="s.k" class="line">
        <span>{{ label[s.k] }} · 实测 {{ s.known }} / {{ s.applicable }}</span>
        <span v-if="s.known">实测余量 {{ num(s.shares) }} 份</span>
        <span v-if="s.references">推算余量 {{ num(s.referenceShares) }} 份</span>
        <span v-if="s.frozen">受限账号余量 {{ num(s.frozen) }} 份</span>
        <span>24h 消耗 {{ s.samples ? num(s.total / 100) + ' 份' : '—' }}</span>
      </div>
      <p v-if="estimates.size">
        当前 API 估值覆盖 {{ effective.usd.count }} / {{ effective.total }} 个账号，周估值覆盖
        {{ effective.week.count }} 个。有效 5H 余量覆盖 {{ effective.shares.count }} 个，其中
        {{ effective.fallback }} 个按美元估值换算。
      </p>
      <p v-if="stats.some((s) => s.references) && effective.usd.count">
        其中仅用实测余量的账号合计 {{ amount(effective.measuredUSD) }}，含推算的账号合计
        {{ amount((effective.usd.value ?? 0) - effective.measuredUSD) }}。
      </p>
      <div class="controls">
        <ZButton
          variant="link"
          v-if="effective.capped.length"
          @click="drill(effective.capped, '周窗限制')"
          >周窗限制 {{ effective.capped.length }} 个</ZButton
        >
        <ZButton
          variant="link"
          v-if="next"
          @click="
            drill(
              rows.filter((a) => a.recovery === next?.recovery).map((a) => a.row.id),
              '下一次可能恢复',
            )
          "
          >{{ time(next.recovery) }} 有账号可恢复</ZButton
        >
      </div>
      <b>如何阅读图表</b>
      <p>
        斜纹表示缺测，绿色虚线为已知重置，灰色点线为模拟重置，橙色区间表示供给不足。选中时点后按回车或点击图表可查看账号。
      </p>
      <p>
        左侧用独立刻度表示已观测的小时增量。右侧只推算纳入账号，按周重置先后消耗。每个账号的首次重置采用
        CPR 时间，之后假设每 5
        小时补满短窗。两窗都可用才恢复供给。缺口逐段累计，后续恢复不冲减已错过的需求。
      </p>
      <p>
        常态取过去一天的可观测增量除以 24，忙时用峰值小时，两者及按请求分布至少需要 3
        段有效周增量。按请求分布沿用同组账号过去 24
        小时的请求占比分配各小时需求，跨天重复。按观测速率至少需要 1 小时同套餐增量。7
        天中位数和高负载取至少 3 个有观测的滚动日的中位数和第 90 百分位数。自定义输入每天的周份额。
      </p>
      <p>
        一周份额相当于同套餐单号完整周额度。每个账号按近一天至少 3
        段起止时间完全相同的双窗正增量估算消耗比例。若同套餐都不足 3 段，可参考两窗各消耗至少 5
        个百分点的配对样本。有效 5H 份数优先用本账号或同套餐的双窗消耗比约束，缺配对时依次参考每点
        Token
        量、满窗美元估值。闲置账号沿用上次读数，有用量时按历史非缓存输入与输出扣减。跨过重置点按新窗估算。推算用于余量、估值与预测，不写入历史。CPR
        外的请求可能使余量偏高。
      </p>
      <p>
        模型情景按等量 Token
        在各窗消耗的百分点换算，需求和缺口都以近期组合的周份额为单位。未取得双窗样本、用量和估值换算依据的账号，不计入双窗预测。
      </p>
    </div>
  </ZDialog>
  <ZDialog v-model="planning" title="补号与退役模拟" width="46rem" :draggable="false">
    <div class="stack simulator" v-if="planning && budget">
      <div class="line">
        <b>{{ planName(plan) }} · 未来 {{ horizonText }}</b
        ><small>首个周重置前 {{ num(budget.days) }} 天，周余额 {{ num(budget.stock) }} 份</small>
      </div>
      <div class="planstats">
        <div>
          <small>近 24 小时</small><b>{{ num(projection.demandSource.total) }} 份</b>
        </div>
        <div>
          <small>7 天中位数</small
          ><b>{{
            projection.demandSource.median == null
              ? '—'
              : num(projection.demandSource.median) + ' 份 / 天'
          }}</b>
        </div>
        <div>
          <small>7 天高负载</small
          ><b>{{
            projection.demandSource.high == null
              ? '—'
              : num(projection.demandSource.high) + ' 份 / 天'
          }}</b>
        </div>
      </div>
      <div class="controls">
        <label
          >另试补号数
          <ZInputNumber aria-label="另试补号数" v-model="extra" :min="0" :max="100" :step="1"
        /></label>
        <label
          >单号价格（元）
          <ZInputNumber aria-label="模拟单号价格" v-model="price" :min="0" :max="100000"
        /></label>
      </div>
      <details>
        <summary>模拟退役 · 已选 {{ retire.length }} 个</summary>
        <div class="controls">
          在
          <ZInputNumber aria-label="退役时间" v-model="after" :min="0" :max="168" /> 小时后停止供给
        </div>
        <div class="retiring">
          <label v-for="a in rows" :key="a.row.id"
            ><input type="checkbox" v-model="retire" :value="a.row.id" />{{
              a.row.name || a.row.id.slice(-6)
            }}</label
          >
        </div>
      </details>
      <details v-if="projection.demandSource.replay.length">
        <summary>历史回测 · {{ projection.demandSource.replay.length }} 个滚动日</summary>
        <small
          >逐日只取此前至少 3
          个有读数日的中位数，与当日观测消耗对照。差值为观测减预测，未交付需求不可见。</small
        >
        <div class="comp">
          <div><span>日</span><span>预测份数</span><span>观测</span><span>差值</span></div>
          <div v-for="r in projection.demandSource.replay" :key="r.day">
            <b>{{ r.day === 6 ? '最近' : '前' + (6 - r.day) + '日' }}</b
            ><span>{{ num(r.expected) }}</span
            ><span>{{ num(r.observed) }}</span
            ><span :class="{ warn: r.observed > r.expected }">{{
              num(r.observed - r.expected)
            }}</span>
          </div>
        </div>
      </details>
      <small v-if="!projection.points.length" class="warn"
        >当前情景缺少需求或双窗数据。可在总览切换到自定义需求。</small
      >
      <template v-else>
        <b v-if="comparisons.some((c) => !c.gap)"
          >已比较方案中，最少补 {{ comparisons.find((c) => !c.gap)?.n }} 个即可覆盖本次模拟需求</b
        >
        <b v-else class="warn">已比较的方案均有缺口，可增加补号数再试</b>
        <div class="comp" role="table" aria-label="补号方案">
          <div role="row">
            <span>补号</span><span>首次缺口</span><span>缺口份额</span><span>新增成本</span>
          </div>
          <div role="row" v-for="c in comparisons" :key="c.n">
            <b>+{{ c.n }}</b
            ><span :class="{ warn: c.gap }">{{
              c.gap ? time(c.gap.start) + ' · ' + bottleneck(c.gap) : '未见缺口'
            }}</span
            ><span>{{ c.missing == null ? '—' : shares(c.missing) }}</span
            ><span>{{ !c.n ? '¥0' : price > 0 ? '¥' + num(c.n * price) : '—' }}</span>
          </div>
        </div>
        <small v-if="partial || limitedEvidence" class="warn"
          >观测覆盖有限，结果仅供比较。供给不足期间的实际需求可能更高。</small
        >
      </template>
      <small
        >预算只看周窗。模拟沿用所选情景，逐号检查双窗，假定补号立即满额，参考已纳入账号的中位短窗消耗系数。退役保留历史需求。未填单价时不估采购费。仅本页推演，不修改调度和账本。</small
      >
    </div>
  </ZDialog>
</template>
<style scoped>
.planbar,
.planstats {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 22px;
  background: var(--tint);
  padding: 9px 12px;
  border-radius: 8px;
  font-size: 13px;
  color: var(--muted);
}
.planbar b,
.planstats b {
  color: var(--fg);
}
.planbar b.warn {
  color: var(--signal);
}
.planbar :deep(button) {
  margin-left: auto;
}
.planstats > div {
  display: grid;
  flex: 1 1 115px;
}
.planstats b {
  font-size: 17px;
}
.simulator :deep(.z-input-number) {
  max-width: 9rem;
}
.simulator label {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.retiring {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(145px, 1fr));
  gap: 6px;
  overflow: auto;
  max-height: 175px;
  overflow-wrap: anywhere;
  margin-top: 8px;
}
.simulator summary {
  cursor: pointer;
  padding: 5px 0;
}
.comp > div {
  display: grid;
  grid-template-columns: 0.48fr 1.8fr 0.95fr 1fr;
  align-items: center;
  padding: 9px 2px;
  border-bottom: 1px solid var(--edge);
  gap: 5px;
  font-size: 13px;
  overflow-wrap: anywhere;
}
.comp > div:first-child {
  color: var(--muted);
}
.comp > div > :nth-child(n + 3) {
  text-align: right;
}

.supply {
  gap: 12px;
}
.outlook h3 {
  margin: 0;
  font-size: 20px;
}
.outlook {
  justify-content: flex-start;
}
.state-breakdown {
  margin-left: auto;
  gap: 2px;
}
.balance-caption {
  justify-content: flex-start;
  gap: 12px;
  font-size: 12px;
  margin-top: -6px;
}
.balance-caption :deep(.schedule-toggle) {
  margin-left: auto;
}
.outlook,
.verdict,
.demand {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 12px;
  min-width: 0;
  overflow-wrap: anywhere;
}
.outlook {
  min-height: 32px;
}
.outlook .verdict strong {
  font-size: 15px;
  margin: 0;
  line-height: 1.4;
  letter-spacing: -0.015em;
}
.verdict i {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  color: var(--teal);
  background: currentColor;
  box-shadow: 0 0 0 4px color-mix(in srgb, currentColor 10%, transparent);
  margin-left: 4px;
}
.verdict i.alert {
  color: var(--signal);
}
.verdict i.unsure {
  color: var(--muted);
}
.quality {
  color: var(--signal);
  background: color-mix(in srgb, var(--signal) 8%, transparent);
}
.demand {
  font-size: 13px;
}
.limit-summary {
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 0;
  align-items: center;
  background: var(--tint);
  border: none;
  border-radius: 10px;
  padding: 16px 0;
}
.limit-summary > div {
  min-width: 0;
  gap: 4px;
  padding: 0 clamp(12px, 2vw, 28px);
}
.limit-summary > div + div {
  border-left: 1px solid var(--edge);
}
.limit-summary small {
  font-size: 13px;
  color: var(--muted);
}
.limit-summary strong {
  font-size: clamp(20px, 2vw, 28px);
  line-height: 1.25;
  letter-spacing: -0.025em;
}
.balances .stat {
  gap: 3px;
}
.balances .stat strong {
  font-size: 17px;
}
.balances .track {
  height: 6px;
}
.outages article {
  border-top: 1px solid var(--edge);
  padding-top: 10px;
}
.info-body {
  overflow-wrap: anywhere;
}
@media (max-width: 690px) {
  .supply {
    gap: 12px;
  }
  .outlook .verdict strong {
    font-size: 16px;
  }
  .limit-summary {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    row-gap: 16px;
    padding-block: 12px;
  }
  .limit-summary > div:nth-child(odd) {
    border-left: none;
  }
  .limit-summary > div {
    padding: 0 10px;
  }
  .limit-summary strong {
    font-size: clamp(16px, 4vw, 20px);
  }
  .limit-summary small {
    font-size: 12px;
  }
  .balances .stat + .stat {
    border: 0;
    padding-top: 0;
  }
  .balances {
    gap: 6px;
  }
  .demand {
    justify-content: space-between;
    width: 100%;
  }
}
</style>
