<script setup lang="ts">
import { ZButton, ZSegmented, ZTag } from '@codex-proxy/ui'
import { computed, ref, watch } from 'vue'
import { num, planName, time, windows, label, type Account } from './metrics'
import type { Limit } from './limits'
import { amount } from './economics'
import { series, type Profile } from './portfolio'
import type { Usage } from './data'
import HourCells from './HourCells.vue'
import type { Result } from './refresh'
import { readDelivery, historyRows } from './reports'
import Lifespan from './Lifespan.vue'
import { replacementOptions, historicalName, type LifeReport } from './lifespan'
const props = defineProps<{
  a: Account
  usage?: Usage
  span: number
  end: number
  finance?: { cost: number | null; net: number | null; revenue: number | null }
  pool: Account[]
  profile?: Profile
  estimate?: Limit
  reason: string
  receipt?: Result
  multi: boolean
  disabled: boolean
  scoped: boolean
  source: string
  rate: string
  stamp: (v: number | null) => string
}>()
const bars = computed(() => series(props.a, 'requests', props.end, props.usage, props.span))
const count = computed(() => bars.value.reduce((n, c) => n + (c.value ?? 0), 0))
const peak = computed(() => Math.max(...bars.value.map((c) => c.value ?? 0), 1))
const anomalies = computed(() =>
  windows.flatMap((k) => {
    const w = props.a[k],
      h = w.history
    const results: string[] = []
    if (w.reason) results.push(w.reason)
    if (h?.readIncomplete || h?.partial) results.push('历史不完整')
    if (h?.gaps) results.push('缺口 ' + h.gaps)
    if (h?.rollbacks) results.push('回退 ' + h.rollbacks)
    if (h?.mergedResets) results.push('合并重置偏移 ' + h.mergedResets)
    if (h?.omittedIncreases) results.push('省略增量 ' + h.omittedIncreases)
    if (h?.omittedEnds) results.push('省略周期 ' + h.omittedEnds)
    return results.length ? [label[k] + ' · ' + results.join(' · ')] : []
  }),
)
const emit = defineEmits<{ query: []; busy: [boolean]; open: [] }>()
const tab = ref('概况'),
  saving = ref(false),
  loading = ref(false),
  failed = ref(false)
const canRegister = computed(
  () =>
    !props.scoped &&
    props.a.row.profile?.auth === 'oauth' &&
    !['', 'free', 'unknown'].includes(props.a.row.profile.plan?.trim().toLowerCase() || ''),
)
const sections = computed(() =>
  ['概况', ...(canRegister.value ? ['采购与交付'] : []), '技术信息'].map((value) => ({
    label: value,
    value,
    disabled: saving.value,
  })),
)
const entry = ref<LifeReport>()
async function loadOrigins() {
  const rows = await historyRows([], offset)
  const names = new Map(props.pool.map((a) => [a.row.id, a.row.name]))
  const historyNames = new Map(rows.map((r) => [r.id, historicalName(r)]))
  return replacementOptions(
    rows.map((r) => (names.has(r.id) ? { ...r, archived: false } : r)),
    props.a.row.id,
    (id) => names.get(id) ?? historyNames.get(id) ?? id.slice(-6),
  )
}
const offset = -new Date().getTimezoneOffset()
async function delivery() {
  const id = props.a.row.id
  failed.value = false
  loading.value = true
  try {
    entry.value = (await readDelivery([id], offset, false))[0]
  } catch {
    failed.value = true
  } finally {
    loading.value = false
  }
}
watch(tab, (v) => {
  if (v === '采购与交付' && !entry.value && !loading.value) void delivery()
})
function lock(v: boolean) {
  saving.value = v
  emit('busy', v)
}
</script>
<template>
  <article class="account-detail stack">
    <div class="person">
      <h3>{{ profile?.name || a.row.id }}</h3>
      <div class="controls">
        <ZTag size="small">{{ a.classified ? planName(a.plan) : a.planReason }}</ZTag>
        <span :class="{ warn: a.state !== '有余量' }">{{ reason }}</span>
        <ZButton v-if="multi" variant="link" size="small" @click="emit('open')">查看详情</ZButton>
      </div>
    </div>
    <p v-if="a.row.retained" class="warn">读取失败 · 旧值</p>
    <div v-if="receipt" class="receipt">
      <b>{{ stamp(receipt.at) }} · {{ receipt.outcome }}</b>
      <span>{{ receipt.reason }}</span>
      <small>当时快照 {{ stamp(receipt.before) }} → {{ stamp(receipt.observed) }}</small>
    </div>
    <ZSegmented v-if="!multi" v-model="tab" aria-label="账号详情" :options="sections" />
    <div v-if="tab === '概况'" class="overview">
      <section class="quota-card">
        <div class="line">
          <b v-if="estimate"
            >预计可用 {{ amount(estimate.available) }} <small>{{ estimate.reason }}</small></b
          >
          <small>观测 {{ time(a.row.quota?.observed) }}</small>
        </div>
        <div class="quota-row" v-for="k in ['short', 'week'] as const" :key="k">
          <b>{{ k === 'short' ? '5H' : '周' }}</b>
          <div>
            <strong>{{
              a[k].previous !== null
                ? '旧 ' + num(a[k].previous!) + '%'
                : a[k].reason || (a[k].reference ? '约 ' : '') + num(a[k].left!) + '% 剩余'
            }}</strong>
            <span class="track"><i :style="{ width: (a[k].left ?? 0) + '%' }"></i></span>
          </div>
          <span v-if="estimate && a[k].applies !== false" :title="estimate[k].source"
            >{{ estimate[k].missing ? '*' : '' }}{{ amount(estimate[k].used)
            }}<small>/ ≈{{ amount(estimate[k].full) }}</small></span
          >
          <span v-else>—</span>
          <span>{{ time(a[k].reset) }}<small>重置</small></span>
        </div>
        <div class="line" v-if="a.recovery">
          <small>预计恢复</small><b>{{ time(a.recovery) }}</b>
        </div>
      </section>
      <template v-if="!multi">
        <HourCells
          v-if="usage && profile"
          class="panel-spark"
          :p="profile"
          :cells="bars"
          :peak="peak"
          :end="end"
          unit=" 次"
          :interactive="false"
        >
          <div class="line">
            <span>近 {{ span }} 小时 · {{ usage.partial ? '已读 ' : '' }}{{ num(count) }} 次</span
            ><small>最近 {{ time(profile.last) }}</small>
          </div>
        </HourCells>
        <div v-if="profile && source" class="facts-grid">
          <div>
            请求 · 24h<b>{{ profile.requests ?? '—' }}</b>
          </div>
          <div>
            成功率<b>{{ profile.success == null ? '—' : num(profile.success) + '%' }}</b>
          </div>
          <div>
            缓存命中<b>{{ profile.hit == null ? '—' : num(profile.hit) + '%' }}</b>
          </div>
          <div>
            近 7 天周期<b>{{ profile.cycles ?? 0 }} 个</b>
          </div>
          <div>
            周增量 · 7 天<b>{{ profile.seven == null ? '—' : num(profile.seven) + ' pp' }}</b>
          </div>
          <div v-if="profile.cycles">
            周利用率<b>{{
              profile.utilization != null ? '≥ ' + num(profile.utilization) + '%' : '—'
            }}</b>
          </div>
        </div>
        <dl v-if="finance" class="spend" aria-label="近 24 小时收支">
          <div>
            <dt>成本 · 24h</dt>
            <dd>{{ amount(finance.cost, '¥') }}</dd>
          </div>
          <div>
            <dt>共享补贴</dt>
            <dd>{{ amount(finance.revenue, '¥') }}</dd>
          </div>
          <div>
            <dt>净支出</dt>
            <dd>{{ amount(finance.net, '¥') }}</dd>
          </div>
        </dl>
        <small v-if="rate" class="rate">{{ rate }}</small>
      </template>
      <details v-if="!multi" class="basis-panel">
        <summary>来源与估算依据</summary>
        <p v-if="source">请求来源 · {{ source }}</p>
        <p v-for="k in windows" :key="k">
          <b>{{ label[k] }}</b>
          <span v-if="estimate && a[k].applies !== false">
            · {{ estimate[k].missing ? '部分计价' : '已计价' }} · {{ estimate[k].source }}</span
          >
          <template v-if="a[k].reference">
            · {{ a[k].basis }} · 上次实测剩余 {{ num(a[k].observedLeft!) }}%
            <template v-if="a[k].deduction">
              · 按{{ a[k].deduction!.source }}扣减 {{ num(a[k].deduction!.points) }} 个百分点
              <template v-if="a[k].deduction!.error != null">
                · 平均误差 {{ num(a[k].deduction!.error!) }} 个百分点</template
              >
            </template>
          </template>
          <template v-else-if="a[k].previous !== null"> · {{ a[k].reason }}，旧值仅供回看</template>
        </p>
      </details>
      <ZButton
        v-if="!multi && a.row.enabled"
        size="small"
        :disabled="disabled"
        @click="emit('query')"
        >查询此号额度</ZButton
      >
    </div>
    <div v-if="tab === '技术信息'" class="technical">
      <dl class="metadata">
        <div>
          <dt>账号 ID</dt>
          <dd>{{ a.row.id }}</dd>
        </div>
        <div>
          <dt>分组</dt>
          <dd>{{ a.row.groups?.join('、') || '无' }}</dd>
        </div>
        <div>
          <dt>认证方式</dt>
          <dd>{{ a.row.profile?.auth || '未知' }} · {{ a.row.enabled ? '启用' : '停用' }}</dd>
        </div>
        <div>
          <dt>认证状态</dt>
          <dd>{{ a.row.profile?.state || '未知' }}</dd>
        </div>
        <div>
          <dt>宿主套餐</dt>
          <dd>{{ a.row.profile?.plan ? planName(a.row.profile.plan) : '未知' }}</dd>
        </div>
        <div>
          <dt>额度历史</dt>
          <dd>
            {{
              a.at
                ? planName(a.recorded) + ' · ' + time(a.at) + (a.current ? '' : ' · 历史记录')
                : '无套餐历史'
            }}
          </dd>
        </div>
        <div>
          <dt>CPR 快照</dt>
          <dd>{{ time(a.row.quota?.observed) }} {{ a.short.age }}</dd>
        </div>
      </dl>
      <section class="observations">
        <b>原始额度观测</b>
        <div class="sample muted">
          <span>窗口</span><span>标识</span><span>已用</span><span>重置时刻</span>
        </div>
        <template v-for="k in windows" :key="k">
          <div v-if="!a[k].raw.length" class="line">
            <span>{{ label[k] }}</span
            ><span>暂无读数</span>
          </div>
          <div class="sample" v-for="(w, i) in a[k].raw" :key="i">
            <span :title="(w.window_seconds ?? '—') + ' 秒'">{{ label[k] }}</span
            ><span>{{ w.key }}</span>
            <b :class="{ warn: w.limit_reached }"
              >{{ w.used_percent == null ? '—' : num(w.used_percent) + '%'
              }}{{ w.limit_reached ? ' 受限' : '' }}</b
            ><span>{{ time(w.reset_at_ms) }}</span>
          </div>
        </template>
      </section>
      <section class="issues">
        <b>异常与读数变化</b>
        <small v-if="!anomalies.length">{{ a.at ? '未见异常' : '暂无历史' }}</small>
        <small v-for="s in anomalies" :key="s" class="warn">{{ s }}</small>
        <details v-if="windows.some((k) => a[k].history)">
          <summary>近 24 小时增量与异常周期</summary>
          <template v-for="k in windows" :key="k">
            <div class="line">
              <span>{{ label[k] }}</span
              ><span>{{
                a[k].history?.increases.length
                  ? num(a[k].history!.increases.reduce((sum, v) => sum + v[1], 0)) + ' 个百分点'
                  : '暂无增量'
              }}</span>
            </div>
            <div v-for="(item, i) in a[k].history?.ends.filter((v) => v[4])" :key="i" class="line">
              <small>{{ time(item[0]) }}</small
              ><span>{{ item[4] }}</span>
            </div>
          </template>
        </details>
      </section>
    </div>
    <div v-show="tab === '采购与交付'">
      <p v-if="loading">正在读取交付记录…</p>
      <ZButton v-else-if="failed" @click="delivery">读取失败，重试</ZButton>
      <Lifespan
        v-else-if="entry"
        :initial="entry"
        :load-origins="loadOrigins"
        @updated="entry = $event"
        @busy="lock"
      />
    </div>
  </article>
</template>
<style scoped>
.panel-spark {
  --spark-height: 30px;
  font-size: 12px;
  color: var(--muted);
}
.spend {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px;
  padding: 10px;
  background: var(--tint);
  border-radius: 8px;
  margin: 0;
  font-size: 12px;
  color: var(--muted);
}
.spend dd {
  margin: 3px 0 0;
  font-weight: 600;
  color: var(--fg);
  font-size: 14px;
}
.spend div:last-child dd {
  color: var(--accent);
}
.technical,
.issues,
.observations {
  display: grid;
  gap: 7px;
  font-size: 13px;
  overflow-wrap: anywhere;
}
.technical {
  gap: 12px;
}
.technical small,
.sample {
  font-size: 12px;
}
.metadata dd {
  text-align: right;
}
.technical .metadata > div {
  padding: 6px 0;
}
.sample {
  display: grid;
  grid-template-columns: 0.7fr 1fr 0.9fr 1.25fr;
  gap: 6px;
  align-items: center;
}
.sample span:last-child {
  text-align: right;
}
.issues summary {
  cursor: pointer;
  color: var(--accent);
}
.metadata {
  margin: 0;
}
.metadata > div {
  display: grid;
  grid-template-columns: 6em 1fr;
  gap: 8px;
  border-bottom: 1px solid var(--edge);
  padding: 8px 0;
}
.metadata dt {
  color: var(--muted);
}
.metadata dd {
  margin: 0;
  min-width: 0;
  user-select: all;
}

.account-detail,
.overview {
  display: grid;
  gap: 10px;
  min-width: 0;
  font-variant-numeric: tabular-nums;
}
.person {
  display: flex;
  align-items: center;
  gap: 6px 10px;
  flex-wrap: wrap;
  justify-content: space-between;
  font-size: 12px;
}
.account-detail h3 {
  font-size: 15px;
  overflow-wrap: anywhere;
  line-height: 1.3;
}
.person .controls {
  gap: 6px;
}
.quota-card,
.receipt {
  background: var(--tint);
  padding: 10px 12px;
  border-radius: 10px;
  display: grid;
  gap: 9px;
}
.quota-card .line {
  font-size: 14px;
}
.quota-card small {
  font-size: 12px;
  color: var(--muted);
  font-weight: 400;
}
.quota-card b small {
  display: inline;
  margin-left: 6px;
}
.quota-row {
  display: grid;
  grid-template-columns: 26px 1fr 0.84fr 1fr;
  gap: 8px;
  align-items: center;
  font-size: 13px;
  line-height: 1.35;
}
.quota-row > span {
  text-align: right;
}
.quota-card .track {
  margin-top: 5px;
  height: 4px;
}
.track i {
  background: var(--teal);
  height: 100%;
}
.facts-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 10px 8px;
  padding: 4px 0;
  font-size: 12px;
  color: var(--muted);
}
.facts-grid b {
  display: block;
  font-weight: 600;
  color: var(--fg);
  font-size: 14px;
  margin-top: 2px;
}
.rate,
.basis-panel {
  font-size: 12px;
  color: var(--muted);
  line-height: 1.5;
}
.basis-panel summary {
  cursor: pointer;
  color: var(--accent);
}
.basis-panel p {
  margin: 5px 0;
}
@media (max-width: 430px) {
  .facts-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .quota-row {
    font-size: 12px;
    gap: 4px;
  }
}
</style>
