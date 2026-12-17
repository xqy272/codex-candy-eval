<script setup lang="ts">
import { ZCard, ZInputNumber, ZButton, ZTag } from '@codex-proxy/ui'
import { computed, ref } from 'vue'
import { effectiveTotals, type Limits } from './limits'
import { amount } from './economics'
import Timeline from './Timeline.vue'
import type { Usage } from './data'
import { forecast, label, num, planName, summarize, time, windows, type Account } from './metrics'
const props = defineProps<{
  scenario?: string
  estimates: Limits
  usage?: Usage
  rows: Account[]
  plan: string
  end: number
  mode: string
  horizon: number
  detail: boolean
  includeIdle: boolean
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
const basis = ref(false)
const custom = ref(1)
const target = ref(85)
const sizing = computed(() => {
  const week = stats.value[0]
  const q = projection.value
  if (
    !props.plan ||
    !q.weekly ||
    !q.points.length ||
    !target.value ||
    q.included !== q.total ||
    q.unmatched.length ||
    (props.mode !== 'custom' && (!week.samples || q.sparse))
  )
    return null
  return Math.ceil((7 * 24 * 100 * q.weekly * q.factor) / target.value)
})
const stats = computed(() => windows.map((k) => ({ k, ...summarize(props.rows, k, props.end) })))
const past = computed(() =>
  windows.map((k) =>
    props.rows.filter((a) => a[k].previous !== null && !a[k].reference).map((a) => a[k]),
  ),
)
const projection = computed(() =>
  forecast(
    props.rows,
    props.end,
    props.horizon,
    props.mode,
    custom.value,
    props.usage?.partial ? undefined : props.usage?.activity,
    props.estimates,
    props.scenario,
  ),
)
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
const limitedEvidence = computed(
  () =>
    partial.value ||
    projection.value.unmatched.length ||
    (projection.value.sparse && props.mode !== 'custom'),
)
const caption = computed(() => {
  const q = projection.value
  if (props.mode === 'rhythm' && !q.requestCount) return '缺少完整的分时请求记录'
  if (!last.value)
    return props.scenario && !q.included
      ? '缺少该模型的可比样本'
      : props.mode === 'custom'
        ? '请检查每日周份额和可用余量'
        : q.included
          ? '未观测到正消耗'
          : '可用历史不足'
  if (risk.value)
    return (
      (partial.value ? '样本内 · ' : '') +
      (risk.value.start === props.end ? '当前' : time(risk.value.start)) +
      ' 预计出现缺口'
    )
  if (!q.demand) return '所选时段没有预计需求'
  if (limitedEvidence.value) return '观测有限，样本内暂未见缺口'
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
const gapOpen = ref(false)
const next = computed(
  () => props.rows.filter((a) => a.recovery).sort((a, b) => a.recovery! - b.recovery!)[0],
)
</script>
<template>
  <ZCard class="capacity" :class="{ brief: !detail }" :title="planName(plan)">
    <template #actions>
      <div class="controls">
        <ZTag size="small">{{ rows.length }} 个启用</ZTag>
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
        <ZButton
          v-if="next"
          type="primary"
          variant="link"
          @click="
            emit(
              'show',
              rows.filter((a) => a.recovery === next?.recovery).map((a) => a.row.id),
              '下一次可能恢复',
            )
          "
        >
          可能恢复 {{ time(next.recovery) }}
        </ZButton>
        <small v-else-if="rows.some((a) => a.state === '受限')">受限账号缺少恢复时间</small>
      </div></template
    >
    <div class="stack">
      <p v-if="historical.length">
        含 {{ historical.length }} 个按历史套餐归类的账号，最早记录
        {{ time(Math.min(...historical.map((a) => a.at!))) }}。份数按该套餐估算。
      </p>
      <p v-if="!plan">{{ reasons }}。仅对有效账号等权平均，不折算套餐份数。</p>
      <section v-if="plan" class="outlook" aria-label="供需预测">
        <div class="verdict">
          <small
            >未来 {{ horizonText }} · {{ projection.dual ? '5H 与周额度' : '周额度' }} ·
            {{ projection.included }} / {{ projection.total }} 个账号</small
          >
          <strong :class="{ warn: risk || limitedEvidence || !last }">{{ caption }}</strong>
          <small v-if="risk && risk.start > end"
            >从快照起可持续约 {{ waitTime(risk.start - end) }}</small
          >
          <ZButton
            v-if="risk"
            variant="link"
            @click="emit('show', blockedIds(risk), '首次缺口 · ' + reason(risk))"
            >{{ reason(risk) }}</ZButton
          >
          <small v-else-if="last">期末周余量 {{ shares(last.left) }} 份</small>
          <small v-else>有足够观测后再估算供需</small>
        </div>
        <div v-if="risk" class="recovery">
          <small
            >首次恢复<template v-if="risk.recovered">
              · {{ risk.estimatedReset ? '模拟重置' : '按已知重置' }}</template
            ></small
          >
          <b>{{ risk.recovered ? time(risk.recovered) : '本时段内未恢复' }}</b>
          <ZButton
            v-if="risk.recovered"
            variant="link"
            @click="emit('show', risk.restored, '恢复供给的账号')"
            >等待 {{ waitTime(risk.recovered - risk.start) }} ·
            {{ risk.restored.length }} 个账号</ZButton
          >
        </div>
        <div class="demand" v-if="last && coverage !== null">
          <div class="line">
            <small>预计需求覆盖</small
            ><b :class="{ warn: risk }">{{ risk && coverage > 99.9 ? '>99.9' : num(coverage) }}%</b>
          </div>
          <span class="track" :class="{ shortage: risk }"
            ><i :style="{ width: coverage + '%' }"
          /></span>
          <div class="line">
            <small>需求 {{ shares(projection.demand) }} 周份额</small>
            <ZButton v-if="risk" variant="link" :aria-expanded="gapOpen" @click="gapOpen = !gapOpen"
              >{{ projection.gaps.length }} 次缺口 · 共 {{ shares(last.gap) }} 份
              {{ gapOpen ? '收起' : '查看' }}</ZButton
            >
            <small v-else>预计可满足 {{ shares(projection.demand - last.gap) }} 份</small>
          </div>
        </div>
      </section>
      <div v-if="risk && gapOpen" class="outages">
        <div v-for="g in projection.gaps" :key="g.start" class="line">
          <ZButton
            variant="link"
            @click="emit('show', blockedIds(g), time(g.start) + ' · ' + reason(g))"
            >{{ time(g.start) }} · {{ reason(g) }}</ZButton
          >
          <small>缺 {{ shares(g.missing) }} 周份额</small>
          <small v-if="g.recovered"
            >{{ time(g.recovered) }} 恢复 · {{ g.estimatedReset ? '模拟重置' : '已知重置' }} · 等待
            {{ waitTime(g.recovered - g.start) }}</small
          >
          <small v-else>本时段内未恢复</small>
        </div>
      </div>
      <div v-if="plan" class="controls confidence">
        <small v-if="scenario">按相同 Token 量模拟 {{ scenario }}</small>
        <small v-if="projection.dual">同时检查两窗 {{ projection.dualCount }} 个账号</small>
        <small v-if="projection.inferred">首次按已知时间重置，后续假设每 5 小时重置</small>
        <ZButton
          v-if="projection.unmatched.length"
          variant="link"
          @click="emit('show', projection.unmatched, '5H 配对样本不足')"
          >{{ projection.unmatched.length }} 个缺少 5H 配对，仅计已知限制</ZButton
        >
        <small v-if="projection.sparse && mode !== 'custom'" class="warn"
          >{{ projection.sparse }} 个周额度观测不足 12h，{{
            mode === 'observed' ? '外推可能偏高' : '消耗可能低估'
          }}</small
        >
      </div>
      <div v-if="estimates.size && plan" class="limit-summary">
        <div>
          <small>当前可用 · API 估值</small><strong>{{ amount(effective.usd.value) }}</strong>
          <small>覆盖 {{ effective.usd.count }} / {{ effective.total }} 个启用账号</small>
        </div>
        <div>
          <small>有效 5H 余量</small
          ><strong>{{
            effective.shares.value == null ? '—' : num(effective.shares.value) + ' 份'
          }}</strong>
          <small
            >折合完整 5H · {{ effective.shares.count }} 个账号<template v-if="effective.fallback">
              · {{ effective.fallback }} 个按估值换算</template
            ></small
          >
        </div>
        <div>
          <small>周剩余 · API 估值</small><strong>{{ amount(effective.week.value) }}</strong>
          <small>覆盖 {{ effective.week.count }} 个账号</small>
        </div>
        <ZButton
          v-if="effective.capped.length"
          variant="link"
          @click="emit('show', effective.capped, '周窗限制')"
          >周窗限制 {{ effective.capped.length }} 个</ZButton
        >
      </div>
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
                    ? (s.k === 'short' ? '账面' : '') +
                      (includeIdle && s.references ? '预计余量' : '实测余量')
                    : '平均剩余'
                }}</span
              ></ZButton
            >
            <strong>{{
              !plan && s.average !== null
                ? num(s.average) + '%'
                : plan && includeIdle && s.references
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
          <span
            v-if="s.average !== null || (plan && includeIdle && s.references)"
            class="track quota-track"
          >
            <i
              :style="{
                width: (plan ? (100 * s.shares) / (s.applicable || 1) : (s.average ?? 0)) + '%',
              }"
            />
            <i
              v-if="plan && includeIdle && s.references"
              class="inferred"
              :style="{ width: (100 * s.referenceShares) / (s.applicable || 1) + '%' }"
            />
          </span>
          <div class="line compact-caption">
            <span
              >实测 {{ s.known }} / {{ s.applicable
              }}<template v-if="s.unknown"> · 未知 {{ s.unknown }}</template></span
            >
            <span v-if="plan">24h 消耗 {{ s.samples ? num(s.total / 100) + ' 份' : '—' }}</span>
          </div>
          <div v-if="s.references" class="compact-caption">
            <template v-if="plan && s.known && includeIdle"
              >实测 {{ num(s.shares) }} 份 +
            </template>
            <ZButton
              variant="link"
              @click="
                emit(
                  'show',
                  rows.filter((a) => a[s.k].reference).map((a) => a.row.id),
                  '闲置推算 · 未见新请求',
                )
              "
              >{{ s.references }} 个闲置账号{{
                plan ? ' · 参考 ' + num(s.referenceShares) + ' 份' : ''
              }}</ZButton
            >
            <span v-if="s.references === 1">
              · {{ rows.find((a) => a[s.k].reference)?.[s.k].age }}</span
            >
            <span v-if="!includeIdle">（未计入）</span>
          </div>
          <small v-if="past[index].length" class="reference-amount"
            >{{
              past[index].length === 1
                ? '上次剩余 ' + num(past[index][0].previous!) + '% · ' + past[index][0].age
                : past[index].length + ' 个旧读数，点此查看时间'
            }}
            · 未计入实测</small
          >
          <span class="compact-caption" v-if="plan && s.frozen"
            >含受限账号余量 {{ num(s.frozen) }} 份</span
          >
        </div>
      </div>

      <template v-if="plan">
        <Timeline
          :stats="stats"
          :projection="projection"
          :end="end"
          :horizon="horizon"
          @show="(ids, t) => emit('show', ids, t)"
        />
        <div class="controls exclusions" v-if="partial">
          <span>未覆盖整组</span>
          <ZButton
            type="primary"
            variant="link"
            v-for="[reason, ids] in projection.excluded"
            :key="reason"
            @click="emit('show', ids, '未纳入推演 · ' + reason)"
          >
            {{ reason }} · {{ ids.length }} 个
          </ZButton>
        </div>
        <div v-if="detail" class="line cost-note">
          <div class="controls">
            目标周利用率
            <ZInputNumber
              class="daily"
              aria-label="目标周利用率"
              unit="%"
              v-model="target"
              :min="1"
              :max="100"
            />
          </div>
          <div v-if="sizing">
            <b>按周总量约需 {{ sizing }} 个 {{ planName(plan) }} 账号</b>
            <small v-if="sizing > rows.length"
              >理论上需补 {{ sizing - rows.length }} 个 · 先核对实际用量</small
            >
            <small v-else-if="risk">周总量够用，仍有时段供给不足 · 优先错峰或调整重置排期</small>
            <small v-else>按目前负载暂无需增加账号</small>
          </div>
          <span v-else>观测不足，暂不估算所需账号数</span>
        </div>
        <ZButton
          class="basis"
          size="small"
          variant="text"
          :aria-expanded="basis"
          @click="basis = !basis"
          >{{ basis ? '收起依据' : '预测依据与覆盖' }}</ZButton
        >
        <div v-if="basis" class="stack">
          <p>
            左侧用独立刻度表示已观测的小时增量。右侧只推算纳入账号，按周重置先后消耗。每个账号的首次重置采用
            CPR 时间，之后假设每 5
            小时补满短窗。两窗都可用才恢复供给。缺口逐段累计，后续恢复不冲减已错过的需求。
          </p>
          <p>
            常态取过去一天的可观测增量除以 24，忙时用峰值小时，两者及按请求分布至少需要 3
            段有效周增量。按请求分布沿用同组账号过去 24
            小时的请求占比分配各小时需求，跨天重复。按观测速率至少需要 1
            小时同套餐增量。自定义输入每天的周份额。
          </p>
          <p>
            一周份额相当于同套餐单号完整周额度。每个账号按近一天两窗同时正增至少 3
            段的小时数据估算消耗比例。有效 5H
            份数优先用双窗消耗比约束，缺配对时参考美元估值。供需预测在配对不足时仍保留已知的 5H
            阻塞，但可能漏掉新的短时缺口。闲置推算只用于余量展示。
          </p>
          <p>
            账号数按当前情景的日需求乘 7，再除以目标利用率向上取整。未考虑并发与峰值。模型情景按等量
            Token 在各窗消耗的百分点换算，需求和缺口都以近期组合的周份额为单位。API
            金额独立估算，不决定消耗速度。
          </p>
        </div>
      </template>
    </div></ZCard
  >
</template>
<style scoped>
.outlook {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto minmax(240px, 35%);
  gap: 12px 24px;
  padding: 4px 0 12px;
  border-bottom: 1px solid var(--edge);
  align-items: center;
  overflow-wrap: anywhere;
}
.verdict,
.recovery,
.demand {
  display: grid;
  gap: 4px;
  min-width: 0;
  justify-items: start;
}
.verdict strong {
  margin: 0;
}
.recovery b,
.demand b {
  font-size: 17px;
}
.demand {
  grid-column: 3;
  justify-items: stretch;
}
.demand .track {
  height: 7px;
}
.demand .track i {
  height: 100%;
  background: var(--teal);
}
.demand .track.shortage {
  background: var(--signal);
}
.confidence {
  gap: 4px 18px;
  overflow-wrap: anywhere;
}
.confidence:empty {
  display: none;
}
.outages {
  max-height: 220px;
  overflow: auto;
  padding: 6px 10px;
  background: var(--tint);
  border-radius: 8px;
}
.outages .line + .line {
  border-top: 1px solid var(--edge);
}
.cost-note small {
  display: block;
}
.limit-summary {
  padding: 12px 16px;
  gap: 10px;
  align-items: center;
}
.limit-summary strong {
  font-size: 20px;
}
@media (max-width: 960px) {
  .outlook {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .demand {
    grid-column: auto;
  }
  .outlook:has(.recovery) .demand {
    grid-column: 1/-1;
  }
}
@media (max-width: 680px) {
  .outlook {
    grid-template-columns: minmax(0, 1fr);
    gap: 10px;
  }
  .limit-summary {
    padding: 10px;
    grid-template-columns: minmax(0, 1fr);
  }
  .limit-summary div {
    grid-template-columns: 1fr auto;
    align-items: center;
  }
  .limit-summary div small:last-child {
    grid-column: 1/-1;
  }
  .limit-summary strong {
    font-size: 16px;
  }
}
</style>
