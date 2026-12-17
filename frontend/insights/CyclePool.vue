<script setup lang="ts">
import { computed, ref, watch, shallowReactive } from 'vue'
import { ZCard, ZButton, ZDialog, ZTable, ZTag, ZSelect, ZInput, ZEmpty } from '@codex-proxy/ui'
import { trackDialogViewport } from '../src/dialogViewport'
import { readDelivery, previousDelivery, recomputation } from './reports'
import { type Account, num, planName, time } from './metrics'
import { lifeStats, dateText, localDay, type LifeReport } from './lifespan'
import { amount } from './economics'
import { useCompactTable } from './layout'
import Lifespan from './Lifespan.vue'
import Paged from './Paged.vue'
import InfoDialog from './InfoDialog.vue'
const props = defineProps<{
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
watch(
  [
    scope,
    () => props.end,
    () => props.loading,
    () => props.error,
    retry,
    recomputation,
    () => props.syncNumber,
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
    selected.value = ''
    for (const a of members.value) {
      const id = a.row.id
      const entry = previousDelivery(id, offset)
      if (entry) {
        reports.set(id, entry.report)
        updated.value = Math.min(updated.value, entry.at)
      }
      if (
        !entry ||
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
        reports.delete(id)
        failed.add(id)
      }
      if (--pending.value === 0) {
        updated.value = Math.min(
          Date.now(),
          ...Array.from(reports.keys(), (k) => previousDelivery(k, offset)?.at ?? now),
        )
      }
    }
    let index = 0
    async function readOne() {
      while (!stopped && index < ids.length) {
        const id = ids[index++]
        try {
          const [r] = await readDelivery([id], offset)
          finish(id, r)
        } catch {
          finish(id)
        }
      }
    }
    async function read() {
      if (ids.length > 1 && ids.length <= 16 && ids.length === members.value.length && !retryOnly) {
        try {
          const rows = await readDelivery(ids, offset)
          for (const r of rows) finish(r.id, r)
          return
        } catch {
          // A capped or unavailable batch can still be read through account filters.
        }
      }
      for (let i = 0; i < Math.min(3, ids.length); i++) void readOne()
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
    sort.value === '每份周额度成本'
      ? -(a.stats.shareCost ?? Infinity)
      : sort.value === '每活跃日成本'
        ? -(a.stats.activeCost ?? Infinity)
        : sort.value === '观测跨度'
          ? (a.stats.observed ?? -1)
          : sort.value === '周额度'
            ? (a.stats.shares ?? -1)
            : sort.value === '成功请求'
              ? a.r.success
              : a.r.active
  return lines.value
    .filter((a) => (a.name + ' ' + a.id).toLowerCase().includes(q))
    .sort((a, b) => metric(b) - metric(a) || a.name.localeCompare(b.name))
})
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
    if (r.purchase) manual++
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
  <ZEmpty v-else-if="!members.length" title="当前范围没有付费订阅账号" />
  <template v-else>
    <ZCard title="账号池周期">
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
            已登记的账号使用采购价加卡费。自动观测跨度在约定天数内且已设采购价时，按购入一次估算。其余费用未知。周期采购合计与期间收支分开计算。API
            等价值按最新保存的价格重算，未设置时使用目录价。排名仅比较有对应成本的账号。
          </p>
        </InfoDialog></template
      >
      <div class="stack">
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
          <span>自动观测近 45 天，以 CPR 留存为限</span>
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
            <span>采购估算 · {{ pool.costed }} / {{ lines.length }} 个</span
            ><strong>{{ pool.costed ? amount(pool.work, '¥') : '—' }}</strong>
          </div>
        </div>
        <div class="controls" v-if="lines.length">
          累计周额度
          <ZTag v-for="[plan, n] in pool.plans" :key="plan"
            >{{ planName(plan) }} · {{ shares(n) }}</ZTag
          ><span v-if="!pool.plans.length">暂无可比较的观测</span>
        </div>
        <div class="line" v-for="[plan, u] in pool.finished" :key="plan">
          <b>{{ planName(plan) }} · 已结束 {{ u.n }} 周</b>
          <span>利用率 ≥ {{ num(u.used / u.n) }}%</span
          ><span>未用 ≤ {{ num(u.n - u.used / 100) }} 份</span>
        </div>
      </div></ZCard
    >
    <ZCard title="账号交付" v-if="lines.length">
      <template #actions
        ><div class="controls">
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
              ['活跃天数', '观测跨度', '周额度', '成功请求', '每份周额度成本', '每活跃日成本'].map(
                (value) => ({
                  label: value + (value.endsWith('成本') ? ' ↑' : ' ↓'),
                  value,
                }),
              )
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
                  { key: 'observed', label: '观测跨度', kind: 'numeric' },
                  { key: 'active', label: '活跃天数', kind: 'numeric' },
                  { key: 'success', label: '成功请求', kind: 'numeric' },
                  { key: 'shares', label: '周额度', kind: 'numeric' },
                  { key: 'utilization', label: '利用率下界', kind: 'numeric' },
                  { key: 'usd', label: 'CPR 金额', kind: 'numeric' },
                  { key: 'work', label: '采购估算', kind: 'numeric' },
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
                :disabled="!!pending || loading"
                @click="selected = row.id"
                ><span class="ellipsis">{{ row.name }}</span></ZButton
              >
              <ZTag v-if="row.r.purchase" size="small">{{
                row.r.purchase.last != null ? '已结束' : '已登记'
              }}</ZTag>
              <ZTag v-if="!row.enabled" size="small">停用</ZTag>
              <ZTag v-if="row.limited" type="warning" size="small">部分</ZTag>
            </div>
            <small v-if="row.r.priced"
              >现价 API {{ amount(row.r.reference ?? null) }} · {{ row.r.priced }}/{{
                row.r.usage
              }}
              条</small
            >
            <small v-if="row.r.purchase && !row.r.purchase.last"
              >含挽留期预计至 {{ dateText(row.stats.deadline!) }}</small
            >
            <small v-if="compact || sort.endsWith('成本')"
              >每活跃日 {{ amount(row.stats.activeCost, '¥') }} · 每份周额度
              {{ amount(row.stats.shareCost, '¥') }}</small
            >
            <template v-if="compact"
              ><span
                >跨度 {{ days(row.stats.observed) }} · 活跃 {{ days(row.r.active) }} ·
                {{ num(row.r.success) }} 次成功</span
              >
              <small
                >周额度 {{ shares(row.stats.shares) }}
                <template v-if="row.stats.utilization !== null"
                  >· 利用率 ≥ {{ num(row.stats.utilization) }}% </template
                >· CPR {{ row.r.known ? amount(row.r.usd) : '—' }} · 采购
                {{ amount(row.stats.work, '¥') }}</small
              ></template
            >
          </template>
          <template #observed="{ row }">{{ days(row.stats.observed) }}</template
          ><template #active="{ row }">{{ days(row.r.active) }}</template
          ><template #success="{ row }">{{ num(row.r.success) }}</template>
          <template #shares="{ row }">{{ shares(row.stats.shares) }}</template
          ><template #utilization="{ row }">{{
            row.stats.utilization === null ? '—' : num(row.stats.utilization) + '%'
          }}</template
          ><template #usd="{ row }">{{ row.r.known ? amount(row.r.usd) : '—' }}</template
          ><template #work="{ row }">{{ amount(row.stats.work, '¥') }}</template>
        </ZTable></Paged
      ></ZCard
    >
    <ZDialog
      :model-value="!!current"
      :title="current?.name || '账号周期'"
      width="58rem"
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
        @updated="(r) => reports.set(r.id, r)"
        @busy="saving = $event"
      />
    </ZDialog>
  </template>
</template>
