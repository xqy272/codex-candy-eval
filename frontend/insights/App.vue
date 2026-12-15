<script setup lang="ts">
import { ref, computed, watch, nextTick, onUnmounted } from 'vue'
import { trackDialogViewport } from '../src/dialogViewport'
import { usePool } from './data'
import { deferredCheck, needsCheck, type Outcome } from './refresh'
import {
  summarize,
  inspect,
  label,
  planName,
  time,
  num,
  hour,
  windows,
  type Account,
} from './metrics'
import Paged from './Paged.vue'
import Capacity from './Capacity.vue'
import Analysis from './Analysis.vue'
import Accounts from './Accounts.vue'
import Views from './Views.vue'
import { profiles, subset, type View } from './portfolio'
const {
  rows,
  key,
  keys,
  end,
  status,
  error,
  busy,
  failed,
  report,
  lastResults,
  usage,
  usageError,
  load,
  loadUsage,
  refresh,
  bindings,
} = usePool()
const expanded = ref(false)
const tab = ref('总览'),
  mode = ref('normal'),
  horizon = ref(24),
  now = ref(Date.now())
const clock = setInterval(() => (now.value = Date.now()), 15000)
const accounts = computed(() =>
  rows.value.map((row) => inspect(row, Math.max(end.value, now.value))),
)
const plans = computed(() =>
  [...new Set(accounts.value.map((a) => (a.classified ? a.plan : '')))].sort(),
)
const selected = ref('*')
const group = ref(''),
  activity = ref('all'),
  picked = ref<string[]>([]),
  only = ref(false)
const groupIds = computed(() => [...new Set(rows.value.flatMap((r) => r.groups ?? []))].sort())
const allProfiles = computed(() => profiles(accounts.value, usage.value))
const lookup = computed(() => new Map(allProfiles.value.map((p) => [p.id, p])))
const selection = computed(() => new Set(picked.value))
const narrowed = computed(
  () => only.value || !!group.value || selected.value !== '*' || activity.value !== 'all',
)
const matching = computed(() =>
  allProfiles.value.filter((p) => {
    const a = p.a
    return (
      (selected.value === '*' || (a.classified ? a.plan : '') === selected.value) &&
      (!group.value ||
        (group.value === '-' ? !a.row.groups?.length : a.row.groups?.includes(group.value))) &&
      (activity.value === 'all' ||
        (activity.value === 'active' ? !!p.requests : !usage.value?.partial && p.requests === 0))
    )
  }),
)
const shown = computed(() =>
  only.value ? matching.value.filter((p) => selection.value.has(p.id)) : matching.value,
)
const filtered = computed(() => shown.value.map((p) => p.a))
const scopedUsage = computed(() =>
  usage.value && narrowed.value
    ? subset(usage.value, new Set(shown.value.map((p) => p.id)))
    : usage.value,
)
function pick(ids: string[]) {
  picked.value = ids
  if (!ids.length) only.value = false
}
function apply(v: View) {
  const different = key.value !== v.key
  key.value = v.key
  group.value = v.group
  selected.value = v.plan
  activity.value = v.activity
  pick(v.ids)
  only.value = !!v.ids.length
  if (different) void load(true)
}
function changeKey() {
  selected.value = '*'
  group.value = ''
  activity.value = 'all'
  pick([])
  void load(true)
}
function reset() {
  apply({ name: '', key: key.value, group: '', activity: 'all', plan: '*', ids: [] })
}
const currentView = computed(() => ({
  key: key.value,
  group: group.value,
  activity: activity.value,
  plan: selected.value,
  ids: only.value ? picked.value : [],
}))
const active = computed(() => filtered.value.filter((a) => a.row.enabled))
const groups = computed(() => {
  const result = new Map<string, Account[]>()
  for (const a of active.value) {
    const p = a.classified ? a.plan : ''
    if (!result.has(p)) result.set(p, [])
    result.get(p)!.push(a)
  }
  return [...result]
    .sort(([a], [b]) => Number(!a) - Number(!b) || a.localeCompare(b))
    .map(([plan, rows]) => ({ plan, rows }))
})
const counts = computed(() =>
  ['有余量', '受限', '待确认', '停用', '可参考']
    .map((state) => ({
      state,
      ids: filtered.value.filter((a) => a.state === state).map((a) => a.row.id),
    }))
    .filter((c) => c.state !== '可参考' || c.ids.length),
)
const scheduleFilter = ref('全部')
const schedule = computed(() => {
  const items = new Map<
    number,
    { accounts: Set<string>; released: Set<string>; titles: Set<string> }
  >()
  for (const a of active.value)
    for (const k of windows) {
      const w = a[k]
      if (
        !w.reset ||
        w.reset <= now.value ||
        w.reset > end.value + horizon.value * hour ||
        w.reason
      )
        continue
      const filter = scheduleFilter.value
      if (filter === '可能恢复' ? a.recovery !== w.reset : filter !== '全部' && filter !== label[k])
        continue
      const slot = Math.floor(w.reset / 60000) * 60000
      if (!items.has(slot))
        items.set(slot, { accounts: new Set(), released: new Set(), titles: new Set() })
      const item = items.get(slot)!
      item.accounts.add(a.row.id)
      item.titles.add(label[k])
      if (a.recovery === w.reset) item.released.add(a.row.id)
    }
  return [...items].sort((a, b) => a[0] - b[0])
})
const drawer = ref<HTMLDialogElement>(),
  title = ref(''),
  ids = ref(new Set<string>()),
  limit = ref(40)
const detail = computed(() => accounts.value.filter((a) => ids.value.has(a.row.id)))
let release: (() => void) | undefined, origin: HTMLElement | null
async function show(list: string[], heading: string) {
  origin = document.activeElement as HTMLElement
  ids.value = new Set(list)
  title.value = heading
  limit.value = 40
  await nextTick()
  release = trackDialogViewport()
  drawer.value?.showModal()
}
function inspectSelection() {
  pick(detail.value.map((a) => a.row.id))
  only.value = true
  drawer.value?.close()
  tab.value = '账号'
}
function queryOne(id: string) {
  drawer.value?.close()
  void refresh([id])
}
function close() {
  release?.()
  release = undefined
  origin?.focus({ preventScroll: true })
}
onUnmounted(() => {
  clearInterval(clock)
  release?.()
})
function reason(a: Account) {
  return a.anonymous
    ? '受限窗口未知'
    : windows
        .filter((k) => a[k].limited)
        .map((k) => label[k] + ' 受限')
        .join('、') || a.state
}
watch([tab, status, end, activity, mode], () => {
  if (
    (tab.value !== '总览' || activity.value !== 'all' || mode.value === 'rhythm') &&
    !status.value
  )
    void loadUsage()
})
const unclassified = computed(() => active.value.filter((a) => !a.classified).length)
const inferred = computed(
  () => active.value.filter((a) => a.classified && a.origin === '额度历史' && !a.current).length,
)
const retryIds = computed(() =>
  failed.value.filter((id) => active.value.some((a) => a.row.id === id)),
)
const reportLabels: Outcome[] = ['更新成功', '额度未变', '无新观测', '查询失败', '待核对']
const results = computed(() =>
  reportLabels
    .map((label) => ({
      label,
      ids: accounts.value
        .filter((a) => report.value.get(a.row.id)?.outcome === label)
        .map((a) => a.row.id),
    }))
    .filter((v) => v.ids.length),
)
const pendingChecks = computed(() => active.value.filter(needsCheck))
const paused = computed(
  () =>
    new Set(
      pendingChecks.value
        .filter((a) =>
          deferredCheck(a, lastResults.value.get(a.row.id), Math.max(now.value, Date.now())),
        )
        .map((a) => a.row.id),
    ),
)
const stale = computed(() =>
  pendingChecks.value
    .filter((a) => !paused.value.has(a.row.id) && !failed.value.includes(a.row.id))
    .map((a) => a.row.id),
)
const latestQuery = computed(() => Math.max(0, ...[...report.value.values()].map((r) => r.at)))
const noUpdate = computed(() => results.value.find((r) => r.label === '无新观测')?.ids ?? [])
const stamp = (at: number | null) =>
  at
    ? new Date(at).toLocaleTimeString('zh-CN', {
        hour12: false,
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
      })
    : '无'
const soon = computed(() =>
  active.value.filter(
    (a) => a.week.left !== null && a.week.left >= 50 && a.week.reset! <= now.value + 24 * hour,
  ),
)
const blocked = computed(() => active.value.filter((a) => a.short.limited && a.week.left))
function observedRate(id: string) {
  const p = lookup.value.get(id)
  if (!p?.rate || p.week === null || !p.reset || p.week <= 0 || p.a.state !== '有余量') return ''
  const hours = p.week / p.rate
  return (
    '周窗平均每小时消耗 ' +
    num(p.rate) +
    ' 个百分点，按此速度' +
    (hours * hour + p.a.row.quota!.observed! < p.reset
      ? '预计 ' + time(p.a.row.quota!.observed! + hours * hour) + ' 用尽'
      : '预计重置前仍有余量')
  )
}
const exported = ref('')
function exportSummary() {
  exported.value = JSON.stringify(
    {
      asOf: time(end.value),
      counts: counts.value.map((c) => [c.state, c.ids.length]),
      plans: groups.value.map((g) => ({
        plan: planName(g.plan),
        accounts: g.rows.length,
        historicalPlans: g.rows.filter((a) => a.classified && a.origin === '额度历史' && !a.current)
          .length,
        windows: windows.map((k) => {
          const s = summarize(g.rows, k, end.value)
          return {
            window: label[k],
            valid: s.known,
            averageRemainingPercent: s.average,
            applicable: s.applicable,
            unknown: s.unknown,
            shares: g.plan && s.known ? s.shares : null,
            observed24h: g.plan && s.samples ? s.total / 100 : null,
          }
        }),
      })),
      requests24h: scopedUsage.value?.total.requests ?? null,
    },
    null,
    2,
  )
  void show([], '导出统计摘要')
}
</script>
<template>
  <main>
    <header class="line appbar">
      <h1>{{ tab === '总览' ? '容量概览' : tab === '分析' ? '窗口与缓存' : '账号画像' }}</h1>
      <nav>
        <button
          v-for="v in ['总览', '账号', '分析']"
          :key="v"
          :aria-pressed="v === tab"
          @click="tab = v"
        >
          {{ v }}
        </button>
      </nav>
    </header>
    <div class="line controls toolbar">
      <div>
        <select aria-label="账号范围" v-model="key" :disabled="busy" @change="changeKey">
          <option value="">全部 OpenAI 账号</option>
          <option v-for="v in keys" :key="v.id" :value="v.id">
            {{ v.name }} · {{ v.id.slice(-6) }}
          </option>
        </select>

        <button :aria-expanded="expanded" @click="expanded = !expanded">
          筛选{{ narrowed ? ' · 已启用' : '' }} {{ expanded ? '⌃' : '⌄' }}
        </button>
        <label v-if="picked.length"
          ><input type="checkbox" v-model="only" :disabled="busy" />仅看已选 ({{
            picked.length
          }})</label
        >
        <button class="plain" v-if="narrowed || picked.length" @click="reset" :disabled="busy">
          清除筛选
        </button>
      </div>
      <div>
        <button @click="load()" :disabled="busy">重新读取</button
        ><button
          v-if="stale.length"
          :disabled="busy || !!status || !!error"
          @click="refresh(stale)"
        >
          补查过期或缺测 ({{ stale.length }})</button
        ><button
          class="primary"
          @click="refresh(active.map((a) => a.row.id))"
          :disabled="busy || !!status || !active.length || !!error"
        >
          查询额度 ({{ active.length }})
        </button>
      </div>
    </div>

    <div v-show="expanded" class="controls more-filters">
      <select
        v-if="plans.length > 1 || selected !== '*'"
        @change="pick([])"
        v-model="selected"
        aria-label="套餐"
        :disabled="busy || !!status"
      >
        <option value="*">全部套餐</option>
        <option v-if="selected !== '*' && !plans.includes(selected)" :value="selected">
          {{ planName(selected) }} · 暂无
        </option>
        <option v-for="p in plans" :key="p" :value="p">{{ planName(p) }}</option>
      </select>
      <select
        v-if="groupIds.length || group"
        aria-label="账号分组"
        v-model="group"
        @change="pick([])"
        :disabled="busy"
      >
        <option value="">全部分组</option>
        <option value="-">未分组</option>
        <option v-if="group && group !== '-' && !groupIds.includes(group)" :value="group">
          分组已不可见
        </option>
        <option v-for="id in groupIds" :key="id" :value="id">{{ id }}</option>
      </select>
      <select aria-label="请求活跃度" v-model="activity" @change="pick([])" :disabled="busy">
        <option value="all">全部活跃度</option>
        <option value="active">24h 有请求</option>
        <option value="idle">24h 无请求</option>
      </select>

      <Views :current="currentView" :disabled="busy || !!status" @apply="apply" />
      <small v-if="key"
        >Key 显式绑定 · {{ bindings?.join('、') || (bindings ? '无显式分组' : '未能读取') }} ·
        访问范围以 CPR 校验为准</small
      >
    </div>
    <div class="line context">
      <small role="status"
        >{{ time(end) }} · {{ rows.filter((a) => a.week && a.short).length }} /
        {{ rows.length }} 号读过历史 · {{ status || (key ? 'Key 共享额度' : '全部账号') }}</small
      >
      <small v-if="narrowed"
        >当前 {{ filtered.length }} 个 · {{ selected === '*' ? '全部套餐' : planName(selected) }}
        {{ group === '-' ? '未分组' : group }}
        {{ activity === 'active' ? '24h 有请求' : activity === 'idle' ? '24h 无请求' : '' }}</small
      >
      <small class="sync-note">自动读取 CPR · 补查和查询会请求上游</small>
    </div>
    <p v-if="only && shown.length < picked.length && !status">
      已选 {{ picked.length }} 个，当前匹配 {{ shown.length }} 个，仅分析仍在范围内的账号。
    </p>
    <p v-if="activity !== 'all' && !usage">
      {{ usageError || '正在读取请求记录…'
      }}<button v-if="usageError" @click="loadUsage">重试</button>
    </p>
    <p v-if="activity !== 'all' && usage?.partial" class="warn">
      请求记录不完整，无法判定无请求账号。
    </p>
    <p v-if="error" class="warn">{{ error }}</p>
    <div
      class="receipt"
      v-if="!busy && (results.length || paused.size || retryIds.length)"
      aria-live="polite"
    >
      <div class="controls">
        <b v-if="results.length">上次查询 · {{ stamp(latestQuery) }}</b>
        <button
          class="plain"
          v-for="r in results"
          :key="r.label"
          @click="show(r.ids, '上次查询 · ' + r.label)"
        >
          {{ r.label }} {{ r.ids.length }} ↗
        </button>
        <button v-if="retryIds.length" :disabled="busy || !!status" @click="refresh(retryIds)">
          重试失败项 ({{ retryIds.length }})
        </button>
        <button v-if="results.length" class="plain dismiss" @click="report = new Map()">
          收起结果
        </button>
      </div>
      <small v-if="results.some((r) => r.label === '额度未变')">额度未变的账号已取得新快照。</small>
      <small v-if="noUpdate.length === 1"
        >{{ report.get(noUpdate[0])?.reason }} · 当时快照
        {{ stamp(report.get(noUpdate[0])!.before) }} →
        {{ stamp(report.get(noUpdate[0])!.observed) }}</small
      >
      <small v-else-if="noUpdate.length"
        >部分查询未取得新的有效读数，点「无新观测」查看时间和原因。</small
      >
      <small v-if="paused.size"
        >有 {{ paused.size }} 个账号暂不重复提示补查，最长 10 分钟。可点账号单独查询。</small
      >
    </div>
    <p
      v-if="
        accounts.some((a) => a.row.retained || a.week.history?.partial || a.short.history?.partial)
      "
      class="warn"
    >
      部分数据为旧快照或历史不完整，详情可查。
    </p>
    <template v-if="tab === '总览'">
      <div class="line summary-row">
        <div class="summary">
          <button v-for="c in counts" :key="c.state" @click="show(c.ids, c.state)">
            <span>{{ c.state }} ↗</span><strong>{{ c.ids.length }}</strong>
          </button>
        </div>
        <small v-if="inferred || unclassified"
          >历史套餐 {{ inferred }} 个 · 套餐未知 {{ unclassified }} 个 ·
          仅判断已知额度。准入、并发与路由由 CPR 决定。</small
        >
        <div class="line">
          <h2 class="visually-hidden">容量与需求</h2>
          <div class="controls">
            <select v-model="mode" aria-label="情景">
              <option value="normal">常态</option>
              <option value="rhythm">按请求分布</option>
              <option value="observed">按观测速率</option>
              <option value="busy">忙时模拟</option>
              <option value="custom">自定义</option></select
            ><select v-model="horizon" aria-label="预测范围">
              <option v-for="n in [5, 24, 168]" :key="n" :value="n">
                {{ n === 168 ? '7 天' : n + ' 小时' }}
              </option>
            </select>
          </div>
        </div>
      </div>
      <p v-if="mode === 'rhythm' && !usage">
        {{ usageError || '正在读取过去一天的请求分布…'
        }}<button v-if="usageError" @click="loadUsage">重试</button>
      </p>
      <p v-if="mode === 'observed'">
        按各账号近 24h 内至少 1
        小时的有效观测速率外推周额度。未观测时段可能较空闲，结果可能高估消耗。
      </p>
      <p class="empty" v-if="!groups.length">{{ status || '范围内暂无启用账号' }}</p>
      <Capacity
        v-for="g in groups"
        :key="g.plan"
        :plan="g.plan"
        :rows="g.rows"
        :usage="usage"
        :end="end"
        :mode="mode"
        :horizon="horizon"
        @show="show"
      />
      <div v-if="soon.length || blocked.length" class="signals controls">
        <button
          v-if="soon.length"
          @click="
            show(
              soon.map((a) => a.row.id),
              '24 小时内周重置 · 余量至少一半',
            )
          "
        >
          {{ soon.length }} 个账号将在 24h 内重置，周余量仍 ≥ 50% ↗
        </button>
        <button
          v-if="blocked.length"
          @click="
            show(
              blocked.map((a) => a.row.id),
              '5H 受限 · 周窗有余量',
            )
          "
        >
          {{ blocked.length }} 个账号周窗有余量，5H 已受限 ↗
        </button>
      </div>
      <section>
        <div class="line">
          <h2>
            重置排期 <small>本地时间 · {{ schedule.length }} 个时点</small>
          </h2>
          <select aria-label="排期筛选" v-model="scheduleFilter">
            <option v-for="v in ['全部', '5H', '周额度', '可能恢复']" :key="v">{{ v }}</option>
          </select>
        </div>
        <p v-if="!schedule.length && scheduleFilter === '全部'">所选时段内暂无可信重置</p>
        <Paged
          v-else
          :key="[key, selected, horizon, scheduleFilter].join('|')"
          :items="schedule"
          label="重置排期"
          v-slot="{ rows: slots }"
        >
          <div class="slots">
            <button
              v-for="[t, item] in slots"
              :key="t"
              @click="show([...item.accounts], time(t) + ' · 重置排期')"
            >
              <span
                ><b>{{ time(t) }}</b
                ><small>{{ [...item.titles].join(' / ') }}</small></span
              >
              <span
                >{{ item.accounts.size }} 个账号
                <b v-if="item.released.size">可能恢复 {{ item.released.size }}</b> ↗</span
              >
            </button>
          </div></Paged
        >
        <small v-if="schedule.length">重置后以新观测为准。</small>
      </section>
    </template>
    <Analysis
      v-else-if="tab === '分析'"
      :accounts="filtered"
      :narrowed="narrowed"
      :client-key="key"
      :keys="keys"
      :usage="scopedUsage"
      :error="error || usageError"
      @retry="error ? load() : loadUsage()"
      @show="show"
    />
    <Accounts
      v-else
      :items="shown"
      :key="key + selected + group + activity + only"
      :selected="picked"
      :usage="usage"
      :end="end"
      :error="error || usageError"
      @pick="pick"
      @show="show"
      @retry="error ? load() : loadUsage()"
    />
    <footer><button @click="exportSummary">导出统计摘要</button></footer>
    <dialog ref="drawer" @close="close" aria-labelledby="drawer-title">
      <div class="line">
        <h2 id="drawer-title">{{ title }}</h2>
        <button autofocus @click="drawer?.close()">关闭</button>
      </div>
      <textarea
        v-if="title === '导出统计摘要'"
        :value="exported"
        readonly
        aria-label="可复制的统计摘要"
        @focus="($event.target as HTMLTextAreaElement).select()"
      ></textarea>
      <p v-else-if="!detail.length">暂无可展示的贡献账号</p>
      <button v-if="detail.length" class="link" @click="inspectSelection">
        {{ detail.length === 1 ? '在账号页查看' : '对比这 ' + detail.length + ' 个账号' }} →
      </button>
      <article v-for="a in detail.slice(0, limit)" :key="a.row.id">
        <h3>{{ lookup.get(a.row.id)?.name }} · {{ reason(a) }}</h3>
        <div v-if="lastResults.has(a.row.id)" class="receipt">
          <b
            >{{ stamp(lastResults.get(a.row.id)!.at) }} ·
            {{ lastResults.get(a.row.id)!.outcome }}</b
          >
          <span>{{ lastResults.get(a.row.id)!.reason }}</span>
          <small
            >当时快照 {{ stamp(lastResults.get(a.row.id)!.before) }} →
            {{ stamp(lastResults.get(a.row.id)!.observed) }}</small
          >
        </div>
        <small
          >{{ a.classified ? planName(a.plan) : a.planReason }} ·
          {{ a.row.profile?.plan ? '宿主资料 ' + planName(a.row.profile.plan) : '' }}
          {{
            a.at
              ? '额度历史 ' +
                planName(a.recorded) +
                ' · ' +
                time(a.at) +
                (a.current ? '' : ' · 历史记录')
              : '无套餐历史'
          }}
          <br />CPR 快照 {{ time(a.row.quota?.observed) }} {{ a.short.age }}
          {{ a.row.retained ? '读取失败，沿用旧值' : '' }}</small
        >
        <small
          >分组 {{ a.row.groups?.join('、') || '无' }} · 认证状态
          {{ a.row.profile?.state || '未知' }}</small
        >
        <div v-if="usage && lookup.get(a.row.id)" class="profile-usage">
          <div>
            近 24h 请求 <b>{{ lookup.get(a.row.id)?.requests ?? '未知' }}</b>
          </div>
          <div>
            最近请求 <b>{{ time(lookup.get(a.row.id)?.last) }}</b>
          </div>
          <div>
            周增量 · 近 7 天 <b>{{ lookup.get(a.row.id)?.seven ?? '—' }} 个百分点</b>
          </div>
          <div>
            周利用率 · {{ lookup.get(a.row.id)?.cycles }} 个有效周期
            <b>{{
              lookup.get(a.row.id)?.utilization != null
                ? '≥ ' + num(lookup.get(a.row.id)!.utilization!) + '%'
                : '—'
            }}</b>
          </div>
        </div>
        <small v-if="usage"
          >近 24h 请求来自
          {{
            lookup
              .get(a.row.id)
              ?.keys.map((id) => keys.find((k) => k.id === id)?.name || id.slice(-6))
              .join('、') || '未见记录'
          }}</small
        >
        <p v-if="observedRate(a.row.id)">{{ observedRate(a.row.id) }}，仅按观测区间外推。</p>
        <div v-for="k in windows" :key="k">
          <b
            >{{ label[k] }} ·
            {{
              a[k].previous !== null
                ? (a[k].reference ? '参考' : '上次') +
                  '剩余 ' +
                  num(a[k].previous!) +
                  '% · ' +
                  a[k].age
                : a[k].reason || num(a[k].left!) + '% 剩余'
            }}</b
          >
          · 重置
          {{ time(a[k].reset) }}
          <small v-if="a[k].reference"
            >CPR 在快照后未记录该账号的新请求。最多参考 2
            小时，重置即失效，未计入实测和双窗预测。</small
          >
          <small v-else-if="a[k].previous !== null" class="warn"
            >观测过期{{
              k === 'short' && a.row.idle === false ? '，快照后有请求或未完成记录' : ''
            }}，旧读数仅供回看。</small
          >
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
        <p v-if="a.recovery">最后已知限制可能解除 {{ time(a.recovery) }}</p>
        <button v-if="a.row.enabled" :disabled="busy || !!status" @click="queryOne(a.row.id)">
          查询此号额度
        </button>
      </article>
      <button v-if="limit < detail.length" @click="limit += 40">更多账号</button>
    </dialog>
  </main>
</template>
