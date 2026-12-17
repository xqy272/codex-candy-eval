<script setup lang="ts">
import { ref, computed, watch } from 'vue'
import { ZButton, ZDatePicker, ZInputNumber, ZCheckbox } from '@codex-proxy/ui'
import { num, planName } from './metrics'
import { amount } from './economics'
import {
  type LifeReport,
  type Purchase,
  type Charge,
  lifeStats,
  newPurchase,
  invested,
  ordinal,
  dateText,
} from './lifespan'
import { post } from './data'
import { updateDelivery } from './reports'
import Paged from './Paged.vue'
const props = defineProps<{ initial: LifeReport }>()
const emit = defineEmits<{ updated: [value: LifeReport]; busy: [value: boolean] }>()
const report = ref(props.initial)
const stats = computed(() => lifeStats(report.value))
const draft = ref<Purchase>()
const priceDays = ref(0)
const from = ref(''),
  to = ref<string | null>(null),
  closed = ref(false)
const loading = ref(false),
  saving = ref(false),
  uncertain = ref(false)
const message = ref(''),
  error = ref('')
const offset = -new Date().getTimezoneOffset()
const expected = ref<number | null>(null)
const cost = (v: number | null) => amount(v, '¥')
const stamp = (v: number | null) =>
  v === null
    ? '—'
    : new Date(v + report.value.offset * 60000).toISOString().slice(0, 16).replace('T', ' ')
watch(
  () => props.initial,
  (r) => {
    if (r.id !== report.value.id) {
      draft.value = undefined
      error.value = message.value = ''
      uncertain.value = false
    }
    if (!draft.value) report.value = r
  },
)
watch(
  () => saving.value || loading.value,
  (v) => emit('busy', v),
)
async function reload() {
  const id = report.value.id
  loading.value = true
  error.value = ''
  try {
    const value = await post<LifeReport>('lifespan', { id, offset })
    if (value.id !== id || !Array.isArray(value.cycles)) throw Error()
    if (props.initial.id !== id) return
    updateDelivery(id, offset, value)
    report.value = value
    draft.value = undefined
    uncertain.value = false
    emit('updated', value)
  } catch {
    error.value = '读取失败，请重新读取后核对。'
  } finally {
    loading.value = false
  }
}
function edit() {
  const r = report.value
  expected.value = r.version
  draft.value = newPurchase(r)
  from.value = dateText(draft.value.start)
  to.value = draft.value.last == null ? null : dateText(draft.value.last)
  closed.value = !!to.value
  priceDays.value = draft.value.days ?? 0
  message.value = ''
}
function append(kind: Charge['kind']) {
  if (!draft.value) edit()
  const charges = draft.value?.charges
  if (!charges || charges.length >= 48) return
  charges.push({
    kind,
    day: closed.value && to.value ? ordinal(to.value) : report.value.today,
    amount: 0,
  })
}
function toggleEnd(v: boolean) {
  closed.value = v
  to.value = v ? to.value || dateText(report.value.today) : null
}
function setChargeDate(charge: Charge, value: unknown) {
  charge.day = typeof value === 'string' ? ordinal(value) : NaN
}
function validMoney(n: number) {
  return Number.isFinite(n) && n >= 0 && n <= 1000000
}
const problem = computed(() => {
  const p = draft.value
  if (!p) return ''
  const start = ordinal(from.value)
  const end = closed.value && to.value ? ordinal(to.value) : report.value.today
  if (!Number.isInteger(start) || start < 1 || start > report.value.today)
    return '请选择有效的开始日。'
  if (
    closed.value &&
    (!to.value || !Number.isInteger(end) || end < start || end > report.value.today)
  )
    return '最后有效日需在开始日与今天之间。'
  if (!validMoney(p.price) || !validMoney(p.cardCost)) return '请核对采购价与卡费。'
  if (!p.cards && p.cardCost) return '请填写已用重置卡张数。'
  if (p.charges?.some((c) => !Number.isInteger(c.day) || c.day < start || c.day > end))
    return '追加费用日期需在登记时段内。'
  if (p.charges?.some((c) => !validMoney(c.amount) || !c.amount)) return '请填写每笔追加费用。'
  return ''
})
async function save() {
  if (!draft.value || problem.value || saving.value || loading.value || uncertain.value) return
  const id = report.value.id
  const purchase = {
    ...draft.value,
    start: ordinal(from.value),
    last: closed.value && to.value ? ordinal(to.value) : null,
    days: priceDays.value || null,
    grace: priceDays.value ? draft.value.grace : 0,
  }
  saving.value = true
  try {
    const result = await post<{ saved: number }>('lifespan', {
      id,
      offset,
      version: expected.value,
      purchase,
    })
    if (!result.saved) throw Error()
    updateDelivery(id, offset)
    if (props.initial.id !== id) return
    draft.value = undefined
    message.value = '已保存账号周期'
    await reload()
  } catch {
    updateDelivery(id, offset)
    if (props.initial.id === id) {
      uncertain.value = true
      message.value = '未确认保存，已保留输入。请重新读取核对，避免重复登记。'
    }
  } finally {
    saving.value = false
  }
}
</script>
<template>
  <div class="life stack">
    <div class="line">
      <div>
        <strong>{{
          !report.purchase ? '自动观测' : report.purchase.last != null ? '已确认结束' : '持续统计中'
        }}</strong>
        <small
          >{{
            report.purchase
              ? dateText(report.purchase.start)
              : stats.start !== null
                ? dateText(stats.start)
                : '暂无成功记录'
          }}
          {{
            report.purchase
              ? '至 ' + (report.purchase.last != null ? dateText(report.purchase.last) : '今天')
              : '· 近 45 天内'
          }}</small
        >
      </div>
      <div class="controls" v-if="!draft && !error">
        <ZButton
          v-if="report.purchase && !report.purchase.last"
          :disabled="loading"
          @click="append('renewal')"
          >追加续费</ZButton
        >
        <ZButton type="primary" :disabled="loading" @click="edit">{{
          report.purchase ? '编辑周期' : '登记周期'
        }}</ZButton>
      </div>
    </div>
    <div class="line" v-if="error || message || loading" aria-live="polite">
      <span :class="{ warn: error || uncertain }">{{
        error || (loading ? '正在更新…' : message)
      }}</span>
      <ZButton v-if="error || uncertain" :disabled="loading" @click="reload">重新读取</ZButton>
    </div>
    <section v-if="draft" class="purchase stack" :inert="saving || loading">
      <div class="fields">
        <div>
          <small>实付采购价 · 元</small
          ><ZInputNumber
            aria-label="实付采购价"
            v-model="draft.price"
            :min="0"
            :max="1000000"
            :precision="2"
          />
        </div>
        <div>
          <small>开始使用日</small
          ><ZDatePicker aria-label="开始使用日" value-format="YYYY-MM-DD" v-model="from" />
        </div>
      </div>
      <small v-if="!report.purchase"
        >开始日默认取{{
          stats.start === null ? '今天' : '首次成功日'
        }}，可按购入日期修正。未确认结束时持续统计。</small
      >
      <div class="line">
        <ZCheckbox :model-value="closed" @update:model-value="toggleEnd"
          ><template #label>已确认结束</template></ZCheckbox
        >
        <div v-if="closed">
          <small>最后有效日（含当天）</small
          ><ZDatePicker aria-label="最后有效日" value-format="YYYY-MM-DD" v-model="to" />
        </div>
      </div>
      <details>
        <summary>更多登记选项</summary>
        <div class="fields">
          <div>
            <small>约定天数 · 0 表示未知</small
            ><ZInputNumber
              aria-label="约定天数"
              v-model="priceDays"
              :min="0"
              :max="3660"
              :precision="0"
            />
          </div>
          <div v-if="priceDays">
            <small>挽留期 · 天</small
            ><ZInputNumber
              aria-label="挽留期"
              v-model="draft.grace"
              :min="0"
              :max="366"
              :precision="0"
            />
          </div>
          <div>
            <small>已用重置卡 · 张</small
            ><ZInputNumber
              aria-label="已用重置卡"
              v-model="draft.cards"
              :min="0"
              :max="65535"
              :precision="0"
            />
          </div>
          <div>
            <small>重置卡总费用 · 元</small
            ><ZInputNumber
              aria-label="重置卡总费用"
              v-model="draft.cardCost"
              :min="0"
              :max="1000000"
              :precision="2"
            />
          </div>
        </div>
        <small>已在下方逐笔登记的重置卡，无需再计入此处的历史合计。</small>
      </details>
      <div class="controls">
        <ZButton
          size="small"
          :disabled="(draft.charges?.length ?? 0) >= 48"
          @click="append('renewal')"
          >追加续费</ZButton
        >
        <ZButton size="small" :disabled="(draft.charges?.length ?? 0) >= 48" @click="append('card')"
          >追加重置卡</ZButton
        >
        <small v-if="draft.charges?.length">{{ draft.charges.length }} / 48 笔</small>
      </div>
      <div v-for="(c, i) in draft.charges" :key="i" class="fields extra">
        <div>
          <small>{{ c.kind === 'renewal' ? '续费' : '重置卡' }}日期</small>
          <ZDatePicker
            :aria-label="'费用日期 ' + (i + 1)"
            value-format="YYYY-MM-DD"
            :model-value="Number.isFinite(c.day) ? dateText(c.day) : ''"
            @update:model-value="setChargeDate(c, $event)"
          />
        </div>
        <div>
          <small>金额 · 元</small
          ><ZInputNumber
            :aria-label="'追加金额 ' + (i + 1)"
            v-model="c.amount"
            :min="0"
            :max="1000000"
            :precision="2"
          />
        </div>
        <ZButton
          variant="link"
          :aria-label="'移除费用 ' + (i + 1)"
          @click="draft.charges?.splice(i, 1)"
          >移除</ZButton
        >
      </div>
      <div class="line">
        <small v-if="problem" class="warn">{{ problem }}</small
        ><b v-else>累计投入 {{ cost(invested(draft)) }}</b>
        <div class="controls">
          <ZButton v-if="!uncertain" @click="draft = undefined">取消</ZButton
          ><ZButton type="primary" :disabled="uncertain || loading" :loading="saving" @click="save"
            >保存账号周期</ZButton
          >
        </div>
      </div>
    </section>
    <template v-else-if="!error">
      <div class="summary">
        <div>
          <small>{{ report.purchase ? '累计投入' : '单次采购估算' }}</small
          ><strong>{{ cost(stats.work) }}</strong>
        </div>
        <div>
          <small>交付价值 · 现价 API</small
          ><strong>{{ report.priced ? amount(report.reference ?? null) : '—' }}</strong
          ><small>已计价 {{ num(report.priced ?? 0) }} / {{ num(report.usage) }} 条</small>
        </div>
        <div>
          <small>{{
            report.purchase
              ? report.purchase.last != null
                ? '日历日均支出'
                : '截至今日日均支出'
              : '观测日均估算'
          }}</small
          ><strong>{{ cost(stats.calendarCost) }}</strong
          ><small>含空闲日</small>
        </div>
      </div>
      <small v-if="report.purchase"
        >首笔 {{ cost(report.purchase.price) }} · 历史卡费 {{ cost(report.purchase.cardCost) }} ·
        追加费用 {{ report.purchase.charges?.length ?? 0 }} 笔
        <template v-if="stats.deadline !== null">
          · 首期约定含挽留至 {{ dateText(stats.deadline) }}</template
        >
      </small>
      <details v-if="report.purchase?.charges?.length">
        <summary>追加费用明细</summary>
        <div class="line" v-for="(c, i) in report.purchase.charges" :key="i">
          <span>{{ dateText(c.day) }} · {{ c.kind === 'renewal' ? '续费' : '重置卡' }}</span
          ><b>{{ cost(c.amount) }}</b>
        </div>
      </details>
    </template>
    <small class="warn" v-if="report.partial || report.quotaPartial || report.truncated"
      >仅展示已读部分。{{ report.truncated ? '周期超过 366 天，仅读取最后 366 天。' : ''
      }}{{ report.partial ? '用量未读完。' : ''
      }}{{ report.quotaPartial ? '额度历史未读完。' : '' }}</small
    >
    <section v-if="!draft && !error" class="facts">
      <div>
        <small>{{ report.purchase ? '登记跨度' : '观测跨度' }}</small
        ><b>{{ stats.elapsed === null ? '—' : stats.elapsed + ' 天' }}</b>
      </div>
      <div>
        <small>活跃天数</small><b>{{ report.active }} 天</b>
      </div>
      <div>
        <small>成功请求</small><b>{{ num(report.success) }} / {{ num(report.requests) }}</b>
      </div>
      <div>
        <small>累计周额度</small
        ><b>{{ stats.shares === null ? '—' : num(stats.shares) + ' 份' }}</b>
      </div>
      <div>
        <small>每活跃日</small><b>{{ cost(stats.activeCost) }}</b>
      </div>
      <div>
        <small>每份周额度</small><b>{{ cost(stats.shareCost) }}</b>
      </div>
      <div>
        <small>CPR 记录金额</small><b>{{ report.known ? amount(report.usd) : '—' }}</b
        ><small>{{ report.known }} / {{ report.usage }} 条</small>
      </div>
      <div>
        <small>每 $1 记录金额</small><b>{{ amount(stats.perUSD, '¥', 4) }}</b>
      </div>
    </section>
    <details v-if="!draft && !error">
      <summary>用量与周额度明细</summary>
      <div class="stack">
        <small>首次成功 {{ stamp(report.first) }} · 末次成功 {{ stamp(report.last) }}</small>
        <small
          >输入 {{ report.tokens ? num(report.input) : '—' }} · 输出
          {{ report.tokens ? num(report.output) : '—' }} Token · 完整 {{ report.tokens }} /
          {{ report.usage }} 条</small
        >
        <small
          >提前变更 {{ report.early }} 次 · 读数回退 {{ report.rollbacks }} 次
          <template v-if="stats.utilization !== null">
            · 已结束 {{ report.finished?.length }} 周，利用率至少
            {{ num(stats.utilization) }}%</template
          ></small
        >
        <Paged :items="[...report.cycles].reverse()" label="周额度明细" v-slot="{ rows }">
          <div class="line" v-for="c in rows" :key="c.reset + '-' + c.plan">
            <span>{{ stamp(c.reset) }} · {{ planName(c.plan) }}</span
            ><b>{{ num(c.points) }} 个百分点</b>
          </div>
        </Paged>
      </div>
    </details>
  </div>
</template>
<style scoped>
.life {
  container-type: inline-size;
  overflow-wrap: anywhere;
  font-variant-numeric: tabular-nums;
}
.life small {
  display: block;
  margin: 0;
  font-size: 13px;
  color: var(--muted);
}
.life .warn {
  color: var(--signal);
}
.summary,
.facts,
.fields {
  display: grid;
  gap: 14px;
  grid-template-columns: repeat(3, minmax(0, 1fr));
}
.summary,
.purchase {
  background: var(--tint);
  padding: 16px;
  border-radius: 12px;
}
.summary strong {
  font-size: 1.35rem;
  display: block;
  margin: 4px 0;
}
.summary > div:first-child strong {
  color: var(--accent);
}
.facts {
  grid-template-columns: repeat(4, minmax(0, 1fr));
  padding: 0 4px;
}
.fields {
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 175px), 1fr));
  align-items: end;
}
.fields > * {
  min-width: 0;
}
.fields small {
  margin-bottom: 6px;
}
.fields :deep(.z-input-number),
.fields :deep(.z-date-picker) {
  max-width: 100%;
}
.extra {
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto;
}
details {
  border-top: 1px solid var(--edge);
  padding-top: 10px;
}
summary {
  cursor: pointer;
  color: var(--accent);
  font-weight: 500;
}
details[open] > summary {
  margin-bottom: 12px;
}
@container (max-width:570px) {
  .summary,
  .facts {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .extra {
    grid-template-columns: minmax(0, 1fr);
  }
  .summary strong {
    font-size: 1rem;
  }
}
@container (max-width:360px) {
  .summary {
    grid-template-columns: minmax(0, 1fr);
  }
  .purchase {
    padding: 10px;
  }
  .fields :deep(*) {
    max-width: 100%;
  }
}
</style>
