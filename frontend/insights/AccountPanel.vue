<script setup lang="ts">
import { ZButton, ZSegmented, ZTag } from '@codex-proxy/ui'
import { computed, ref, watch } from 'vue'
import { num, planName, time, windows, label, type Account } from './metrics'
import type { Limit } from './limits'
import { amount } from './economics'
import type { Profile } from './portfolio'
import type { Result } from './refresh'
import { readDelivery, historyRows } from './reports'
import Lifespan from './Lifespan.vue'
import { replacementOptions, historicalName, type LifeReport } from './lifespan'
const props = defineProps<{
  a: Account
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
const origins = ref<ReturnType<typeof replacementOptions>>()
const originError = ref(false)
async function loadOrigins() {
  originError.value = false
  try {
    const rows = await historyRows([], offset)
    const names = new Map(props.pool.map((a) => [a.row.id, a.row.name]))
    const historyNames = new Map(rows.map((r) => [r.id, historicalName(r)]))
    origins.value = replacementOptions(
      rows.map((r) => (names.has(r.id) ? { ...r, archived: false } : r)),
      props.a.row.id,
      (id) => names.get(id) ?? historyNames.get(id) ?? id.slice(-6),
    )
  } catch {
    originError.value = true
  }
}
const offset = -new Date().getTimezoneOffset()
async function delivery() {
  const id = props.a.row.id
  failed.value = false
  loading.value = true
  try {
    entry.value = (await readDelivery([id], offset, false))[0]
    if (!entry.value.purchase?.replaces) void loadOrigins()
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
    <div v-show="tab === '概况'" class="overview">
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
            最近请求<b>{{ time(profile.last) }}</b>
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
    <div v-if="tab === '技术信息'" class="stack">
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
      <div v-for="k in windows" :key="k" class="quota-card">
        <b>{{ label[k] }}</b>
        <small v-for="(w, i) in a[k].raw" :key="i"
          >{{ w.key }} · {{ w.window_seconds }} 秒 · 已用 {{ w.used_percent ?? '未知' }}%
          {{ w.limit_reached ? '受限' : '' }} · {{ time(w.reset_at_ms) }}</small
        >
        <small v-if="a[k].history"
          >历史缺口 {{ a[k].history?.gaps }} · 回退 {{ a[k].history?.rollbacks }} · 24h 增量
          {{
            a[k].history?.increases.length
              ? num(a[k].history!.increases.reduce((sum, v) => sum + v[1], 0)) + ' 个百分点'
              : '未知'
          }}
          {{ a[k].history?.readIncomplete ? '· 读取不完整' : '' }}
          <template v-if="a[k].history?.mergedResets">
            · 合并重置偏移 {{ a[k].history?.mergedResets }} 次</template
          >
          <template v-if="a[k].history?.omittedIncreases">
            · 省略较早小时分组 {{ a[k].history?.omittedIncreases }} 段</template
          >
          <template v-if="a[k].history?.omittedEnds">
            · 省略较早周期 {{ a[k].history?.omittedEnds }} 个</template
          ></small
        >
      </div>
    </div>
    <div v-show="tab === '采购与交付'">
      <p v-if="loading">正在读取交付记录…</p>
      <ZButton v-else-if="failed" @click="delivery">读取失败，重试</ZButton>
      <Lifespan
        v-else-if="entry"
        :initial="entry"
        :origins="origins"
        @origin-updated="loadOrigins"
        @updated="entry = $event"
        @busy="lock"
      />
      <ZButton v-if="originError" variant="link" @click="loadOrigins">重新读取补号候选</ZButton>
    </div>
  </article>
</template>
<style scoped>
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
