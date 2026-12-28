<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ZCard, ZButton, ZInput, ZDialog, ZSelect, ZTag } from '@codex-proxy/ui'
import { trackDialogViewport } from '../src/dialogViewport'
import { type Account, num, planName } from './metrics'

import { patchHistory } from './reports'
import {
  dateText,
  lifeStats,
  localDay,
  reasons,
  replacementOptions,
  historicalName,
  type LifeReport,
} from './lifespan'
import {
  projectedPurchase,
  dailyCosts,
  purchaseGroups,
  purchaseTotals,
  resetGroups,
  survival,
} from './purchaseBook'
import { amount } from './economics'
import Lifespan from './Lifespan.vue'
import Paged from './Paged.vue'
const props = defineProps<{
  accounts: Account[]
  current: LifeReport[]
  history: LifeReport[]
  pending: boolean
  end: number
}>()
const emit = defineEmits<{ updated: [r: LifeReport]; open: [id: string, predecessor?: string] }>()
const offset = -new Date().getTimezoneOffset()
const saved = computed(() => [...props.current, ...props.history])
const saving = ref(false),
  selection = ref<LifeReport>()
const predecessor = ref('')
const chooseTarget = ref<HTMLElement>()
watch(
  predecessor,
  (id) => {
    if (id) chooseTarget.value?.scrollIntoView({ block: 'center' })
  },
  { flush: 'post' },
)
const targets = computed(() =>
  props.current.filter(
    (r) =>
      !r.purchase?.replaces &&
      !r.purchase?.last &&
      !r.closure &&
      r.id !== predecessor.value &&
      replacementOptions(saved.value, r.id, name).some((o) => o.value === predecessor.value),
  ),
)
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
const roster = computed(() => new Map(props.accounts.map((a) => [a.row.id, a.row])))
const historical = computed(() => new Map(props.history.map((r) => [r.id, historicalName(r)])))
const name = (id: string) =>
  roster.value.get(id)?.name ?? historical.value.get(id) ?? '补录 · ' + id.slice(-6)
const money = (n: number | null) => amount(n, '¥')
const stamp = (t: number) =>
  new Date(t).toLocaleString('zh-CN', {
    month: 'numeric',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  })
watch(
  () => !!selection.value,
  (v, _, cleanup) => {
    if (v) cleanup(trackDialogViewport())
  },
)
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
function open(r: LifeReport) {
  if (live.value.has(r.id)) emit('open', r.id)
  else selection.value = props.history.find((item) => item.id === r.id)
}
function updated(r: LifeReport) {
  selection.value = r
  patchHistory(r)
  emit('updated', r)
  category.value = '*'
  if (r.id.startsWith('manual-')) {
    query.value = r.id
    filter.value = '全部'
  }
}
const parents = computed(() => replacementOptions(saved.value, selection.value?.id ?? '', name))
const groups = computed(() =>
  purchaseGroups(saved.value.map((r) => projectedPurchase(r, props.end))),
)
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
const automatic = computed(() =>
  registered.value.filter((r) => r.estimated || (!r.purchase && r.closure && r.defaults?.[0])),
)
const estimated = computed(() =>
  automatic.value.reduce((n, r) => n + (r.purchase?.price ?? r.defaults?.[0] ?? 0), 0),
)
defineExpose({ inspect: open })
const filter = ref('全部')
const order = ref('最近开始')
const status = (r: LifeReport) => {
  const why = r.purchase?.reason ?? r.closure?.reason
  if (why) return reasons[why]
  if (r.purchase?.last) return '已结束'
  if (r.id.startsWith('manual-')) return '手工补记'
  if (!live.value.has(r.id))
    return !roster.value.has(r.id)
      ? '已移除 · 待核对'
      : r.identity?.freeSince
        ? '转 Free'
        : '待核对'
  return props.accounts.find((a) => a.row.id === r.id)?.row.enabled ? '在册' : '停用'
}
function chain(items: LifeReport[], root: LifeReport) {
  const next = new Map(items.map((r) => [r.purchase?.replaces, r]))
  const rows = new Set<LifeReport>()
  let cursor: LifeReport | undefined = root
  while (cursor && !rows.has(cursor)) {
    rows.add(cursor)
    cursor = next.get(cursor.id)
  }
  return [...new Set([...rows, ...items])]
}
const search = (r: LifeReport) =>
  [name(r.id), status(r), r.identity?.label, r.note, r.purchase?.batch, r.purchase?.source, r.id]
    .join(' ')
    .toLowerCase()
    .includes(query.value.trim().toLowerCase())
function charges(r: LifeReport) {
  const list = r.purchase?.charges ?? []
  const renew = list.filter((c) => c.kind === 'renewal').length
  const refund = list.filter((c) => c.kind === 'refund').reduce((n, c) => n + c.amount, 0)
  const cards = list.filter((c) => c.kind === 'card').length
  return [
    renew ? '续费 ' + renew + ' 次' : '',
    refund ? '退款 ' + money(refund) : '',
    cards ? '重置 ' + cards + ' 次' : '',
  ]
    .filter(Boolean)
    .join(' · ')
}
const latest = (items: LifeReport[]) =>
  Math.max(...items.map((r) => r.purchase?.start ?? r.closure?.last ?? 0))
const displayed = computed(() =>
  filtered.value
    .filter((g) => g.items.some(search))
    .filter((g) => {
      switch (filter.value) {
        case '补号接续':
          return g.items.length > 1
        case '续费':
          return g.items.some((r) => r.purchase?.charges?.some((c) => c.kind === 'renewal'))
        case '退款':
          return g.items.some((r) => r.purchase?.charges?.some((c) => c.kind === 'refund'))
        case '历史账号':
          return g.items.some((r) => r.archived)
        case '待核对':
          return g.items.some(
            (r) =>
              r.partial ||
              r.estimated ||
              !r.purchase ||
              status(r).includes('待核对') ||
              status(r) === '转 Free',
          )
        default:
          return true
      }
    })
    .sort((a, b) =>
      order.value === '净投入最高'
        ? b.stats.net - a.stats.net
        : order.value === '账号名称'
          ? name(a.id).localeCompare(name(b.id))
          : latest(b.items) - latest(a.items),
    ),
)
const missing = computed(() => {
  const ids = new Set(registered.value.map((r) => r.id))
  return saved.value.filter(
    (r) => !ids.has(r.id) && search(r) && (filter.value !== '历史账号' || r.archived),
  )
})
const canAdd = computed(
  () => !!query.value.trim() && category.value === '*' && !saved.value.some(search),
)
const resets = computed(() =>
  resetGroups([
    ...registered.value,
    ...(category.value === '*'
      ? props.current.filter((r) => !r.purchase && !registered.value.some((a) => a.id === r.id))
      : []),
  ]),
)
const natural = ref(false)
const rolling = computed(() => dailyCosts(registered.value))
const daily = computed(() => (natural.value ? dailyCosts(registered.value, offset) : rolling.value))
const dated = computed(() => registered.value.some((r) => r.periods))
const peak = computed(() => Math.max(0.01, ...daily.value.map((d) => Math.abs(d.total))))
const rates = computed(() => [7, 14, 30].map((n) => survival(registered.value, n)))
</script>
<template>
  <div class="stack book">
    <ZCard title="采购台账">
      <div class="stack">
        <div class="controls">
          <ZSelect
            v-if="categories.length > 1 || category !== '*'"
            class="filter"
            aria-label="来源与批次"
            v-model="category"
            :options="[
              { label: '全部来源和批次', value: '*' },
              ...categories.map((value) => ({ value, label: value })),
            ]"
          />

          <ZInput aria-label="查找采购" placeholder="名称、ID、状态、来源或批次" v-model="query" />
          <ZSelect
            class="filter"
            aria-label="采购状态"
            v-model="filter"
            :options="
              ['全部', '补号接续', '续费', '退款', '历史账号', '待核对'].map((value) => ({
                value,
                label: value,
              }))
            "
          />
          <ZSelect
            class="filter"
            aria-label="采购排序"
            v-model="order"
            :options="
              ['最近开始', '净投入最高', '账号名称'].map((value) => ({ value, label: value }))
            "
          />
        </div>
        <div v-if="predecessor" class="line" ref="chooseTarget">
          <b>{{ name(predecessor) }} →</b>
          <ZSelect
            v-if="targets.length"
            class="filter"
            filterable
            aria-label="选择接替账号"
            placeholder="选择在册接替账号"
            :model-value="''"
            :options="targets.map((r) => ({ value: r.id, label: name(r.id) }))"
            @update:model-value="
              (id) => {
                if (id) {
                  emit('open', String(id), predecessor)
                  predecessor = ''
                }
              }
            "
          />
          <small v-else>没有可用的在册接替账号。</small
          ><ZButton @click="predecessor = ''">取消接续</ZButton>
        </div>
        <small
          >显示 {{ displayed.length }} 笔 ·
          按原号归并，点账号查看或登记费用。下方汇总只受来源和批次影响。</small
        >
        <Paged v-if="displayed.length" label="采购记录" :items="displayed" v-slot="{ rows }">
          <div class="ledger head">
            <b>账号 / 来源</b><b>状态 / 有效期</b><b>交付 / 活跃</b><b>净投入 / 依据</b>
          </div>
          <div v-for="g in rows" :key="g.id" class="deal">
            <div v-if="g.items.length > 1" class="line chain-total">
              <b>原号与 {{ g.items.length - 1 }} 次接续</b>
              <span
                >{{ g.stats.unknownPrice ? '已知小计' : '合计' }} {{ money(g.stats.net) }} · 每百万
                Token {{ money(g.stats.million) }} · 每份周额度 {{ money(g.stats.unit) }}</span
              >
            </div>
            <div class="ledger" v-for="(r, i) in chain(g.items, g.root)" :key="r.id">
              <div>
                <small v-if="i">↳ 第 {{ i }} 次接续</small
                ><ZButton variant="link" @click="open(r)">{{ name(r.id) }}</ZButton>
                <ZButton
                  size="small"
                  v-if="
                    (r.archived || r.purchase?.last || r.closure) &&
                    !saved.some((child) => child.purchase?.replaces === r.id)
                  "
                  :disabled="pending"
                  @click="predecessor = r.id"
                  >安排接续</ZButton
                >
                <small>{{
                  [r.purchase?.source, r.purchase?.batch].filter(Boolean).join(' · ') || r.note
                }}</small>
              </div>
              <div>
                {{ status(r)
                }}<small
                  >{{ r.purchase ? dateText(r.purchase.start) : '起日未知' }} 至
                  {{
                    r.purchase?.last
                      ? dateText(r.purchase.last)
                      : r.closure
                        ? dateText(r.closure.last)
                        : '未结'
                  }}</small
                >
              </div>
              <div>
                {{
                  r.partial || r.truncated
                    ? '交付不完整'
                    : r.tokens
                      ? '交付 ' + num(r.input + r.output) + ' Token'
                      : '暂无用量'
                }}<small>{{
                  r.end ? '活跃 ' + r.active + ' 天 · 截至 ' + stamp(r.end) : '暂无交付快照'
                }}</small>
              </div>
              <div>
                <b v-if="!r.purchase && r.defaults?.[0]">历史价估算 {{ money(r.defaults[0]) }}</b
                ><b v-else>{{ money(lifeStats(r).work) }}</b>
                <small
                  >{{
                    r.estimated
                      ? '估算'
                      : !r.purchase
                        ? r.defaults?.[0]
                          ? '未登记实付'
                          : '原价待核对'
                        : r.purchase.replaces
                          ? r.purchase.price
                            ? '补号差价'
                            : '免费补号'
                          : '实付'
                  }}<template v-if="r.purchase?.charges?.length">
                    · {{ charges(r) }}</template
                  ></small
                >
              </div>
            </div>
          </div>
        </Paged>
        <small v-else>当前条件下无采购记录。</small>
        <template
          v-if="
            missing.length && category === '*' && ['全部', '待核对', '历史账号'].includes(filter)
          "
        >
          <b>未登记采购 · {{ missing.length }} 个</b>
          <Paged label="未登记" :items="missing" v-slot="{ rows }">
            <div v-for="r in rows" :key="r.id" class="line">
              <span>{{ name(r.id) }} · {{ status(r) }} {{ r.note }}</span>
              <ZButton
                v-if="r.archived && !saved.some((v) => v.purchase?.replaces === r.id)"
                size="small"
                :disabled="pending"
                @click="predecessor = r.id"
                >安排接续</ZButton
              ><ZButton size="small" @click="open(r)">{{
                r.archived ? '查找与补全' : '登记采购'
              }}</ZButton>
            </div>
          </Paged>
        </template>
        <small v-if="!canAdd">遗漏了旧账？先在全部来源下搜索原账号，找不到时可手动补记。</small>
        <div v-else class="line">
          <small>未找到匹配账号。请先核对原 ID，补记会新建独立账目，无法找回请求或恢复账号。</small>
          <ZButton :disabled="pending" @click="manual">手动补记采购</ZButton>
        </div>
      </div>
    </ZCard>
    <ZCard title="采购成本 · 含历史账号">
      <div class="stack">
        <small v-if="pending" class="warn">部分交付尚未读完，仅显示已读小计。</small>
        <template v-if="saved.length">
          <div class="line">
            <small
              >{{ filtered.length }} 笔采购 · {{ totals.replacements }} 个补号 ·
              {{ totals.ended }} 个已结束 · {{ totals.banned }} 个封禁</small
            >
          </div>
          <div v-if="registered.length" class="money-grid finance-grid">
            <div>
              <span>{{ totals.unknownPrice ? '已知采购小计' : '采购净投入' }}</span
              ><strong>{{ money(totals.net) }}</strong
              ><small
                >实付 {{ money(totals.paid - estimated) }} · 退款 {{ money(totals.returned)
                }}<template v-if="automatic.length"> · 估算 {{ money(estimated) }}</template></small
              >
            </div>
            <div>
              <span>近 24 小时</span><strong>{{ money(dated ? totals.periods[0] : null) }}</strong
              ><small>近 7 天日均 {{ money(dated ? totals.periods[1] / 7 : null) }}</small>
            </div>
            <div>
              <span>近 30 天采购成本</span
              ><strong>{{ money(dated ? totals.periods[2] : null) }}</strong
              ><small
                >30 天日均 {{ money(dated ? totals.periods[2] / 30 : null) }} · 已覆盖
                {{ rolling.filter((d) => d.covered).length }} 天</small
              >
            </div>
            <div>
              <span>已观测 Token</span
              ><strong>{{ totals.tokenRecords ? num(totals.input + totals.output) : '—' }}</strong
              ><small>每百万 {{ money(totals.million) }} · {{ totals.active }} 活跃账号日</small>
            </div>
          </div>
          <details v-if="registered.length">
            <summary>
              采购明细 · 估算 {{ automatic.length }} 个 · 超期 {{ totals.extra }} 天
            </summary>
            <div class="controls">
              <span>提前结清 {{ money(totals.loss) }}（已计入，退款前）</span>
              <span v-if="totals.unit != null">每份周额度 {{ money(totals.unit) }}</span>
              <span v-if="totals.hundred != null">每 $100 交付 {{ money(totals.hundred) }}</span>
              <small>按首次成功日估一笔，实付优先。超期不续摊，不含固定开销与共享补贴。</small>
            </div>
          </details>
          <small v-if="category === '*' && saved.length > registered.length"
            >未计价 {{ saved.length - registered.length }} 个</small
          >
          <small v-if="totals.unknownPrice || totals.undated" class="warn"
            >原号缺价 {{ totals.unknownPrice }} 个，缺购入日
            {{ totals.undated }} 个。缺价仅列已知小计，缺日期不摊入逐日花销。</small
          >
          <small v-if="totals.missingUsage"
            >用量缺测 {{ totals.missingUsage }} 个，缺失部分不按零计算。</small
          >
          <details v-if="daily.length">
            <summary>近 30 天逐日花销 · 近 7 天合计 {{ money(totals.periods[1]) }}</summary>
            <small
              >{{
                natural
                  ? '按本地自然日，今天仅计至报表截止时刻。'
                  : '从截止时刻往回每 24 小时一行。'
              }}调整包含卡费、提前结清及退款，只计一次。</small
            >
            <ZButton
              size="small"
              v-if="registered.every((r) => !r.purchase || r.schedule)"
              @click="natural = !natural"
              >{{ natural ? '查看滚动 24 小时' : '查看本地自然日' }}</ZButton
            >
            <Paged label="每日成本" :items="daily" :size="10" v-slot="{ rows }">
              <div class="day entry" v-for="d in rows" :key="d.end">
                <div class="line">
                  <b
                    >{{ natural ? dateText(localDay(d.start, offset)) : stamp(d.end) + ' 止' }} ·
                    {{ d.covered }} 个账号</b
                  ><b>{{ d.covered || d.adjustment ? money(d.total) : '无覆盖' }}</b>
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
          <div class="controls" v-if="rates.some((r) => r.eligible)">
            <ZTag v-for="r in rates" :key="r.days"
              >第 {{ r.days }} 天存活 {{ r.eligible ? r.reached + ' / ' + r.eligible : '—' }}</ZTag
            ><small>仅计已到观察日且有存活或结束依据的原号</small>
          </div>
        </template>
      </div>
    </ZCard>
    <ZCard v-if="resets.length" title="周额度提前变化">
      <div class="stack">
        <small
          >全部批次包含当前未登记账号。同套餐、观测区间重叠且 30
          分钟内有多个账号余量上升，或一天内新重置点相差不超过 2
          分钟且观测区间重叠时标为疑似批量重置。恢复量取读数净增，不算消耗或收入。每号最多保留最近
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
      :title="
        selection?.id.startsWith('manual-') && !selection.version
          ? '手动补记采购'
          : selection
            ? name(selection.id)
            : '采购记录'
      "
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
        :existing="saved"
        @inspect="
          (r) => {
            selection = undefined
            open(r)
          }
        "
        @origin-updated="(r) => emit('updated', r)"
        @busy="saving = $event"
        @updated="updated"
      />
    </ZDialog>
  </div>
</template>
<style scoped>
.ledger {
  display: grid;
  grid-template-columns: 1.2fr 1fr 1fr 0.7fr;
  align-items: center;
  gap: 8px 14px;
  padding: 10px 0;
}
.ledger > div {
  min-width: 0;
}
.ledger :deep(button) {
  max-width: 100%;
  white-space: normal;
  text-align: left;
  height: auto;
}
.ledger small {
  display: block;
}
.head,
.chain-total {
  background: var(--tint);
  padding: 8px;
  border-radius: 6px;
}
.deal + .deal,
.ledger + .ledger {
  border-top: 1px solid var(--edge);
}
@media (max-width: 760px) {
  .ledger {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .head {
    display: none;
  }
}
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
