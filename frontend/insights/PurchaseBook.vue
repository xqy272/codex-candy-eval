<script setup lang="ts">
import { computed, ref, watch, onUnmounted } from 'vue'
import { ZCard, ZButton, ZInput, ZDialog, ZSelect, ZTag } from '@codex-proxy/ui'
import { trackDialogViewport } from '../src/dialogViewport'
import { type Account, num, planName } from './metrics'
import { post } from './data'
import { readDelivery } from './reports'
import { dateText, lifeStats, localDay, reasons, type LifeReport } from './lifespan'
import { dailyCosts, purchaseGroups, purchaseTotals, resetGroups, survival } from './purchaseBook'
import { amount } from './economics'
import Lifespan from './Lifespan.vue'
import Paged from './Paged.vue'
const props = defineProps<{ accounts: Account[]; scope: string }>()
const offset = -new Date().getTimezoneOffset()
const saved = ref<LifeReport[]>([])
const observed = ref<LifeReport[]>([])
const missed = ref(0)
const busy = ref(false),
  failed = ref(false),
  saving = ref(false),
  selection = ref<LifeReport>()
const query = ref(''),
  category = ref('*')
const live = computed(
  () =>
    new Map(
      props.accounts
        .filter(
          (a) =>
            a.row.profile?.auth === 'oauth' &&
            !['', 'free', 'unknown'].includes(a.row.profile.plan?.trim().toLowerCase() || ''),
        )
        .map((a) => [a.row.id, a.row.name]),
    ),
)
const name = (id: string) =>
  live.value.get(id) ?? (id.startsWith('manual-') ? '补录' : '历史账号') + ' · ' + id.slice(-6)
const money = (n: number | null) => amount(n, '¥')
const stamp = (t: number) =>
  new Date(t).toLocaleString('zh-CN', {
    month: 'numeric',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  })
let revision = 0
onUnmounted(() => {
  revision++
})
async function load(refresh = false) {
  const ticket = ++revision
  busy.value = true
  failed.value = false
  try {
    if (refresh) {
      const ids = [...live.value.keys()]
      const updated: LifeReport[] = []
      let failures = 0
      for (let i = 0; i < ids.length && ticket === revision; i += 16) {
        const batch = ids.slice(i, i + 16)
        try {
          updated.push(...(await readDelivery(batch, offset)))
        } catch {
          for (const id of batch) {
            if (ticket !== revision) return
            try {
              updated.push(...(await readDelivery([id], offset)))
            } catch {
              failures++
            }
          }
        }
      }
      if (ticket !== revision) return
      missed.value = failures
      observed.value = updated
      missed.value += updated.filter(
        (r) => r.archiveError || r.partial || r.quotaPartial || r.truncated,
      ).length
    }
    const result = await post<{ rows: LifeReport[] }>('purchases', { offset })
    if (!Array.isArray(result.rows)) throw Error()
    if (ticket === revision) {
      saved.value = result.rows
      if (!categories.value.includes(category.value)) category.value = '*'
    }
  } catch {
    if (ticket === revision) failed.value = true
  } finally {
    if (ticket === revision) busy.value = false
  }
}
watch(
  () => props.scope,
  () => {
    selection.value = undefined
    saved.value = []
    observed.value = []
    void load(true)
  },
  { immediate: true },
)
watch(
  () => !!selection.value,
  (v, _, cleanup) => {
    if (v) cleanup(trackDialogViewport())
  },
)
const entries = computed(() => {
  const rows = new Map(saved.value.map((r) => [r.id, r]))
  for (const id of live.value.keys()) {
    if (!rows.has(id)) rows.set(id, blank(id))
  }
  return [...rows.values()]
})
function blank(id: string): LifeReport {
  return {
    id,
    today: localDay(Date.now(), offset),
    offset,
    version: null,
    purchase: null,
    archived: true,
    partial: true,
    quotaPartial: true,
    truncated: false,
    start: 0,
    end: 0,
    first: null,
    last: null,
    defaults: null,
    active: 0,
    cycles: [],
    requests: 0,
    success: 0,
    input: 0,
    output: 0,
    tokens: 0,
    known: 0,
    usage: 0,
    usd: 0,
    gaps: 0,
    early: 0,
    rollbacks: 0,
  }
}
function manual() {
  const id = Array.from(crypto.getRandomValues(new Uint8Array(16)), (v) =>
    v.toString(16).padStart(2, '0'),
  ).join('')
  selection.value = blank('manual-' + id)
}
async function open(r: LifeReport) {
  if (!live.value.has(r.id)) {
    selection.value = r
    return
  }
  busy.value = true
  const ticket = ++revision
  try {
    const [row] = await readDelivery([r.id], offset)
    if (ticket === revision) selection.value = row
  } catch {
    if (ticket === revision) failed.value = true
  } finally {
    if (ticket === revision) busy.value = false
  }
}
function updated(row: LifeReport) {
  selection.value = row
  if (!row.archived) observed.value = [...observed.value.filter((r) => r.id !== row.id), row]
  category.value = '*'
  void load()
}
const parents = computed(() => {
  const taken = new Set(
    saved.value.filter((r) => r.id !== selection.value?.id).map((r) => r.purchase?.replaces),
  )
  return saved.value.flatMap((r) =>
    r.purchase?.last && !taken.has(r.id) && r.id !== selection.value?.id
      ? [
          {
            value: r.id,
            label: name(r.id) + ' · ' + dateText(r.purchase.last),
            last: r.purchase.last,
          },
        ]
      : [],
  )
})
const groups = computed(() => purchaseGroups(saved.value))
const categories = computed(() => [
  ...new Set(
    groups.value.map((g) =>
      [g.root.purchase?.source || '未填来源', g.root.purchase?.batch || '未分批'].join(' / '),
    ),
  ),
])
const filtered = computed(() =>
  groups.value.filter(
    (g) =>
      category.value === '*' ||
      [g.root.purchase?.source || '未填来源', g.root.purchase?.batch || '未分批'].join(' / ') ===
        category.value,
  ),
)
const registered = computed(() => filtered.value.flatMap((g) => g.items))
const totals = computed(() => purchaseTotals(registered.value))
const pending = computed(() => entries.value.filter((r) => !r.purchase))
const search = (r: LifeReport) =>
  [name(r.id), r.purchase?.batch, r.purchase?.source, r.id]
    .join(' ')
    .toLowerCase()
    .includes(query.value.trim().toLowerCase())
const displayed = computed(() =>
  filtered.value
    .filter((g) => g.items.some(search))
    .sort((a, b) => b.root.purchase!.start - a.root.purchase!.start),
)
const resets = computed(() =>
  resetGroups([
    ...registered.value,
    ...(category.value === '*'
      ? observed.value.filter((r) => !r.purchase && !registered.value.some((a) => a.id === r.id))
      : []),
  ]),
)
const daily = computed(() => dailyCosts(registered.value))
const peak = computed(() => Math.max(0.01, ...daily.value.map((d) => Math.abs(d.total))))
const rates = computed(() => [7, 14, 30].map((n) => survival(registered.value, n)))
</script>
<template>
  <div class="stack book">
    <ZCard title="采购账本">
      <template #actions
        ><div class="controls">
          <ZButton :disabled="busy" @click="load(true)">刷新账本</ZButton
          ><ZButton type="primary" :disabled="busy || failed" @click="manual"
            >补录已移除账号</ZButton
          >
        </div></template
      >
      <div class="stack">
        <p v-if="failed" class="warn">账本读取失败，请刷新后核对。</p>
        <span v-if="busy">正在读取…</span>
        <template v-if="!failed && (!busy || saved.length)">
          <div class="line">
            <ZSelect
              class="filter"
              aria-label="来源与批次"
              v-model="category"
              :options="[
                { label: '全部来源和批次', value: '*' },
                ...categories.map((value) => ({ value, label: value })),
              ]"
            />
            <small
              >{{ filtered.length }} 笔采购 · {{ totals.replacements }} 个补号 ·
              {{ totals.ended }} 个已结束 · {{ totals.banned }} 个封禁</small
            >
          </div>
          <div v-if="registered.length" class="money-grid finance-grid">
            <div>
              <span>累计净投入</span><strong>{{ money(totals.net) }}</strong
              ><small>实付 {{ money(totals.paid) }} · 退款 {{ money(totals.returned) }}</small>
            </div>
            <div>
              <span>近 24 小时</span><strong>{{ money(totals.periods[0]) }}</strong
              ><small>近 7 天日均 {{ money(totals.periods[1] / 7) }}</small>
            </div>
            <div>
              <span>近 30 天采购成本</span><strong>{{ money(totals.periods[2]) }}</strong
              ><small
                >30 天日均 {{ money(totals.periods[2] / 30) }} · 有登记
                {{ daily.filter((d) => d.covered).length }} 天</small
              >
            </div>
            <div>
              <span>已观测 Token</span
              ><strong>{{ totals.tokenRecords ? num(totals.input + totals.output) : '—' }}</strong
              ><small>每百万 {{ money(totals.million) }} · {{ totals.active }} 活跃账号日</small>
            </div>
            <div>
              <span>提前结清 · 退款前</span><strong>{{ money(totals.loss) }}</strong
              ><small>已计入成本，含后续获补号的原号</small>
            </div>
            <div>
              <span>超期使用</span><strong>{{ totals.extra }} 天</strong
              ><small>按确认结束日或末次成功日</small>
            </div>
            <div>
              <span>每份实测周额度</span><strong>{{ money(totals.unit) }}</strong
              ><small>每 $100 交付价值 {{ money(totals.hundred) }}</small>
            </div>
          </div>
          <small
            >仅含已登记采购，包含历史账号和免费补号，不含固定开销与共享补贴。未填期限按 30
            天摊销。日均按整个所选时段计算。输入含缓存，另加输出，已读用量中 Token 完整
            {{ totals.tokenRecords }} / {{ totals.usage }} 条。交付使用最近保存的快照，用量缺测
            {{ totals.missingUsage }} 个，周额度缺测
            {{ totals.missing }} 个。跨套餐不合并周份数。</small
          >
          <p v-if="!busy && !registered.length">
            本范围暂无登记，先在下方「待登记」选择账号，或补录已移除账号。
          </p>
          <p v-if="missed" class="warn">{{ missed }} 个在册账号未能刷新交付，暂用已有快照。</p>
          <details v-if="daily.length">
            <summary>近 30 天逐日花销 · 近 7 天合计 {{ money(totals.periods[1]) }}</summary>
            <small
              >从截止时刻往回每 24
              小时一行。调整包含卡费、提前结清及退款，只计一次。无在册登记时仅显示已知调整。</small
            >
            <Paged label="每日成本" :items="daily" :size="10" v-slot="{ rows }">
              <div class="day entry" v-for="d in rows" :key="d.end">
                <div class="line">
                  <b>{{ stamp(d.end) }} 止 · {{ d.covered }} 个账号</b
                  ><b>{{ d.covered || d.adjustment ? money(d.total) : '无登记' }}</b>
                </div>
                <div class="meter">
                  <i
                    :class="{ credit: d.total < 0 }"
                    :style="{ width: (Math.abs(d.total) * 100) / peak + '%' }"
                  ></i>
                </div>
                <small>正常摊销 {{ money(d.base) }} · 调整 {{ money(d.adjustment) }}</small>
              </div>
            </Paged>
          </details>
          <div class="controls">
            <ZTag v-for="r in rates" :key="r.days"
              >第 {{ r.days }} 天存活 {{ r.eligible ? r.reached + ' / ' + r.eligible : '—' }}</ZTag
            ><small>仅计已到观察日且有存活或结束依据的原号</small>
          </div>
        </template>
      </div>
    </ZCard>
    <ZCard v-if="!failed" title="采购与补号">
      <div class="stack">
        <ZInput aria-label="查找采购" placeholder="搜索账号、来源或批次" v-model="query" />
        <small
          >先确认原号最后有效日，再打开接替账号登记补号。原号与补号合计一次采购，跨批次按原号归组。</small
        >
        <details v-if="pending.length">
          <summary>待登记 · {{ pending.length }} 个，含历史名单</summary>
          <Paged label="待登记" :items="pending.filter(search)" v-slot="{ rows }"
            ><div class="controls">
              <ZButton v-for="r in rows" :key="r.id" :disabled="busy" @click="open(r)">{{
                name(r.id)
              }}</ZButton>
            </div></Paged
          >
        </details>
        <Paged label="采购记录" :items="displayed" v-slot="{ rows }">
          <div v-for="g in rows" :key="g.id" class="entry">
            <div class="line">
              <strong
                >{{ g.root.purchase?.source || '未填来源' }} ·
                {{ g.root.purchase?.batch || '未分批' }}</strong
              >
              <span
                >净投入 {{ money(g.stats.net) }} · 每百万 Token {{ money(g.stats.million) }} ·
                每份周额度 {{ money(g.stats.unit) }}</span
              >
            </div>
            <div class="line" v-for="r in g.items" :key="r.id">
              <div>
                <ZButton variant="link" :disabled="busy" @click="open(r)">{{ name(r.id) }}</ZButton>
                <small v-if="!r.partial"
                  >交付 {{ r.tokens ? num(r.input + r.output) : '—' }} Token · 活跃
                  {{ r.active }} 天</small
                >
                <small
                  >登记 {{ lifeStats(r).elapsed }} 天 ·
                  {{ r.purchase?.last ? '结算日均' : '截至今日平均' }}
                  {{ money(lifeStats(r).calendarCost) }}</small
                >
                <small v-if="r.purchase"
                  >{{ r.purchase.replaces ? '补号' : '首购' }} · {{ dateText(r.purchase.start) }} 至
                  {{ r.purchase.last ? dateText(r.purchase.last) : '未结' }} ·
                  {{
                    r.purchase.reason
                      ? reasons[r.purchase.reason]
                      : r.purchase.last
                        ? '已结束'
                        : live.has(r.id)
                          ? '在册'
                          : '待确认'
                  }}</small
                >
              </div>
              <div>
                <b>{{ money(lifeStats(r).work) }}</b
                ><small>{{ r.end ? '交付截至 ' + stamp(r.end) : '暂无交付快照' }}</small>
              </div>
            </div>
          </div>
        </Paged>
      </div>
    </ZCard>
    <ZCard v-if="!failed" title="周额度提前变化">
      <div class="stack">
        <small
          >全部批次包含当前未登记账号。同套餐、观测区间重叠且 30
          分钟内有多个账号余量上升时标为疑似批量重置。恢复量取读数净增，不算消耗或收入。每号最多保留最近
          64 次。</small
        >
        <Paged label="提前变化" :items="resets" v-slot="{ rows }">
          <details v-for="(g, i) in rows" :key="i" class="entry">
            <summary>
              {{ stamp(g.at) }} · {{ planName(g.plan) }} ·
              {{
                g.events.length > 1
                  ? '疑似批量重置 · ' + g.events.length + ' 个'
                  : g.restored
                    ? '单号恢复'
                    : '时间调整'
              }}
              · {{ g.restored ? '恢复 ' + num(g.restored / 100) + ' 份' : '恢复量未知' }}
            </summary>
            <div v-for="e in g.events" :key="e.id" class="line">
              <span>{{ name(e.id) }} · 原定 {{ stamp(e.expected) }} → {{ stamp(e.next) }}</span
              ><b>{{ e.restored === null ? '—' : '+' + num(e.restored) + ' 点' }}</b>
            </div>
          </details>
        </Paged>
      </div>
    </ZCard>
    <ZDialog
      width="49rem"
      :title="selection ? name(selection.id) : '采购记录'"
      :draggable="false"
      :model-value="!!selection"
      @update:model-value="
        (v) => {
          if (!v && !saving) selection = undefined
        }
      "
    >
      <Lifespan
        v-if="selection"
        :key="selection.id"
        :initial="selection"
        :origins="parents"
        @busy="saving = $event"
        @updated="updated"
      />
    </ZDialog>
  </div>
</template>
<style scoped>
.book {
  overflow-wrap: anywhere;
  font-variant-numeric: tabular-nums;
}
.entry {
  border-top: 1px solid var(--edge);
  padding: 12px 0;
  display: grid;
  gap: 8px;
}
.meter {
  background: var(--tint);
  border-radius: 4px;
  overflow: hidden;
}
.meter i {
  display: block;
  height: 5px;
  background: var(--accent);
}
.meter .credit {
  background: var(--signal);
}
.book small {
  display: block;
  color: var(--muted);
  margin-top: 4px;
}
.book summary {
  cursor: pointer;
  color: var(--accent);
  margin-bottom: 10px;
}
.book .line > * {
  min-width: 0;
  max-width: 100%;
}
</style>
