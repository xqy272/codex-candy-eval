<script setup lang="ts">
import { ref, computed, watch } from 'vue'
import { ZCard, ZButton, ZTag, ZDatePicker, ZInputNumber, ZTable } from '@codex-proxy/ui'
import { num, planName } from './metrics'
import { amount } from './economics'
import { type LifeReport, type Purchase, lifeStats, ordinal, dateText } from './lifespan'
import { post } from './data'
import { updateDelivery } from './reports'
import Paged from './Paged.vue'
import { useCompactTable } from './layout'
const props = defineProps<{ initial: LifeReport }>()
const emit = defineEmits<{ updated: [value: LifeReport]; busy: [value: boolean] }>()
const id = computed(() => props.initial.id)
const compact = useCompactTable()
const report = ref<LifeReport>(props.initial)
const stats = computed(() => (report.value ? lifeStats(report.value) : null))
const draft = ref<Purchase>()
const from = ref(''),
  to = ref<string | null>(null)
const loading = ref(false),
  saving = ref(false),
  editing = ref(false),
  message = ref(''),
  error = ref('')
const reload = ref(0)
const offset = -new Date().getTimezoneOffset()
watch(saving, (v) => emit('busy', v))
watch(reload, async () => {
  loading.value = true
  error.value = ''
  try {
    const r = await post<LifeReport>('lifespan', { id: id.value, offset })
    if (r.id !== id.value || !Array.isArray(r.cycles)) throw Error()
    updateDelivery(r.id, offset, r)
    report.value = r
    emit('updated', r)
  } catch {
    error.value = '无法重新读取账号周期，请重试。'
  } finally {
    loading.value = false
  }
})
const expected = ref<number | null>(null)
function edit() {
  const r = report.value!
  expected.value = r.version
  draft.value = r.purchase
    ? { ...r.purchase }
    : {
        price: r.defaults?.[0] ?? 0,
        days: r.defaults?.[1] ?? 30,
        start: r.today,
        last: null,
        offset: r.offset,
        grace: 0,
        cards: 0,
        cardCost: 0,
      }
  const start = r.purchase?.start ?? stats.value?.start
  from.value = start != null ? dateText(start) : ''
  to.value = r.purchase?.last != null ? dateText(r.purchase.last) : null
  editing.value = true
  message.value = ''
}
const problem = computed(() => {
  if (!draft.value || !report.value) return ''
  if (
    !from.value ||
    !Number.isInteger(ordinal(from.value)) ||
    ordinal(from.value) > report.value.today
  )
    return '请选择已开始使用的日期。'
  if (
    to.value &&
    (ordinal(to.value) < ordinal(from.value) || ordinal(to.value) > report.value.today)
  )
    return '最后有效日需在开始日与今天之间。'
  if (!draft.value.cards && draft.value.cardCost) return '请填写重置卡次数。'
  return ''
})
async function save() {
  if (!draft.value || !report.value || saving.value || problem.value) return
  const account = id.value
  saving.value = true
  try {
    const result = await post<{ saved: number }>('lifespan', {
      id: account,
      offset,
      version: expected.value,
      purchase: {
        ...draft.value,
        start: ordinal(from.value),
        last: to.value ? ordinal(to.value) : null,
      },
    })
    updateDelivery(account, offset)
    if (!result.saved) throw Error()
    if (id.value !== account) return
    editing.value = false
    message.value = '已保存账号周期'
    reload.value++
  } catch {
    if (id.value === account)
      message.value = '未确认写入，输入已保留。请取消编辑并重新读取，核对是否已有其他人修改。'
  } finally {
    saving.value = false
  }
}
const cost = (n: number | null) => amount(n, '¥')
const stamp = (t: number | null) =>
  t
    ? new Date(t + (report.value?.offset ?? 0) * 60000).toISOString().slice(0, 16).replace('T', ' ')
    : '—'
const zone = computed(() => {
  const m = report.value?.offset ?? offset
  return (
    'UTC' +
    (m >= 0 ? '+' : '−') +
    Math.floor(Math.abs(m) / 60) +
    ':' +
    String(Math.abs(m) % 60).padStart(2, '0')
  )
})
</script>
<template>
  <div class="stack">
    <div class="stack">
      <small v-if="message" aria-live="polite">{{ message }}</small>
      <p v-if="error" class="warn">
        {{ error }} <ZButton v-if="error" @click="reload++">重试</ZButton>
      </p>
      <p v-else-if="loading">正在读取账号用量和周额度历史…</p>

      <template v-else-if="report && stats">
        <div class="line">
          <div class="controls">
            <ZTag size="small" :type="report.purchase?.last != null ? 'default' : 'info'">{{
              !report.purchase ? '自动观测' : report.purchase.last != null ? '已结束' : '截至今天'
            }}</ZTag>
            <small>{{ stamp(report.start) }} – {{ stamp(report.end - 1) }} · {{ zone }}</small>
          </div>
          <ZButton v-if="!editing" type="primary" @click="edit">{{
            report.purchase ? '编辑周期' : '登记周期'
          }}</ZButton>
        </div>
        <div v-if="editing && draft" class="stack cycle" :inert="saving">
          <div class="price-grid">
            <div>
              <small>开始使用日</small
              ><ZDatePicker
                aria-label="开始使用日"
                value-format="YYYY-MM-DD"
                v-model="from"
                placeholder="请选择日期"
              />
            </div>
            <div>
              <small>最后有效日（含当天）</small
              ><ZDatePicker
                aria-label="最后有效日"
                value-format="YYYY-MM-DD"
                v-model="to"
                placeholder="仍在使用时留空"
              />
            </div>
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
              <small>约定天数</small
              ><ZInputNumber
                aria-label="约定天数"
                v-model="draft.days"
                :min="1"
                :max="3660"
                :precision="0"
              />
            </div>
            <div>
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
          <small
            >{{
              !report.purchase && stats.start != null ? '已预填首次成功日，请核对。' : ''
            }}每个账号保留一份登记，留空最后有效日可持续统计。</small
          >
          <div class="line">
            <small class="warn">{{ problem }}</small>
            <div class="controls">
              <ZButton @click="editing = false">取消</ZButton
              ><ZButton type="primary" :disabled="!!problem" :loading="saving" @click="save"
                >保存账号周期</ZButton
              >
            </div>
          </div>
        </div>
        <small class="warn" v-if="report.partial || report.quotaPartial || report.truncated"
          >仅展示已读部分。{{ report.truncated ? '周期超过 366 天，仅读取最后 366 天。' : ''
          }}{{ report.partial ? '用量未读完。' : ''
          }}{{ report.quotaPartial ? '额度历史未读完。' : '' }}</small
        >
        <div class="money-grid">
          <div>
            <small>{{ report.purchase ? '登记跨度' : '观测跨度' }}</small
            ><strong>{{ stats.elapsed === null ? '—' : stats.elapsed + ' 天' }}</strong
            ><small v-if="report.purchase">{{
              report.purchase.last != null
                ? stats.days! < 0
                  ? '提前 ' + -stats.days! + ' 天结束'
                  : '比约定多 ' + stats.days + ' 天'
                : stats.days! > 0
                  ? '已超过约定 ' + stats.days + ' 天'
                  : '含挽留期预计至 ' + dateText(stats.deadline!)
            }}</small>
          </div>
          <div>
            <small>活跃天数</small><strong>{{ report.active }} 天</strong
            ><small>成功 {{ num(report.success) }} / {{ num(report.requests) }} 次</small>
          </div>
          <div>
            <small>累计周额度</small
            ><strong>{{ stats.shares === null ? '—' : num(stats.shares) + ' 份' }}</strong
            ><small>{{ report.cycles.length }} 个可比较周期</small>
          </div>
          <div>
            <small>CPR 记录金额</small><strong>{{ report.known ? amount(report.usd) : '—' }}</strong
            ><small>美元记录 {{ report.known }} / {{ report.usage }} 条</small
            ><small
              >现价 API 等价值 {{ report.priced ? amount(report.reference ?? null) : '—' }} ·
              {{ report.priced ?? 0 }} / {{ report.usage }} 条</small
            >
          </div>
        </div>
        <div class="line">
          <small>首次成功 {{ stamp(report.first) }} · 末次成功 {{ stamp(report.last) }}</small>
          <small
            >输入 {{ report.tokens ? num(report.input) : '—' }} · 输出
            {{ report.tokens ? num(report.output) : '—' }} Token · 完整 {{ report.tokens }} /
            {{ report.usage }} 条</small
          >
        </div>
      </template>
    </div>
    <template v-if="report && stats && !loading && !error">
      <ZCard
        v-if="stats.work !== null"
        :title="report.purchase ? '实际采购成本' : '单次采购估算'"
        :description="
          report.purchase
            ? '约定 ' +
              report.purchase.days +
              ' 天 · 挽留期 ' +
              report.purchase.grace +
              ' 天 · 重置卡 ' +
              report.purchase.cards +
              ' 张，共 ' +
              cost(report.purchase.cardCost)
            : '按成本设置的一次采购价估算，未计重置卡。'
        "
      >
        <div class="money-grid">
          <div>
            <small>采购与重置卡</small><strong>{{ cost(stats.work) }}</strong
            ><small>不含固定开销与准备金</small>
          </div>
          <div>
            <small>每个有效日</small><strong>{{ cost(stats.calendarCost) }}</strong
            ><small>按跨度计算</small>
          </div>
          <div>
            <small>每活跃日</small><strong>{{ cost(stats.activeCost) }}</strong
            ><small>按成功请求日期计算</small>
          </div>
          <div>
            <small>每份周额度</small><strong>{{ cost(stats.shareCost) }}</strong
            ><small>每 $1 记录金额 {{ amount(stats.perUSD, '¥', 4) }}</small>
          </div>
        </div>
      </ZCard>
      <ZCard
        title="周额度明细"
        :description="'提前变更 ' + report.early + ' 次 · 读数回退 ' + report.rollbacks + ' 次'"
      >
        <div class="stack">
          <div v-if="stats.utilization !== null">
            已结束 {{ report.finished?.length }} 周 · 利用率至少 {{ num(stats.utilization) }}%
          </div>
          <Paged :items="[...report.cycles].reverse()" label="周额度明细" v-slot="{ rows }">
            <ZTable
              :data="rows"
              :columns="
                compact
                  ? [{ key: 'reset', label: '重置时间与用量', kind: 'custom', minWidth: 175 }]
                  : [
                      { key: 'reset', label: '观测到的重置时间' },
                      { key: 'plan', label: '套餐' },
                      { key: 'points', label: '消耗百分点', kind: 'numeric' },
                    ]
              "
            >
              <template #reset="{ row }"
                >{{ stamp(row.reset)
                }}<small v-if="compact"
                  >{{ planName(row.plan) }} · {{ num(row.points) }} 个百分点</small
                ></template
              >
              <template #plan="{ row }">{{ planName(row.plan) }}</template
              ><template #points="{ row }">{{ num(row.points) }}</template>
            </ZTable>
          </Paged>
        </div>
      </ZCard>
    </template>
  </div>
</template>
