<script setup lang="ts">
import { computed, ref, watch, shallowReactive, onUnmounted } from 'vue'
import {
  ZCard,
  ZButton,
  ZDialog,
  ZTable,
  ZTag,
  ZSelect,
  ZInput,
  ZEmpty,
  ZCheckbox,
  ZInputNumber,
} from '@codex-proxy/ui'
import { trackDialogViewport } from '../src/dialogViewport'
import {
  historyRows,
  readDelivery,
  previousDelivery,
  recomputation,
  updateDelivery,
} from './reports'
import { post } from './data'
import { type Account, num, planName, time } from './metrics'
import {
  lifeStats,
  localDay,
  newPurchase,
  dateText,
  historicalName,
  replacementOptions,
  type LifeReport,
} from './lifespan'
import { amount } from './economics'
import { useCompactTable } from './layout'
import Lifespan from './Lifespan.vue'
import PurchaseBook from './PurchaseBook.vue'
import Paged from './Paged.vue'
import InfoDialog from './InfoDialog.vue'
const props = defineProps<{
  full: boolean
  syncNumber: number
  accounts: Account[]
  end: number
  loading: boolean
  error: string
  partial: boolean
}>()
const compact = useCompactTable()
const members = computed(() =>
  props.accounts.filter(
    (a) =>
      a.row.profile?.auth === 'oauth' &&
      !['', 'free', 'unknown'].includes(a.row.profile.plan?.trim().toLowerCase() || ''),
  ),
)
const scope = computed(() => JSON.stringify(members.value.map((a) => a.row.id).sort()))
const reports = shallowReactive(new Map<string, LifeReport>())
const failed = shallowReactive(new Set<string>())
const retry = ref(0),
  selected = ref(''),
  saving = ref(false)
const offset = -new Date().getTimezoneOffset()
const pending = ref(0)
const updated = ref(0)
const history = ref<LifeReport[]>([])
const archiveError = ref(false)
const historyLoading = ref(false)
const details = ref(false)
const liveReports = computed(() => lines.value.map((a) => a.r))
const origins = computed(() => {
  const all = [...history.value, ...liveReports.value]
  const names = new Map(history.value.map((r) => [r.id, historicalName(r)]))
  for (const a of members.value) names.set(a.row.id, a.row.name)
  return replacementOptions(all, selected.value, (id) => names.get(id) ?? id.slice(-6))
})
function updateHistory(r: LifeReport) {
  history.value = [r, ...history.value.filter((a) => a.id !== r.id)]
}
watch(
  [scope, () => props.full, () => props.loading, () => props.error, recomputation],
  async (_, prev, cleanup) => {
    let cancelled = false
    cleanup(() => (cancelled = true))
    if (!props.full || props.error || prev?.[0] !== scope.value) history.value = []
    if (!props.full || props.loading || props.error) return
    archiveError.value = false
    historyLoading.value = true
    try {
      const rows = await historyRows(members.value.map((a) => a.row.id).sort(), offset)
      if (!cancelled) history.value = rows
    } catch {
      if (!cancelled) archiveError.value = true
    } finally {
      if (!cancelled) historyLoading.value = false
    }
  },
  { immediate: true },
)
watch(
  [
    scope,
    () => props.end,
    () => props.loading,
    () => props.error,
    retry,
    recomputation,
    () => props.syncNumber,
    details,
  ],
  (_, previous, cleanup) => {
    let stopped = false
    cleanup(() => {
      stopped = true
    })
    pending.value = 0
    if (props.error) reports.clear()
    if (props.loading || props.error) return
    const retryOnly = previous?.length && previous[4] !== retry.value
    const ids: string[] = []
    const now = Date.now()
    updated.value = now
    reports.clear()
    if (scope.value !== previous?.[0]) selected.value = ''
    for (const a of members.value) {
      const id = a.row.id
      const entry = previousDelivery(id, offset)
      if (entry) {
        reports.set(id, entry.report)
        updated.value = Math.min(updated.value, entry.at)
      }
      if (
        !entry ||
        (details.value && entry.report.quotaDeferred) ||
        (retryOnly
          ? failed.has(id)
          : now - entry.at >= 600000 ||
            now < entry.at ||
            localDay(now, entry.report.offset) !== entry.report.today)
      )
        ids.push(id)
    }
    failed.clear()
    pending.value = ids.length
    function finish(id: string, r?: LifeReport) {
      if (stopped) return
      if (r) reports.set(id, r)
      else {
        failed.add(id)
      }
      if (--pending.value === 0) {
        updated.value = Math.min(
          Date.now(),
          ...Array.from(reports.keys(), (k) => previousDelivery(k, offset)?.at ?? now),
        )
      }
    }
    async function read() {
      for (let i = 0; i < ids.length && !stopped; i += 16) {
        const group = ids.slice(i, i + 16)
        try {
          const rows = await readDelivery(group, offset, !details.value, !!retryOnly)
          for (const r of rows) finish(r.id, r)
        } catch {
          // One failed batch must not trigger a storm of per-account scans.
          if (group.length <= 2 || retryOnly) {
            let index = 0
            async function next() {
              while (!stopped && index < group.length) {
                const id = group[index++]
                try {
                  finish(id, (await readDelivery([id], offset, !details.value, true))[0])
                } catch {
                  finish(id)
                }
              }
            }
            if (group.length > 1) await Promise.all([next(), next()])
            else finish(group[0])
          } else for (const id of group) finish(id)
        }
      }
    }
    if (ids.length) void read()
  },
  { immediate: true },
)
const lines = computed(() =>
  members.value.flatMap((a) => {
    const r = reports.get(a.row.id)
    if (!r) return []
    const stats = lifeStats(r)
    const limited = r.partial || r.truncated || r.quotaPartial
    return [{ id: r.id, name: a.row.name, plan: a.plan, enabled: a.row.enabled, r, stats, limited }]
  }),
)
const current = computed(() => lines.value.find((a) => a.id === selected.value))
watch(selected, (id, _, cleanup) => {
  if (id) cleanup(trackDialogViewport())
})
const term = ref(''),
  sort = ref('活跃天数')
const rows = computed(() => {
  const q = term.value.toLowerCase().trim()
  const metric = (a: (typeof lines.value)[number]) =>
    sort.value === '累计投入'
      ? (a.stats.work ?? -1)
      : sort.value === '日均支出'
        ? -(a.stats.dailyRate ?? Infinity)
        : sort.value === '交付价值'
          ? a.r.priced
            ? (a.r.reference ?? -1)
            : -1
          : sort.value === '每份周额度成本'
            ? -(a.stats.shareCost ?? Infinity)
            : sort.value === '每活跃日成本'
              ? -(a.stats.activeCost ?? Infinity)
              : sort.value === '统计天数'
                ? (a.stats.elapsed ?? -1)
                : sort.value === '周额度'
                  ? (a.stats.shares ?? -1)
                  : sort.value === '成功请求'
                    ? a.r.success
                    : a.r.active
  return lines.value
    .filter((a) => (a.name + ' ' + a.id).toLowerCase().includes(q))
    .sort((a, b) => metric(b) - metric(a) || a.name.localeCompare(b.name))
})
const batch = ref(false)
const registering = ref(false)
const price = ref(0)
const chosen = shallowReactive(new Set<string>())
const eligible = computed(() =>
  rows.value.filter((a) => !a.limited && !a.r.purchase && a.r.version === null),
)
const targets = computed(() => eligible.value.filter((a) => chosen.has(a.id)))
const submitted = ref(false)
const saved = ref(0)
const attempted = ref(0)
const uncertain = ref<string[]>([])
const unread = ref<string[]>([])
const ready = computed(
  () =>
    !props.partial &&
    !props.loading &&
    !props.error &&
    !pending.value &&
    !registering.value &&
    !submitted.value &&
    targets.value.length > 0 &&
    price.value > 0 &&
    price.value <= 1_000_000,
)
function openBatch() {
  chosen.clear()
  price.value = 0
  uncertain.value = []
  unread.value = []
  saved.value = attempted.value = 0
  submitted.value = false
  batch.value = true
}
function chooseAll() {
  const reset = targets.value.length === eligible.value.length
  chosen.clear()
  if (!reset) for (const a of eligible.value) chosen.add(a.id)
}
watch(batch, (open, _, cleanup) => {
  if (open) cleanup(trackDialogViewport())
})
watch([scope, () => props.error, () => props.partial], () => {
  batch.value = false
})
onUnmounted(() => {
  batch.value = false
})
async function register() {
  if (!ready.value) return
  const list = targets.value.slice()
  const confirmedIds: string[] = []
  const unit = price.value
  registering.value = true
  submitted.value = true
  try {
    for (const a of list) {
      if (!batch.value || props.loading || props.error || props.partial || pending.value) break
      const { id, r } = a
      if (reports.get(id) !== r || r.version !== null || r.purchase) continue
      attempted.value++
      let confirmed = false
      try {
        const result = await post<{ saved: number }>('lifespan', {
          id,
          offset,
          version: null,
          purchase: { ...newPurchase(r), price: unit },
        })
        confirmed = !!result.saved
      } catch {
        // An unknown commit outcome must be checked by a separate read, never retried here.
      }
      updateDelivery(id, offset)
      if (!batch.value) break
      if (!confirmed) {
        uncertain.value.push(a.name)
        failed.add(id)
        continue
      }
      saved.value++
      confirmedIds.push(id)
    }
    for (let i = 0; batch.value && i < confirmedIds.length; i += 16) {
      const chunk = confirmedIds.slice(i, i + 16)
      const rows = await readDelivery(chunk, offset, true, true).catch(() => [])
      if (!batch.value) break
      for (const id of chunk) {
        const fresh = rows.find((r) => r.id === id)
        if (fresh?.purchase) reports.set(id, fresh)
        else {
          unread.value.push(list.find((a) => a.id === id)?.name ?? id)
          failed.add(id)
        }
      }
    }
  } finally {
    registering.value = false
  }
}

const pool = computed(() => {
  let active = 0,
    success = 0,
    reference = 0,
    priced = 0,
    usage = 0,
    known = 0,
    usd = 0,
    manual = 0,
    work = 0,
    costed = 0,
    paid = 0,
    limited = 0
  const plans = new Map<string, number>()
  const finished = new Map<string, { used: number; n: number }>()
  for (const { r, stats, limited: incomplete } of lines.value) {
    active += r.active
    success += r.success
    reference += r.reference ?? 0
    priced += r.priced ?? 0
    usage += r.usage
    known += r.known
    usd += r.usd
    if (r.purchase) {
      manual++
      paid += stats.work ?? 0
    }
    if (incomplete) limited++
    if (stats.work !== null) {
      work += stats.work
      costed++
    }
    if (!r.quotaPartial)
      for (const [plan, used] of r.finished ?? []) {
        const v = finished.get(plan) ?? { used: 0, n: 0 }
        v.used += used
        v.n++
        finished.set(plan, v)
      }
    for (const c of r.cycles)
      if (c.plan && c.plan !== 'unknown')
        plans.set(c.plan, (plans.get(c.plan) || 0) + c.points / 100)
  }
  return {
    active,
    success,
    reference,
    priced,
    usage,
    known,
    usd,
    manual,
    work,
    costed,
    paid,
    limited,
    finished: [...finished],
    plans: [...plans].sort(([a], [b]) => a.localeCompare(b)),
  }
})
const days = (n: number | null) => (n === null ? '—' : n + ' 天')
const shares = (n: number | null) => (n === null ? '—' : num(n) + ' 份')
</script>
<template>
  <p v-if="error" class="warn">{{ error }}</p>
  <p v-else-if="loading && !reports.size">正在读取账号池…</p>
  <ZEmpty v-else-if="!members.length && !full" title="当前范围没有付费订阅账号" />
  <template v-else>
    <ZCard v-if="members.length" title="在册账号交付">
      <template #actions
        ><InfoDialog title="周期如何计算">
          <p>
            未登记的账号自动读取近 45 天内 CPR
            保留的记录。首次到末次成功的跨度包含空闲日，每个有成功请求的日期计一个活跃日。历史越短，可见跨度越短。
          </p>
          <p>
            登记后按开始日至最后有效日或今天统计，最多读取 366
            天。停用、闲置和提前重置不会自动判定失效、挽留或使用了重置卡。
          </p>
          <p>
            同套餐内每消耗 100
            个百分点算一份周额度。首条读数仅作基线，断档和重置不跨段累计。混合套餐按观测档位分别汇总。
          </p>
          <p>
            利用率按已结束周窗的最后可信已用百分比等权平均。未用份数是上限，未结束、发生回退或提前重置的周期不参与。
          </p>
          <p>
            已登记的账号按首笔采购价、历史卡费、追加续费与重置卡合计，扣除退款。包含历史账号的合并采购请看采购账本。日均支出从登记开始日至最后有效日或今天，包含首尾日和闲置日。自动观测按已设购买价格估算一次，超期不自动续费。其余费用未知。周期采购合计与期间收支分开计算。API
            等价值按最新保存的价格重算，未设置时使用目录价。排名仅比较有对应成本的账号。
          </p>
        </InfoDialog></template
      >
      <div class="stack">
        <p v-if="lines.some((a) => a.r.archiveError)" class="warn">
          部分交付快照未保存，请重新计算后核对。
        </p>
        <div class="line">
          <div class="controls" aria-live="polite">
            <ZTag type="info">自动观测 {{ lines.length - pool.manual }} 个</ZTag
            ><ZTag v-if="pool.manual">已登记 {{ pool.manual }} 个</ZTag>
            <small v-if="lines.length">数据读取于 {{ time(updated) }}</small>
            <span v-if="pending"
              >{{ lines.length ? '后台更新' : '正在读取' }} {{ members.length - pending }} /
              {{ members.length }}</span
            >
            <span class="warn" v-if="partial || pool.limited || failed.size">部分数据不完整</span>
            <ZButton v-if="failed.size" :disabled="!!pending" @click="retry++"
              >重试 {{ failed.size }} 个失败账号</ZButton
            >
          </div>
          <span>有价格和成功请求即自动估算，默认 30 天。仅需确认变动。</span>
        </div>
        <div class="money-grid finance-grid" v-if="lines.length">
          <div>
            <span>活跃账号日</span><strong>{{ num(pool.active) }}</strong>
          </div>
          <div>
            <span>成功请求</span><strong>{{ num(pool.success) }}</strong>
          </div>
          <div>
            <span>CPR 记录金额</span><strong>{{ pool.known ? amount(pool.usd) : '—' }}</strong
            ><small v-if="pool.usage">{{ num(pool.known) }} / {{ num(pool.usage) }} 条 USD</small>
          </div>
          <div>
            <span>现价 API 等价值</span
            ><strong>{{ pool.priced ? amount(pool.reference) : '—' }}</strong>
            <small>已计价 {{ num(pool.priced) }} / {{ num(pool.usage) }} 条</small>
          </div>
          <div>
            <span>采购投入 · 已计 {{ pool.costed }} 个</span>
            <strong>{{ pool.costed ? amount(pool.work, '¥') : '—' }}</strong>
            <small v-if="pool.costed > pool.manual"
              >含 {{ pool.costed - pool.manual }} 个估算
              {{ amount(pool.work - pool.paid, '¥') }}</small
            >
          </div>
        </div>
        <div class="controls" v-if="lines.length">
          <ZButton v-if="!details" :disabled="!!pending" @click="details = true"
            >读取周额度与重置</ZButton
          >
          <span v-if="lines.some((a) => a.r.cacheError)" class="warn">部分日汇总未缓存</span>
          <template v-if="pool.plans.length || details"
            >累计周额度
            <ZTag v-for="[plan, n] in pool.plans" :key="plan"
              >{{ planName(plan) }} · {{ shares(n) }}</ZTag
            ><span v-if="!pool.plans.length">暂无可比较的观测</span></template
          >
        </div>
        <div class="line" v-for="[plan, u] in pool.finished" :key="plan">
          <b>{{ planName(plan) }} · 已结束 {{ u.n }} 周</b>
          <span>利用率 ≥ {{ num(u.used / u.n) }}%</span
          ><span>未用 ≤ {{ num(u.n - u.used / 100) }} 份</span>
        </div>
      </div></ZCard
    >
    <details v-if="lines.length" class="delivery-tools">
      <summary>交付明细与批量登记 · {{ lines.length }} 个账号</summary>
      <ZCard title="账号交付明细">
        <template #actions
          ><div class="controls">
            <ZButton
              variant="link"
              :disabled="!!pending || loading || partial || !eligible.length || registering"
              @click="openBatch"
              >批量登记</ZButton
            >
            <ZInput
              class="search"
              type="search"
              aria-label="搜索周期账号"
              placeholder="账号名称或 ID"
              clearable
              v-model="term"
            />
            <ZSelect
              class="filter"
              aria-label="周期排序"
              v-model="sort"
              :options="
                [
                  '活跃天数',
                  '统计天数',
                  '累计投入',
                  '日均支出',
                  '交付价值',
                  ...(details ? ['周额度', '每份周额度成本'] : []),
                  '成功请求',
                  '每活跃日成本',
                ].map((value) => ({
                  label: value + (value.endsWith('成本') || value === '日均支出' ? ' ↑' : ' ↓'),
                  value,
                }))
              "
            /></div
        ></template>
        <Paged :items="rows" label="周期账号" :key="term + sort" v-slot="{ rows: items }">
          <ZTable
            :data="items"
            :columns="
              compact
                ? [{ key: 'name', label: '账号与用量', kind: 'custom' }]
                : [
                    { key: 'name', label: '账号', kind: 'custom', minWidth: 180 },
                    { key: 'observed', label: '统计天数', kind: 'numeric' },
                    { key: 'active', label: '活跃天数', kind: 'numeric' },
                    { key: 'tokens', label: '交付 Token', kind: 'numeric' },
                    { key: 'daily', label: '日均成本', kind: 'numeric' },
                    ...(details
                      ? [{ key: 'shares', label: '周额度', kind: 'numeric' as const }]
                      : []),
                    { key: 'usd', label: '交付价值', kind: 'numeric' },
                    { key: 'work', label: '累计投入', kind: 'numeric' },
                  ]
            "
          >
            <template #name="{ row }">
              <div class="controls">
                <ZButton
                  class="account-link"
                  type="primary"
                  variant="link"
                  :title="row.name"
                  :disabled="loading"
                  @click="selected = row.id"
                  ><span class="ellipsis">{{ row.name }}</span></ZButton
                >
              </div>
              <small>
                {{ row.stats.ended ? '已结束' : row.r.purchase ? '持续统计' : '自动观测' }}
                <template v-if="failed.has(row.id)"> · 上次数据</template>
                <template v-if="row.r.purchase?.replaces"> · 补号</template>
                <template v-if="row.stats.extraActive">
                  · 超期 {{ row.stats.extraActive }} 天</template
                >
                <template v-if="!row.enabled"> · 已停用</template>
                <template v-if="row.limited"> · 部分数据</template>
              </small>
              <small v-if="details && (compact || sort.endsWith('成本'))"
                >每活跃日 {{ amount(row.stats.activeCost, '¥') }} · 每份周额度
                {{ amount(row.stats.shareCost, '¥') }}</small
              >
              <template v-if="compact"
                ><span
                  >统计 {{ days(row.stats.elapsed) }} · 活跃 {{ days(row.r.active) }} ·
                  {{ row.r.tokens ? num(row.r.input + row.r.output) : '—' }} Token · 日均
                  {{ amount(row.stats.dailyRate, '¥') }}</span
                >
                <small
                  ><template v-if="details">周额度 {{ shares(row.stats.shares) }} · </template>
                  <template v-if="row.stats.utilization !== null"
                    >· 利用率 ≥ {{ num(row.stats.utilization) }}% </template
                  >交付 {{ row.r.priced ? amount(row.r.reference ?? null) : '—' }} ·
                  {{ row.r.purchase ? '投入' : '估算' }} {{ amount(row.stats.work, '¥')
                  }}<template v-if="row.r.purchase?.last"> · 已结算</template></small
                ></template
              >
            </template>
            <template #observed="{ row }">{{ days(row.stats.elapsed) }}</template
            ><template #active="{ row }">{{ days(row.r.active) }}</template
            ><template #tokens="{ row }"
              >{{ row.r.tokens ? num(row.r.input + row.r.output) : '—'
              }}<small>{{ row.r.tokens }} / {{ row.r.usage }} 条</small></template
            >
            <template #daily="{ row }"
              >{{ amount(row.stats.dailyRate, '¥')
              }}<small>{{
                row.stats.ended ? '结算' : row.stats.extraActive ? '超期平均' : '预计'
              }}</small></template
            >
            <template #shares="{ row }"
              >{{ shares(row.stats.shares)
              }}<small v-if="row.stats.utilization !== null"
                >利用率 ≥ {{ num(row.stats.utilization) }}%</small
              ></template
            ><template #usd="{ row }"
              >{{ row.r.priced ? amount(row.r.reference ?? null) : '—'
              }}<small>现价 API · {{ row.r.priced ?? 0 }} / {{ row.r.usage }} 条</small></template
            >
            <template #work="{ row }"
              >{{ amount(row.stats.work, '¥') }}
              <small v-if="row.r.purchase">实付扣退款</small>
              <small v-else>{{ row.stats.work !== null ? '单次估算' : '未登记' }}</small>
            </template>
          </ZTable></Paged
        ></ZCard
      >
    </details>
    <p v-if="archiveError" class="warn">历史账号暂不可用，当前显示在册账号。</p>
    <PurchaseBook
      v-if="full && !archiveError"
      :accounts="members"
      :current="liveReports"
      :history="history"
      :pending="!!pending || !!failed.size || historyLoading"
      :end="end"
      @updated="updateHistory"
      @open="(id) => (selected = id)"
    />
    <ZDialog
      title="批量登记首购"
      width="39rem"
      :model-value="batch"
      :draggable="false"
      @update:model-value="
        (v) => {
          if (!v && !registering) batch = false
        }
      "
    >
      <div class="stack" v-if="batch">
        <template v-if="!submitted">
          <div class="line">
            <div>
              <small>首购单价 · 元</small
              ><ZInputNumber
                v-model="price"
                aria-label="首购单价"
                :precision="2"
                :min="0"
                :max="1000000"
              />
            </div>
            <strong>合计 {{ amount(price * targets.length, '¥') }}</strong>
          </div>
          <small
            >只登记当前搜索范围内历史读取完整的未登记账号。起日取各自首次成功日，无成功记录时取今天。单独修正日期请在账号详情中登记。</small
          >
          <div class="line">
            <b>已选 {{ targets.length }} / {{ eligible.length }} 个</b>
            <ZButton variant="link" @click="chooseAll">{{
              targets.length === eligible.length ? '取消全选' : '全选'
            }}</ZButton>
          </div>
          <Paged :items="eligible" label="批量登记账号" v-slot="{ rows: items }">
            <div v-for="a in items" :key="a.id" class="line pick">
              <ZCheckbox
                :model-value="chosen.has(a.id)"
                @update:model-value="(v) => (v ? chosen.add(a.id) : chosen.delete(a.id))"
              >
                <template #label>{{ a.name }}</template>
              </ZCheckbox>
              <small>{{ dateText(a.stats.start ?? a.r.today) }} 起</small>
            </div>
          </Paged>
          <div class="line">
            <ZButton @click="batch = false">取消</ZButton>
            <ZButton type="primary" :disabled="!ready" @click="register"
              >确认登记 {{ targets.length }} 个账号</ZButton
            >
          </div>
        </template>
        <template v-else>
          <b aria-live="polite"
            >{{ registering ? '正在登记' : '登记结果' }} · 已确认 {{ saved }} /
            {{ chosen.size }} 个</b
          >
          <p class="warn" v-if="uncertain.length">
            未确认保存，未自动重试。请先重新读取并核对以下账号。
          </p>
          <small v-for="(name, i) in uncertain" :key="'u' + i">{{ name }}</small>
          <p class="warn" v-if="unread.length">
            已保存但暂未能重新读取 {{ unread.length }} 个账号。
          </p>
          <small v-for="(name, i) in unread" :key="'r' + i">{{ name }}</small>
          <small v-if="!registering && attempted < chosen.size"
            >有 {{ chosen.size - attempted }} 个账号因范围或状态变化未提交。</small
          >
          <div class="line">
            <span /><ZButton v-if="!registering" @click="batch = false">完成</ZButton>
          </div>
        </template>
      </div>
    </ZDialog>
    <ZDialog
      :model-value="!!current"
      :title="current?.name || '账号周期'"
      width="49rem"
      :draggable="false"
      @update:model-value="
        (v) => {
          if (!v && !saving) selected = ''
        }
      "
    >
      <Lifespan
        v-if="current"
        :key="current.id"
        :initial="current.r"
        :origins="full ? origins : undefined"
        @origin-updated="updateHistory"
        @updated="(r) => reports.set(r.id, r)"
        @busy="saving = $event"
      />
    </ZDialog>
  </template>
</template>
<style scoped>
.delivery-tools summary {
  color: var(--accent);
  cursor: pointer;
  padding: 8px 12px;
  font-weight: 550;
}

.pick {
  border-bottom: 1px solid var(--edge);
  padding-bottom: 8px;
  overflow-wrap: anywhere;
}
.pick > * {
  min-width: 0;
  max-width: 100%;
}
</style>
