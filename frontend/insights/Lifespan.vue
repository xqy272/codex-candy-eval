<script setup lang="ts">
import { ref, computed, watch } from 'vue'
import { ZButton, ZDatePicker, ZInputNumber, ZCheckbox, ZInput, ZSelect } from '@codex-proxy/ui'
import { num, planName } from './metrics'
import { amount } from './economics'
import {
  type LifeReport,
  type OriginOption,
  type Purchase,
  type Charge,
  lifeStats,
  newPurchase,
  invested,
  gross,
  refunds,
  reasons,
  chargeNames,
  ordinal,
  localDay,
  dateText,
} from './lifespan'
import { post } from './data'
import { updateDelivery, patchHistory } from './reports'
import Paged from './Paged.vue'
const props = defineProps<{
  initial: LifeReport
  predecessor?: string
  existing?: LifeReport[]
  origins?: OriginOption[]
  loadOrigins?: () => Promise<OriginOption[]>
}>()
const emit = defineEmits<{
  updated: [value: LifeReport]
  inspect: [value: LifeReport]
  originUpdated: [value: LifeReport]
  busy: [value: boolean]
}>()
const report = ref(props.initial)
const stats = computed(() => lifeStats(report.value))
const periodStart = computed(() => report.value.purchase?.start ?? stats.value.start)
const elapsed = computed(() => {
  const r = report.value
  if (
    r.purchase ||
    r.closure ||
    r.archived ||
    stats.value.work == null ||
    periodStart.value == null
  )
    return stats.value.elapsed
  return Math.max(1, r.today - periodStart.value + 1)
})
const average = computed(() =>
  elapsed.value && stats.value.work != null ? stats.value.work / elapsed.value : null,
)
const events = computed(() => {
  const r = report.value,
    p = r.purchase
  const entries: { day: number; label: string; value?: number }[] = []
  if (p) {
    entries.push({
      day: p.start,
      label: p.replaces ? (p.price ? '补差价' : '免费补号') : '首购',
      value: p.price,
    })
    if (p.cardCost) entries.push({ day: p.start, label: '历史卡费', value: p.cardCost })
    for (const c of p.charges ?? [])
      entries.push({
        day: c.day,
        label: chargeNames[c.kind],
        value: c.kind === 'refund' ? -c.amount : c.amount,
      })
  } else if (stats.value.start != null)
    entries.push({
      day: stats.value.start,
      label: stats.value.work != null ? '首购估算' : '首次成功',
      value: stats.value.work ?? undefined,
    })
  const last = p?.last ?? r.closure?.last,
    reason = p?.reason ?? r.closure?.reason
  if (last != null) entries.push({ day: last, label: reason ? reasons[reason] : '已结束' })
  return entries.reverse().sort((a, b) => b.day - a.day)
})
const more = ref(false)
const latest = computed(() => (more.value ? events.value : events.value.slice(0, 3)))
const draft = ref<Purchase>()
const freshManual = computed(() => report.value.id.startsWith('manual-') && !report.value.version)
const quick = ref<Charge['kind']>()
const confirmed = ref(false)
const actions = ref(false)
const linking = ref(false)
const candidates = ref<OriginOption[]>()
const origins = computed(() => props.origins ?? candidates.value)
const showExpired = ref(false)
const lastOriginal = ref<string | null>(null)
const cause = ref<NonNullable<Purchase['reason']>>('removed')
const selectedOrigin = computed(() => origins.value?.find((o) => o.value === draft.value?.replaces))
const closing = computed(() =>
  selectedOrigin.value?.last === null ? selectedOrigin.value.row : null,
)
const visibleOrigins = computed(() =>
  (origins.value ?? [])
    .filter((o) => !o.expired || showExpired.value || o.value === draft.value?.replaces)
    .map(({ label, value }) => ({ label, value })),
)
const hasExpired = computed(() => origins.value?.some((o) => o.expired))
const hasPreviousEnd = ref(false)
const priceDays = ref(0)
const from = ref(''),
  to = ref<string | null>(null),
  closed = ref(false)
const loading = ref(false),
  saving = ref(false),
  uncertain = ref(false)
const message = ref(''),
  error = ref('')
const alias = ref(props.initial.alias ?? '')
const note = ref(props.initial.note ?? '')
const editingNote = ref(false)
const noteIssue = ref('')
const recorded = computed(
  () =>
    !!report.value.archived && (!report.value.id.startsWith('manual-') || !!report.value.version),
)
function cancelNote() {
  alias.value = report.value.alias ?? ''
  note.value = report.value.note ?? ''
  editingNote.value = false
  noteIssue.value = ''
}
async function saveNote() {
  const r = report.value
  if (!recorded.value || saving.value || loading.value) return
  saving.value = true
  noteIssue.value = ''
  try {
    const value = await post<{ alias: string; note: string; noteVersion: number }>('archive-note', {
      id: r.id,
      version: r.noteVersion ?? null,
      alias: alias.value.trim(),
      note: note.value.trim(),
    })
    if (!value.noteVersion) throw Error()
    if (r.id !== props.initial.id) return
    report.value = { ...r, alias: value.alias, note: value.note, noteVersion: value.noteVersion }
    emit('updated', report.value)
    editingNote.value = false
    message.value = '名称和备注已保存，采购金额不变'
  } catch {
    noteIssue.value = '未确认保存，请重新读取核对。'
  } finally {
    saving.value = false
  }
}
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
async function reload(recover = false) {
  const id = report.value.id
  loading.value = true
  error.value = ''
  try {
    if (uncertain.value && draft.value?.replaces) {
      const parent = await post<LifeReport>('lifespan', {
        id: draft.value.replaces,
        offset,
        archived: true,
      })
      if (parent.id !== draft.value.replaces) throw Error()
      patchHistory(parent)
      emit('originUpdated', parent)
    }
    const value = await post<LifeReport>('lifespan', {
      id,
      offset,
      archived: report.value.archived,
      recover,
      summary: report.value.quotaDeferred,
    })
    if (value.id !== id || !Array.isArray(value.cycles)) throw Error()
    if (props.initial.id !== id) return
    if (value.recovery === 'found') updateDelivery(id, offset)
    if (!value.archived) updateDelivery(id, offset, value)
    report.value = value
    alias.value = value.alias ?? ''
    note.value = value.note ?? ''
    editingNote.value = false
    noteIssue.value = ''
    if (!recover && uncertain.value) message.value = '已重新读取，请核对原号和补号的记录。'
    if (recover) {
      message.value =
        value.recovery === 'found'
          ? '已找回 CPR 留存的请求。请核对首末成功日，采购和结束状态未改动。'
          : value.recovery === 'partial'
            ? '历史读取不完整，未覆盖原记录。'
            : value.recovery === 'missing'
              ? '未找到保留的成功请求。仍可单独保存名称、备注或补录采购。'
              : '已保留原有快照。'
    }
    draft.value = undefined
    uncertain.value = false
    emit('updated', value)
  } catch {
    if (recover) message.value = '本次无法读取 CPR 历史，可稍后重试或直接补录。'
    else error.value = '读取失败，请重新读取后核对。'
  } finally {
    loading.value = false
  }
}
function edit() {
  quick.value = undefined
  confirmed.value = false
  actions.value = false
  const r = report.value
  linking.value = !!r.purchase?.replaces
  lastOriginal.value = null
  showExpired.value = false
  hasPreviousEnd.value = false
  expected.value = r.version
  draft.value = newPurchase(r)
  from.value = recorded.value && !r.purchase && r.first == null ? '' : dateText(draft.value.start)
  to.value = draft.value.last == null ? null : dateText(draft.value.last)
  closed.value = !!to.value
  priceDays.value = draft.value.days ?? 30
  message.value = ''
}
function append(kind: Charge['kind']) {
  if (!draft.value) {
    edit()
    quick.value = kind
  }
  const charges = draft.value?.charges
  if (!charges || charges.length >= 48) return
  charges.push({
    kind,
    day: kind !== 'refund' && closed.value && to.value ? ordinal(to.value) : report.value.today,
    amount: 0,
  })
}
function closeAccount(reason: 'expired' | 'banned') {
  edit()
  if (!draft.value) return
  closed.value = true
  draft.value.reason = reason
  to.value = recorded.value
    ? report.value.last != null
      ? dateText(localDay(report.value.last, report.value.offset))
      : null
    : dateText(report.value.today)
}
async function replaceAccount() {
  if (props.loadOrigins) {
    loading.value = true
    try {
      candidates.value = await props.loadOrigins()
      if (!candidates.value.length) {
        message.value = '暂无可关联的原号'
        return
      }
    } catch {
      message.value = '补号名单读取失败，请重试'
      return
    } finally {
      loading.value = false
    }
  }
  edit()
  linking.value = true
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
const duplicates = computed(() => {
  const p = draft.value
  if (!freshManual.value || !p) return []
  return (props.existing ?? []).filter(
    (r) =>
      r.id !== report.value.id &&
      r.purchase &&
      ((r.purchase.start === ordinal(from.value) && r.purchase.price === p.price) ||
        (p.batch?.trim() && r.purchase.batch === p.batch.trim())),
  )
})
const separate = ref(false)
watch(duplicates, () => (separate.value = false))
watch(
  () => draft.value?.price,
  () => (confirmed.value = false),
)
const problem = computed(() => {
  const p = draft.value
  if (!p) return ''
  if (duplicates.value.length && !separate.value) return '疑似重复采购，请核对已有账目。'
  if (
    p.replaces &&
    !report.value.purchase?.replaces &&
    report.value.purchase?.price &&
    !confirmed.value
  )
    return '请核对原首购金额改为补差价后的变化。'
  if (linking.value && !p.replaces && !report.value.purchase?.replaces) return '请选择接替的原号。'
  const start = ordinal(from.value)
  const end = closed.value && to.value ? ordinal(to.value) : report.value.today
  if (
    linking.value &&
    p.replaces &&
    !selectedOrigin.value &&
    p.replaces !== report.value.purchase?.replaces
  )
    return '候选原号已变化，请重新选择。'
  if (
    p.replaces &&
    selectedOrigin.value?.expired &&
    !showExpired.value &&
    p.replaces !== report.value.purchase?.replaces
  )
    return '请勾选显示正常到期，或重新选择原号。'
  if (report.value.closure && !closed.value) return '请保留已确认的原号结束日期。'
  if (!Number.isInteger(start) || start < 1 || start > report.value.today)
    return '请选择有效的开始日。'
  if (
    closed.value &&
    (!to.value || !Number.isInteger(end) || end < start || end > report.value.today)
  )
    return '最后有效日需在开始日与今天之间。'
  if (!validMoney(p.price) || !validMoney(p.cardCost)) return '请核对采购价与卡费。'
  if (!p.cards && p.cardCost) return '请填写已用重置卡张数。'
  if (
    p.charges?.some(
      (c) =>
        !Number.isInteger(c.day) ||
        c.day < start ||
        c.day > (c.kind === 'refund' ? report.value.today : end),
    )
  )
    return '追加费用日期需在登记时段内。'
  if (p.charges?.some((c) => !validMoney(c.amount) || !c.amount)) return '请填写每笔追加费用。'
  if ([p.source, p.batch].some((v) => v && new TextEncoder().encode(v).length > 96))
    return '来源和批次各限 96 字节。'
  if (closing.value) {
    const last = lastOriginal.value ? ordinal(lastOriginal.value) : NaN
    const original = closing.value
    if (!Number.isInteger(last) || last < 1 || last > original.today)
      return '请确认原号最后有效日。'
    if (last > start) return '原号最后有效日不能晚于补号开始日。'
    if (
      original.purchase &&
      (original.purchase.start > last ||
        original.purchase.charges?.some((c) => c.kind !== 'refund' && c.day > last))
    )
      return '原号最后有效日早于原号采购或追加费用，请核对。'
  }
  if (p.replaces && (selectedOrigin.value?.last ?? 0) > start)
    return '补号开始日不能早于原号最后有效日。'
  let balance = p.price + p.cardCost
  for (const c of [...(p.charges ?? [])].sort(
    (a, b) => a.day - b.day || Number(a.kind === 'refund') - Number(b.kind === 'refund'),
  )) {
    balance += c.kind === 'refund' ? -c.amount : c.amount
    if (balance < -0.000001) return '退款不能超过当日累计实付。'
  }
  return ''
})
function origin(id: string) {
  const p = draft.value
  if (!p) return
  confirmed.value = false
  p.replaces = id || undefined
  const old = closing.value
  cause.value = 'removed'
  lastOriginal.value = old?.last != null ? dateText(localDay(old.last, old.offset)) : null
  if (id) p.price = id === report.value.purchase?.replaces ? report.value.purchase.price : 0
  else p.price = report.value.purchase?.price ?? report.value.defaults?.[0] ?? 0
}
async function save() {
  if (!draft.value || problem.value || saving.value || loading.value || uncertain.value) return
  const id = report.value.id
  const purchase = {
    ...draft.value,
    reason: closed.value ? draft.value.reason : undefined,
    source: draft.value.source?.trim(),
    batch: draft.value.batch?.trim(),
    start: ordinal(from.value),
    last: closed.value && to.value ? ordinal(to.value) : null,
    days: priceDays.value || null,
    grace: priceDays.value ? draft.value.grace : 0,
  }
  saving.value = true
  try {
    const parent = closing.value
    const origin =
      parent && lastOriginal.value
        ? {
            id: parent.id,
            version: parent.version,
            offset: parent.offset,
            last: ordinal(lastOriginal.value),
            reason: cause.value,
          }
        : undefined
    const result = await post<{ saved?: number; origin?: LifeReport; closedVersion?: number }>(
      'lifespan',
      {
        id,
        offset,
        version: expected.value,
        archived: report.value.archived,
        purchase,
        origin,
        allowExpired: selectedOrigin.value?.expired || undefined,
      },
    )
    if (origin && result.closedVersion) {
      hasPreviousEnd.value = true
      if (result.origin?.id === origin.id) {
        patchHistory(result.origin)
        emit('originUpdated', result.origin)
      }
    }
    if (!result.saved) throw Error()
    updateDelivery(id, offset)
    if (props.initial.id !== id) return
    draft.value = undefined
    message.value = origin
      ? result.origin
        ? '已确认原号结束并关联补号'
        : '已关联补号，请重新计算核对原号。'
      : '已保存账号周期'
    await reload()
  } catch {
    updateDelivery(id, offset)
    if (props.initial.id === id) {
      uncertain.value = true
      message.value = hasPreviousEnd.value
        ? '原号已确认结束，补号保存结果未确认，请重新读取核对。'
        : closing.value
          ? '两号保存结果未确认。请重新计算核对原号与补号，避免重复提交。'
          : '未确认保存，已保留输入。请重新读取核对，避免重复登记。'
    }
  } finally {
    saving.value = false
  }
}
if (freshManual.value) edit()
if (props.predecessor && origins.value?.some((item) => item.value === props.predecessor)) {
  edit()
  linking.value = true
  showExpired.value = true
  origin(props.predecessor)
}
</script>
<template>
  <div class="life stack">
    <small v-if="report.archiveError" class="warn">交付摘要未能归档，请重新计算后核对。</small>
    <section v-if="recorded && !draft" class="purchase stack">
      <div class="line">
        <strong>历史账号资料</strong>
        <div v-if="!draft && !editingNote" class="controls">
          <ZButton size="small" :disabled="saving || loading" @click="editingNote = true"
            >编辑名称与备注</ZButton
          >
          <ZButton
            size="small"
            v-if="!report.id.startsWith('manual-') && (!report.end || report.partial)"
            :disabled="saving || loading"
            @click="reload(true)"
            >查找 CPR 历史</ZButton
          >
        </div>
      </div>
      <div v-if="editingNote" class="stack">
        <label
          ><small>自定义名称</small
          ><ZInput
            v-model="alias"
            aria-label="历史账号名称"
            :maxlength="80"
            placeholder="只填名称也能保存"
        /></label>
        <label
          ><small>备注 · 实例管理者可见</small
          ><ZInput
            v-model="note"
            aria-label="历史账号备注"
            :maxlength="200"
            placeholder="例如购买批次、售后记录。勿填凭据"
        /></label>
        <small v-if="noteIssue" class="warn">{{ noteIssue }}</small>
        <div class="controls">
          <ZButton :disabled="saving" @click="cancelNote">取消</ZButton>
          <ZButton v-if="noteIssue" :disabled="loading" @click="reload()">重新读取</ZButton>
          <ZButton v-else type="primary" :loading="saving" @click="saveNote"
            >保存名称与备注</ZButton
          >
        </div>
      </div>
      <div v-else-if="report.note">{{ report.note }}</div>
      <small v-if="report.identity"
        >{{ report.identity.label || '名称未保存' }} · {{ report.identity.plan }} ·
        {{ stamp(report.identity.seen) }} 见于付费名单</small
      >
      <small v-if="report.formerPrice"
        >历史{{ report.formerPrice.individual ? '单号' : '默认' }}价
        {{ cost(report.formerPrice.price) }} / {{ report.formerPrice.days }} 天 · 价格名单保存于
        {{ stamp(report.formerPrice.last)
        }}{{
          report.purchase
            ? '，已由登记金额覆盖'
            : stats.work !== null
              ? '，已用于估算'
              : '，待核对起算日'
        }}</small
      >
      <small v-if="report.first != null"
        >首次成功 {{ stamp(report.first) }} · 末次成功 {{ stamp(report.last) }} · 活跃
        {{ report.active }} 天</small
      >
      <small v-else-if="!report.end"
        >没有交付快照。可按原 ID 查找近 366 天内保留的请求，或直接补充资料。</small
      >
      <small v-if="report.end"
        >{{ report.recovered ? '从 CPR 历史恢复' : '交付快照' }} · 截至
        {{ stamp(report.end) }}，仅含可见记录。</small
      >
      <small v-if="report.closure"
        >{{ reasons[report.closure.reason] }} · 最后有效日 {{ dateText(report.closure.last) }} ·
        {{ report.defaults?.[0] ? '已采用保存的采购价' : '缺少采购价' }}</small
      >
      <small class="stable-id">账号 ID　{{ report.id }}</small>
    </section>
    <div class="line" v-if="error || message || loading" aria-live="polite">
      <span :class="{ warn: error || uncertain }">{{
        error || (loading ? '正在更新…' : message)
      }}</span>
      <ZButton v-if="error || uncertain" :disabled="loading" @click="reload()">重新读取</ZButton>
    </div>
    <section v-if="draft" class="purchase stack" :inert="saving || loading">
      <template v-if="quick && report.purchase">
        <b>{{ chargeNames[quick] }} · 当前净投入 {{ cost(invested(report.purchase)) }}</b>
        <small>{{
          quick === 'refund'
            ? '按实际到账日登记，允许晚于最后有效日。'
            : '只追加本次费用，保留原有首购和历史记录。'
        }}</small>
      </template>
      <template v-else>
        <div v-if="freshManual" class="stack">
          <b>补记一笔历史采购</b
          ><small>只新增账目，不恢复请求。请核对购入日期和金额，避免重复登记。</small>
          <ZInput
            aria-label="补记标识"
            placeholder="账号简称或批次，勿填凭据"
            v-model="draft.batch"
          />
          <template v-if="duplicates.length">
            <small>已有相同批次，或同日同价的账目。打开原记录会放弃本次补记。</small>
            <ZButton
              v-for="r in duplicates.slice(0, 5)"
              :key="r.id"
              variant="link"
              @click="emit('inspect', r)"
              >查看 {{ r.alias || r.identity?.label || r.id.slice(-6) }} ·
              {{ dateText(r.purchase!.start) }} · {{ cost(r.purchase!.price) }}</ZButton
            >
            <ZCheckbox v-model="separate"
              ><template #label>核对过了，这是另一笔采购</template></ZCheckbox
            >
          </template>
        </div>
        <div v-if="origins && linking && !report.purchase?.replaces" class="stack">
          <div class="line">
            <strong>1 · 选择接替的原号</strong>
            <ZCheckbox v-if="hasExpired" v-model="showExpired"
              ><template #label>显示正常到期</template></ZCheckbox
            >
          </div>
          <small v-if="!visibleOrigins.length"
            >暂无可选的异常退出账号。可勾选「显示正常到期」查看其他原号。</small
          >
          <ZSelect
            filterable
            aria-label="补号关联"
            :model-value="draft.replaces || '-'"
            :options="[
              { value: '-', label: report.purchase?.replaces ? '解除关联' : '请选择原号' },
              ...visibleOrigins,
            ]"
            @update:model-value="(v) => origin(v === '-' ? '' : String(v))"
          />
          <div class="stack" v-if="selectedOrigin">
            <b>{{ selectedOrigin.label }} → {{ report.identity?.label || report.id.slice(-6) }}</b>
            <small v-if="selectedOrigin.last"
              >原号已结束 · 保留原账，接续日不得早于 {{ dateText(selectedOrigin.last) }}</small
            >
          </div>
          <template v-if="closing">
            <div class="fields">
              <div>
                <small>原号结束原因</small>
                <ZSelect
                  aria-label="原号结束原因"
                  v-model="cause"
                  :options="[
                    { value: 'removed', label: '已移除，原因不明' },
                    { value: 'banned', label: '封禁' },
                    { value: 'early', label: '提前失效' },
                    { value: 'other', label: '其他' },
                  ]"
                />
              </div>
              <div>
                <small>原号最后有效日（含当天）</small>
                <ZDatePicker
                  aria-label="原号最后有效日"
                  value-format="YYYY-MM-DD"
                  v-model="lastOriginal"
                />
              </div>
            </div>
            <div class="controls">
              <ZButton
                v-if="from && ordinal(from) <= closing.today"
                size="small"
                @click="lastOriginal = from"
                >与补号开始日相同</ZButton
              >
              <small v-if="closing.last != null"
                >末次成功
                {{ dateText(localDay(closing.last, closing.offset)) }}，请核对实际结束日。</small
              >
            </div>
            <small v-if="closing.purchase"
              >原号净投入
              {{ cost(invested(closing.purchase)) }}，将保留原号的实付和退款记录。</small
            >
            <small v-else
              >{{
                closing.defaults?.[0]
                  ? '原号按历史价 ' + cost(closing.defaults[0]) + ' 估算。'
                  : '原号价格待核对。'
              }}仅确认原号结束，不新增实付记录。</small
            >
          </template>
          <small v-if="selectedOrigin?.expired" class="warn"
            >原号为正常到期，请确认确有补号。</small
          >
          <small
            v-if="
              draft.replaces &&
              report.purchase &&
              !report.purchase.replaces &&
              report.purchase.price > 0
            "
            class="warn"
            >确认后，此号原首购
            {{ cost(report.purchase.price) }} 将改为补差价，请核对此号是否确为补号。</small
          >
          <ZCheckbox
            v-if="draft.replaces && report.purchase?.price && !report.purchase?.replaces"
            v-model="confirmed"
            ><template #label
              >确认将此号首购 {{ cost(report.purchase.price) }} 改为差价
              {{ cost(draft.price) }}</template
            ></ZCheckbox
          >
          <b v-if="draft.replaces">2 · 核对接续日期和差价</b>
          <small v-if="draft.replaces"
            >仅填补差价，免费补号填 0。原号的实付和退款保留在原账，交付合并到同一笔采购。</small
          >
        </div>
        <div class="fields">
          <div>
            <small>{{ draft.replaces ? '补差价' : '实付采购价' }} · 元</small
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
        <small v-if="recorded && !report.purchase"
          >沿用原账号 ID。请核对历史价格、购入日和最后有效日，保存后才登记实付。</small
        >
        <small v-else-if="!report.purchase"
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
        <div v-if="closed">
          <small>结束原因</small>
          <ZSelect
            aria-label="结束原因"
            v-model="draft.reason"
            placeholder="未确认"
            :options="Object.entries(reasons).map(([value, label]) => ({ value, label }))"
          />
        </div>
        <details>
          <summary>更多登记选项</summary>
          <div class="fields">
            <div>
              <small>采购来源</small
              ><ZInput aria-label="采购来源" v-model="draft.source" placeholder="选填，勿填凭据" />
            </div>
            <div v-if="!freshManual">
              <small>批次或补录备注</small
              ><ZInput aria-label="采购批次" v-model="draft.batch" placeholder="选填" />
            </div>
          </div>
          <div class="fields">
            <div>
              <small>预计天数 · 默认 30</small
              ><ZInputNumber
                aria-label="约定天数"
                v-model="priceDays"
                :min="1"
                :max="3660"
                :precision="0"
              />
            </div>
            <div v-if="priceDays">
              <small>预计挽留期 · 天</small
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
            >每次首购或续费默认按 30
            天摊销。预计挽留期只作提醒，实际延长天数按最后有效日统计。</small
          >
          <small>已在下方逐笔登记的重置卡，无需再计入此处的历史合计。</small>
        </details>
      </template>
      <div class="controls" v-if="!freshManual || draft.price > 0 || draft.charges?.length">
        <ZButton
          size="small"
          :disabled="(draft.charges?.length ?? 0) >= 48"
          @click="append('renewal')"
          >追加续费</ZButton
        >
        <ZButton size="small" :disabled="(draft.charges?.length ?? 0) >= 48" @click="append('card')"
          >追加重置卡</ZButton
        >
        <ZButton
          size="small"
          :disabled="(draft.charges?.length ?? 0) >= 48"
          @click="append('refund')"
          >登记退款</ZButton
        >
        <small v-if="draft.charges?.length">{{ draft.charges.length }} / 48 笔</small>
      </div>
      <div
        v-for="(c, i) in draft.charges"
        :key="i"
        v-show="!quick || i >= (report.purchase?.charges?.length ?? 0)"
        class="fields extra"
      >
        <div>
          <small>{{ chargeNames[c.kind] }}日期</small>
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
      <small v-if="quick && report.purchase"
        >原净投入 {{ cost(invested(report.purchase)) }} → 本次保存后
        {{ cost(invested(draft)) }}</small
      >
      <small v-if="linking && selectedOrigin && draft.replaces"
        >原号
        {{ lastOriginal || (selectedOrigin.last ? dateText(selectedOrigin.last) : '待确认') }} 结束
        → 本号 {{ from || '待确认' }} 起 · 本号净投入 {{ cost(invested(draft)) }}</small
      >
      <div class="line">
        <small v-if="problem" class="warn">{{ problem }}</small
        ><b v-else>累计投入 {{ cost(invested(draft)) }}</b>
        <div class="controls">
          <ZButton v-if="!uncertain" @click="draft = undefined">取消</ZButton
          ><ZButton
            type="primary"
            :disabled="
              uncertain ||
              loading ||
              (linking && !!problem) ||
              (duplicates.length > 0 && !separate) ||
              (!!quick && (draft.charges?.length ?? 0) <= (report.purchase?.charges?.length ?? 0))
            "
            :loading="saving"
            @click="save"
            >{{ closing ? '确认结束并关联补号' : '保存账号周期' }}</ZButton
          >
        </div>
      </div>
    </section>
    <template
      v-else-if="
        !freshManual && !error && !editingNote && (!recorded || report.purchase || report.end)
      "
    >
      <div class="life-numbers">
        <div>
          <small>{{
            report.purchase
              ? '采购净投入'
              : report.formerPrice?.individual
                ? '单号采购价'
                : '单次采购估算'
          }}</small
          ><strong>{{ cost(stats.work) }}</strong>
        </div>
        <div>
          <small>{{ stats.ended ? '结算日均净投入' : '截至今日日均' }}</small
          ><strong>{{ cost(average) }}</strong>
        </div>
        <div>
          <small>{{
            report.purchase || report.closure || !report.archived ? '已用天数' : '观测跨度'
          }}</small
          ><strong>{{ elapsed == null ? '—' : elapsed + ' 天' }}</strong>
        </div>
      </div>
      <div class="line termline">
        <span>{{
          stats.ended
            ? '已确认结束'
            : report.purchase
              ? '持续统计中'
              : report.archived
                ? '历史观测'
                : '自动观测'
        }}</span>
        <span v-if="stats.agreed != null"
          >{{ stats.ended ? '原计划至' : '预计至' }} {{ dateText(stats.agreed) }}</span
        >
        <b
          v-if="stats.days != null && stats.days > 0 && (!report.archived || stats.ended)"
          class="extra-days"
          >超期 {{ stats.days }} 天</b
        >
      </div>
      <div v-if="!(report.archived && report.partial)" class="delivery-facts">
        <div>
          <small>累计交付 Token</small
          ><b>{{ report.tokens ? num(report.input + report.output) : '—' }}</b>
        </div>
        <div>
          <small>活跃天数</small><b>{{ report.active }} 天</b>
        </div>
        <div>
          <small>成功请求</small><b>{{ num(report.success) }} / {{ num(report.requests) }}</b>
        </div>
        <div>
          <small>现价 API 等价值</small
          ><b>{{ report.priced ? amount(report.reference ?? null) : '—' }}</b>
        </div>
        <div v-if="!report.quotaDeferred">
          <small>累计周额度</small
          ><b>{{ stats.shares == null ? '—' : num(stats.shares) + ' 份' }}</b>
        </div>
        <div v-if="!report.quotaDeferred">
          <small>每份周额度</small><b>{{ cost(stats.shareCost) }}</b>
        </div>
      </div>
      <small v-if="report.tokens < report.usage || (report.priced ?? 0) < report.usage" class="warn"
        >共 {{ num(report.usage) }} 条 · Token 完整 {{ num(report.tokens) }} · 已计价
        {{ num(report.priced ?? 0) }}</small
      >
      <section v-if="events.length" class="timeline-life">
        <div class="line">
          <b>采购记录</b
          ><ZButton size="small" v-if="events.length > 3" variant="link" @click="more = !more">{{
            more ? '收起' : '全部 ' + events.length + ' 笔'
          }}</ZButton>
        </div>
        <div
          v-for="(event, i) in latest"
          :key="i"
          class="event"
          :class="{ refund: (event.value ?? 0) < 0 }"
        >
          <time>{{ dateText(event.day) }}</time
          ><span>{{ event.label }}</span
          ><b v-if="event.value != null">{{ cost(event.value) }}</b>
        </div>
        <small v-if="report.purchase?.replaces"
          >原号尾号 {{ report.purchase.replaces.slice(-6) }}</small
        >
      </section>
    </template>
    <div class="controls aftercare" v-if="!draft && !error && !editingNote">
      <ZButton
        size="small"
        v-if="!report.purchase?.replaces && (loadOrigins || origins?.length)"
        :disabled="loading"
        @click="replaceAccount"
        >关联补号</ZButton
      >
      <ZButton
        size="small"
        v-if="report.purchase && !report.purchase.last && !report.closure"
        :disabled="loading || (report.purchase.charges?.length ?? 0) >= 48"
        @click="append('renewal')"
        >追加续费</ZButton
      >
      <ZButton
        v-if="report.purchase"
        size="small"
        :disabled="loading || (report.purchase.charges?.length ?? 0) >= 48"
        @click="append('refund')"
        >登记退款</ZButton
      >
      <ZButton size="small" type="primary" :disabled="loading" @click="edit">{{
        freshManual
          ? '继续补记'
          : report.purchase
            ? '编辑周期'
            : report.archived && stats.work === null
              ? '补录采购'
              : '修改价格'
      }}</ZButton>
      <ZButton
        v-if="!freshManual && !report.purchase?.last && !report.closure"
        size="small"
        @click="actions = !actions"
        >结束周期</ZButton
      >
    </div>
    <div v-if="actions && !draft && !editingNote" class="controls">
      <template v-if="!report.purchase?.last && !report.closure">
        <ZButton size="small" :disabled="loading" @click="closeAccount('expired')"
          >确认到期</ZButton
        >
        <ZButton size="small" :disabled="loading" @click="closeAccount('banned')">确认封禁</ZButton>
      </template>
    </div>

    <small
      class="warn"
      v-if="
        !draft &&
        (report.partial || report.quotaPartial || report.truncated) &&
        (!report.archived || report.end)
      "
      >仅展示已读部分。{{ report.truncated ? '周期超过 366 天，仅读取最后 366 天。' : ''
      }}{{ report.partial ? '用量未读完。' : ''
      }}{{
        report.quotaDeferred
          ? report.archived
            ? '本次仅恢复请求，未查询额度。'
            : '本次未查询额度。'
          : report.quotaPartial
            ? '额度历史未读完。'
            : ''
      }}</small
    >
    <details
      v-if="
        !freshManual &&
        !draft &&
        !error &&
        !editingNote &&
        (!recorded || report.purchase || report.end)
      "
    >
      <summary>费用与交付明细</summary>
      <div class="stack">
        <small v-if="report.purchase"
          >实付 {{ cost(gross(report.purchase)) }} · 退款 {{ cost(refunds(report.purchase)) }} ·
          首购按 {{ report.purchase.days ?? 30 }} 天估算</small
        >
        <small v-if="report.purchase?.source || report.purchase?.batch"
          >来源 {{ report.purchase?.source || '—' }} · 备注
          {{ report.purchase?.batch || '—' }}</small
        >
        <small v-if="report.purchase?.grace && !stats.ended && stats.deadline != null"
          >含预计挽留至 {{ dateText(stats.deadline) }}</small
        >
        <small v-if="!report.purchase && stats.work != null"
          >按首次成功日和设置价估算一次采购，预计 {{ report.defaults?.[1] ?? 30 }} 天。</small
        >
        <small v-if="stats.extraActive">末次成功在到期后第 {{ stats.extraActive }} 天</small>
        <small
          >每活跃日 {{ cost(stats.activeCost) }} · 预计日均成本 {{ cost(stats.dailyRate) }}</small
        >
        <small
          >CPR 记录金额 {{ report.known ? amount(report.usd) : '—' }} · {{ report.known }} /
          {{ report.usage }} 条 · 每 $1 {{ amount(stats.perUSD, '¥', 4) }}</small
        >
        <small>首次成功 {{ stamp(report.first) }} · 末次成功 {{ stamp(report.last) }}</small>
        <small
          >输入 {{ report.tokens ? num(report.input) : '—' }} · 输出
          {{ report.tokens ? num(report.output) : '—' }} Token · 完整 {{ report.tokens }} /
          {{ report.usage }} 条</small
        >
        <small v-if="report.quotaDeferred && !report.archived"
          >在账号交付页点「读取周额度与重置」查看完整额度。</small
        >
        <small v-else
          >提前变更 {{ report.early }} 次 · 读数回退 {{ report.rollbacks }} 次
          <template v-if="stats.utilization !== null">
            · 已结束 {{ report.finished?.length }} 周，利用率至少
            {{ num(stats.utilization) }}%</template
          ></small
        >
        <Paged
          v-if="!report.quotaDeferred"
          :items="[...report.cycles].reverse()"
          label="周额度明细"
          v-slot="{ rows }"
        >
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
.stable-id {
  user-select: all;
  overflow-wrap: anywhere;
  font-family: monospace;
}
.life {
  container-type: inline-size;
  overflow-wrap: anywhere;
  font-variant-numeric: tabular-nums;
}
.life.stack {
  gap: 10px;
}
.life small {
  display: block;
  margin: 0;
  font-size: 12px;
  color: var(--muted);
}
.life .warn {
  color: var(--signal);
}
.life-numbers,
.delivery-facts,
.fields {
  display: grid;
  gap: 10px;
  grid-template-columns: repeat(3, minmax(0, 1fr));
}
.life-numbers,
.purchase {
  background: var(--tint);
  padding: 12px;
  border-radius: 10px;
}
.life-numbers strong {
  display: block;
  font-size: 16px;
  margin-top: 3px;
}
.life-numbers > div:first-child strong {
  color: var(--accent);
}
.delivery-facts b {
  display: block;
  font-size: 13px;
  margin-top: 2px;
}
.termline {
  font-size: 12px;
  gap: 5px;
  color: var(--muted);
}
.timeline-life {
  border-top: 1px solid var(--edge);
  padding-top: 8px;
  font-size: 13px;
  display: grid;
  gap: 5px;
}
.event {
  display: grid;
  grid-template-columns: 8px 82px minmax(0, 1fr) auto;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  min-height: 20px;
}
.event:before {
  content: '';
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--muted);
}
.event time {
  color: var(--muted);
}
.event.refund b,
.extra-days {
  color: var(--teal);
}
.event.refund:before {
  background: var(--teal);
}
.aftercare {
  gap: 5px;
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
  .extra {
    grid-template-columns: minmax(0, 1fr);
  }
}
@container (max-width:360px) {
  .life-numbers,
  .delivery-facts {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .purchase {
    padding: 10px;
  }
  .fields :deep(*) {
    max-width: 100%;
  }
}
</style>
