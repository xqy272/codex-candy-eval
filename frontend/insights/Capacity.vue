<script setup lang="ts">
import { ZCard, ZInputNumber, ZButton, ZTag } from '@codex-proxy/ui'
import { computed, ref } from 'vue'
import type { Limits } from './limits'
import { amount } from './economics'
import Timeline from './Timeline.vue'
import type { Usage } from './data'
import { forecast, label, num, planName, summarize, time, windows, type Account } from './metrics'
const props = defineProps<{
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
import { effectiveTotals } from './limits'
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
  if (
    !props.plan ||
    !week.samples ||
    week.covered.size !== props.rows.length ||
    week.sparse ||
    !week.total
  )
    return null
  return Math.ceil((7 * week.total) / target.value)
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
  ),
)
const risk = computed(() => projection.value.points.find((p) => p.gapAt !== null))
const last = computed(() => projection.value.points.at(-1))
const partial = computed(() => projection.value.included < projection.value.total)
const short = computed(() => props.horizon === 5 && projection.value.dual)
const caption = computed(() => {
  const q = projection.value
  if (props.mode === 'rhythm' && !q.requestCount) return '缺少完整的分时请求记录'
  if (!last.value)
    return props.mode === 'custom'
      ? '请检查每日周份额和可用余量'
      : q.included
        ? '未观测到正消耗'
        : '可用历史不足'
  if (risk.value) return '预计 ' + time(risk.value.gapAt) + ' 出现缺口'
  if (partial.value) return '仅能推算部分账号'
  if (q.sparse && props.mode !== 'custom') return '按已观测用量推算，暂未见缺口'
  return (
    (q.dual && short.value ? '双窗' : '周额度') +
    '预计可覆盖未来 ' +
    (props.horizon === 168 ? '7 天' : props.horizon + ' 小时')
  )
})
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
      <div v-if="plan" class="outlook">
        <div>
          <small
            >{{
              short ? '5H 与周窗' : projection.dual ? '前 5h 双窗，之后仅周窗' : '仅估算周额度'
            }}
            · {{ projection.included }} / {{ projection.total }} 个账号</small
          >
          <strong :class="{ warn: risk }"
            >{{ risk && partial ? '样本内 · ' : '' }}{{ caption }}</strong
          >
        </div>
        <span v-if="last && risk" class="warn">累计缺口 {{ num(last.gap) }} 周份额</span>
        <span v-else-if="last">期末周余量 {{ num(last.left) }} 份</span>
      </div>
      <div v-if="estimates.size && plan" class="limit-summary">
        <div>
          <small>预计当前可用</small><strong>{{ amount(effective.usd.value) }}</strong>
          <small>覆盖 {{ effective.usd.count }} / {{ effective.total }} 个启用账号</small>
        </div>
        <div>
          <small>有效 5H 余量</small
          ><strong>{{
            effective.shares.value == null ? '—' : num(effective.shares.value) + ' 份'
          }}</strong>
          <small>双窗取小 · {{ effective.shares.count }} 个账号</small>
        </div>
        <div>
          <small>预计周剩余</small><strong>{{ amount(effective.week.value) }}</strong>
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
          :stats="stats[short ? 1 : 0]"
          :projection="projection"
          :short="short"
          :end="end"
          :horizon="horizon"
          @show="(ids, t) => emit('show', ids, t)"
        />
        <div v-if="detail" class="line notes">
          <small>斜纹为缺测 · 绿虚线为{{ short ? '5H' : '周' }}重置 · 橙色为缺口</small>
          <small v-if="projection.sparse && mode !== 'custom'" class="warn"
            >{{ projection.sparse }} 个账号观测不足 12h，{{
              mode === 'observed' ? '外推可能偏高' : '消耗可能低估'
            }}</small
          >
        </div>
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
          <b v-if="sizing">按近 24 小时用量折算约需 {{ sizing }} 个 {{ planName(plan) }} 账号</b
          ><span v-else>观测不足，暂不估算所需账号数</span>
        </div>
        <ZButton
          v-if="detail"
          class="basis"
          size="small"
          variant="text"
          :aria-expanded="basis"
          @click="basis = !basis"
          >{{ basis ? '收起依据' : '预测依据与覆盖' }}</ZButton
        >
        <div v-if="detail && basis" class="stack">
          <p>
            左侧用独立刻度表示已观测的小时增量。右侧只推算纳入账号，按周重置先后消耗。每个窗口仅计最近一次已知重置，重置后需新观测确认。周份额等于同档单号完整周额度。
          </p>
          <p>
            常态取过去一天的可观测增量除以 24，忙时用峰值小时，两者及按请求分布至少需要 3
            段有效周增量。按请求分布沿用同组账号过去 24
            小时的请求占比分配各小时需求，跨天重复。按观测速率至少需要 1
            小时同套餐增量。自定义输入每天的周份额。
          </p>
          <p>
            账号数按近 24 小时已观测周消耗乘
            7，再除以目标利用率并向上取整。包含共享用量，未模拟并发和 5H
            峰值。闲置推算只计入余量展示。 双窗需要每个账号两窗均满足条件，且至少 3
            段同时正增。短窗只约束前 5
            小时。仅周窗时，短期受限可能更早出现。不同档位、不同窗口分别计算。
          </p>
        </div>
      </template>
    </div></ZCard
  >
</template>
