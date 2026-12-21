<script setup lang="ts">
import { computed, shallowRef, ref, watch } from 'vue'
import { ZButton, ZCard, ZTag } from '@codex-proxy/ui'
import { Activity, Wallet, ChartNoAxesCombined, Gauge, ArrowUpRight } from '@lucide/vue'
import InfoDialog from './InfoDialog.vue'
import { reasonLabels, amount, economics, factor, pct, type Report } from './economics'
import { ScopeError } from './data'
import { num, time, type Account } from './metrics'
import { costs, recomputation, purchaseRevision } from './reports'
const props = defineProps<{
  scope?: string
  accounts: Account[]
  clientKey: string
  end: number
  loading: boolean
  error: string
  partial: boolean
  days?: 1 | 7 | '5h'
}>()
const emit = defineEmits<{ open: [target: '趋势' | '成本与收支' | '共享影响' | '设置'] }>()
const result = shallowRef<Report>()
const issue = ref('')
const updating = ref(false)
const ids = computed(() => props.accounts.map((a) => a.row.id).sort())
const days = computed(() => props.days ?? 1)
const scope = computed(() =>
  JSON.stringify([props.scope, props.clientKey, ids.value, props.partial, days.value]),
)
watch(
  [scope, () => props.end, () => props.loading, () => props.error, recomputation, purchaseRevision],
  async ([key], previous, cleanup) => {
    let stale = false
    cleanup(() => {
      stale = true
    })
    updating.value = false
    if (key !== previous?.[0] || props.error || !props.end || !ids.value.length) {
      result.value = undefined
      issue.value = ''
    }
    if (!props.end || props.loading || props.error || !ids.value.length) return
    if (ids.value.length > 1000) {
      issue.value = '请筛选到 1,000 个账号以内查看订阅统计'
      return
    }
    updating.value = true
    try {
      const r = await costs(ids.value, props.clientKey, props.end, days.value)
      if (stale) return
      if (!Array.isArray(r.groups) || !r.plans) throw Error()
      result.value = r
      issue.value = ''
    } catch (e) {
      if (stale) return
      if (e instanceof ScopeError) result.value = undefined
      issue.value = result.value ? '订阅统计更新失败' : '订阅统计暂不可用'
    } finally {
      if (!stale) updating.value = false
    }
  },
  { immediate: true },
)
const totals = computed(() =>
  result.value ? economics(result.value, !!props.clientKey || props.partial) : null,
)
const traffic = computed(() => result.value?.traffic)
const bars = computed(() => {
  const counts = Array.from(
    { length: days.value === '5h' ? 5 : days.value === 7 ? 7 : 24 },
    (_, i) => result.value?.hourly?.[i]?.requests ?? 0,
  )
  const peak = Math.max(1, ...counts)
  return counts.map((n) => n / peak)
})
const incomplete = computed(
  () => props.partial || result.value?.partial || result.value?.missingProfiles,
)
</script>
<template>
  <div v-if="updating && !result && !issue" aria-label="正在读取使用与成本" class="pulse stack">
    <div class="pulse-grid">
      <ZCard v-for="n in 4" :key="n" padding="compact"
        ><div class="tile"><span>正在读取…</span><strong>—</strong><span>　</span></div></ZCard
      >
    </div>
  </div>
  <div v-if="issue && !totals?.accounts.length" class="line">
    <span class="warn">{{ issue }}</span>
  </div>
  <section v-if="result && totals?.accounts.length" class="stack pulse" aria-label="使用与成本">
    <div
      class="line"
      v-if="
        issue ||
        loading ||
        updating ||
        result.end !== end ||
        incomplete ||
        totals.accounts.length !== accounts.length
      "
    >
      <small class="pulse-sync" aria-live="polite" :class="{ warn: issue }">
        {{ issue || (loading || updating ? '同步中' : '截至') }} {{ time(result.end) }} ·
        {{ totals.accounts.length }} 个订阅账号
      </small>
      <ZTag v-if="incomplete" type="warning">部分数据</ZTag>
    </div>
    <div class="pulse-grid">
      <ZCard padding="compact"
        ><div class="tile">
          <div class="line">
            <span
              ><Activity :size="17" />请求量 · 近
              {{ days === '5h' ? '5 小时' : days === 7 ? '7 天' : '24 小时' }}</span
            ><svg
              v-if="traffic?.requests"
              viewBox="0 0 96 22"
              width="92"
              height="22"
              aria-label="所选时段请求分布"
            >
              <rect
                v-for="(h, i) in bars"
                :key="i"
                :x="(i * 96) / bars.length"
                :y="22 - h * 22"
                :width="96 / bars.length - 1"
                :height="h * 22"
                rx="1"
                fill="currentColor"
              />
            </svg>
          </div>
          <strong>{{ traffic ? num(traffic.requests) : '—' }}</strong>
          <div class="line">
            <span
              >成功率
              {{ pct(traffic?.requests ? (100 * traffic.success) / traffic.requests : null) }}</span
            ><ZButton variant="link" @click="emit('open', '趋势')"
              >查看趋势<ArrowUpRight :size="14"
            /></ZButton>
          </div></div
      ></ZCard>
      <ZCard padding="compact"
        ><div class="tile">
          <span><Gauge :size="17" />输出速度</span>
          <strong>{{ traffic?.speed != null ? num(traffic.speed) : '—' }} <em>tok/s</em></strong>
          <span
            >缓存 {{ pct(traffic?.cache ?? null) }} · P95
            {{ traffic?.p95 != null ? num(traffic.p95 / 1000) + ' s' : '—' }}</span
          >
        </div></ZCard
      >
      <ZCard padding="compact"
        ><div class="tile">
          <div class="line">
            <span><ChartNoAxesCombined :size="17" />API 等价值</span>
            <InfoDialog
              :title="
                totals.pricedOnly
                  ? '未计价 ' + num(totals.all.count - totals.all.priced) + ' 条'
                  : result.estimatedBefore || totals.all.fallback
                    ? '含估算'
                    : '计价详情'
              "
            >
              <p>
                {{ time(result.start) }} — {{ time(result.end) }} ·
                {{ totals.accounts.length }} 个订阅账号
              </p>
              <p>
                已计价 {{ num(totals.all.priced) }} /
                {{ num(totals.all.count) }} 条用量。请求量包含没有结算用量的请求，未计价用量不计入
                API 等价值和共享占比。
              </p>
              <p v-if="totals.pricedOnly || totals.knownCredit">
                倍率和共享占比按可见的已计价用量计算，净支出仅扣已知补贴。
              </p>
              <div class="line" v-for="(n, reason) in result.reasons" :key="reason">
                <span>{{ reasonLabels[reason] || reason }}</span
                ><b>{{ n }} 条</b>
              </div>
            </InfoDialog>
          </div>
          <strong>{{ amount(totals.all.priced ? totals.all.reference : null) }}</strong>
          <ZButton variant="link" @click="emit('open', '共享影响')"
            >{{
              totals.visible.shared === null
                ? '查看成本与收支'
                : (totals.pricedOnly ? '已计价共享占比 ' : '共享占比 ') +
                  pct(totals.visible.shared)
            }}<ArrowUpRight :size="14"
          /></ZButton></div
      ></ZCard>
      <ZCard padding="compact"
        ><div class="tile highlight">
          <span
            ><Wallet :size="17" />{{
              clientKey
                ? '共享补贴'
                : totals.net === null &&
                    totals.estimatedNet === null &&
                    (totals.cost ?? totals.knownCost) !== null
                  ? '已知期间成本'
                  : result.visibleHistory || totals.estimatedNet !== null
                    ? '估算净支出'
                    : '个人净支出'
            }}</span
          >
          <strong>{{
            amount(
              clientKey
                ? totals.revenueReady
                  ? totals.all.revenue
                  : null
                : (totals.net ?? totals.estimatedNet ?? totals.cost ?? totals.knownCost),
              '¥',
            )
          }}</strong>
          <small v-if="!clientKey && (totals.net ?? totals.estimatedNet) !== null">{{
            days === '5h'
              ? '近 5 小时合计'
              : days === 7
                ? '日均 ' + amount((totals.net ?? totals.estimatedNet!) / 7, '¥')
                : '近 24 小时合计'
          }}</small>
          <ZButton
            v-if="result.version === null && !clientKey"
            variant="link"
            @click="emit('open', '设置')"
            >设置采购价<ArrowUpRight :size="14"
          /></ZButton>
          <ZButton v-else variant="link" @click="emit('open', '成本与收支')"
            >{{
              !clientKey && result.retiredGap
                ? '历史采购缺少价格或日期'
                : totals.visible.rate !== null
                  ? '自用倍率 ' + (totals.estimatedRate ? '≈' : '') + factor(totals.visible.rate)
                  : !clientKey && totals.visible.net === null && totals.cost !== null
                    ? '共享补贴待核对'
                    : !clientKey && totals.cost === null && totals.knownCost !== null
                      ? '已知成本 ' + amount(totals.knownCost, '¥')
                      : '查看成本与收支'
            }}<ArrowUpRight :size="14"
          /></ZButton></div
      ></ZCard>
    </div>
  </section>
</template>
