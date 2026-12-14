<script setup lang="ts">
import { ref, computed, watch, nextTick, onUnmounted } from 'vue'
import { trackDialogViewport } from '../src/dialogViewport'
import { usePool } from './data'
import { summarize, inspect, label, planName, time, num, hour, windows, type Account } from './metrics'
import Paged from './Paged.vue'
import Capacity from './Capacity.vue'
import Analysis from './Analysis.vue'
const {
  rows,
  key,
  keys,
  end,
  status,
  error,
  busy,
  failed,
  usage,
  usageError,
  load,
  loadUsage,
  refresh,
  instance,
} = usePool()
const tab = ref('总览'),
  mode = ref('normal'),
  horizon = ref(24),
  now = ref(Date.now())
const clock = setInterval(() => (now.value = Date.now()), 15000)
const accounts = computed(() => rows.value.map((row) => inspect(row, Math.max(end.value, now.value))))
const plans = computed(() =>
  [...new Set(accounts.value.map((a) => (a.classified ? a.plan : '')))].sort(),
)
const selected = ref('*')
const filtered = computed(() =>
  accounts.value.filter(
    (a) => selected.value === '*' || (a.classified ? a.plan : '') === selected.value,
  ),
)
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
  ['有余量', '受限', '待确认', '停用'].map((state) => ({
    state,
    ids: filtered.value.filter((a) => a.state === state).map((a) => a.row.id),
  })),
)
const scheduleFilter = ref('全部')
const schedule = computed(() => {
  const items = new Map<number, { accounts: Set<string>; released: Set<string>; titles: Set<string> }>()
  for (const a of active.value)
    for (const k of windows) {
      const w = a[k]
      if (!w.reset || w.reset <= now.value || w.reset > end.value + horizon.value * hour || w.reason)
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
watch([tab, status, end], () => {
  if (tab.value === '分析' && !status.value) void loadUsage()
})
watch([plans, status], ([v, loading]) => {
  if (!loading && !v.includes(selected.value)) selected.value = '*'
})
function changeKey() {
  selected.value = '*'
  void load(true)
}
const source = ref<string[]>([]),
  members = ref<string[]>([])
watch([key, selected], () => {
  source.value = []
  members.value = []
})
const unclassified = computed(() => active.value.filter((a) => !a.classified).length)
const inferred = computed(() => active.value.filter((a) => a.classified && !a.current).length)
const retryIds = computed(() => failed.value.filter((id) => active.value.some((a) => a.row.id === id)))
const preview = computed(() => {
  const set = new Set(source.value)
  const current = new Set(members.value)
  const remove = active.value.filter(
    (a) => current.has(a.row.id) && set.has(a.row.id) && a.state === '受限',
  )
  const add = active.value
    .filter(
      (a) => !current.has(a.row.id) && set.has(a.row.id) && a.state === '有余量' && a.week.left! > 5,
    )
    .sort((a, b) => a.week.reset! - b.week.reset!)
    .slice(0, remove.length)
  return { remove: remove.slice(0, add.length), add }
})
const exported = ref('')
function exportSummary() {
  exported.value = JSON.stringify(
    {
      asOf: time(end.value),
      counts: counts.value.map((c) => [c.state, c.ids.length]),
      plans: groups.value.map((g) => ({
        plan: planName(g.plan),
        accounts: g.rows.length,
        historicalPlans: g.rows.filter((a) => a.classified && !a.current).length,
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
      proposed: preview.value.add.length,
    },
    null,
    2,
  )
  void show([], '导出统计摘要')
}
</script>
<template>
  <main>
    <header class="line">
      <h1>{{ tab === '总览' ? '容量概览' : tab === '分析' ? '窗口与缓存' : '分组模拟' }}</h1>
      <nav>
        <button
          v-for="v in ['总览', '分析', '策略预演']"
          :key="v"
          :aria-pressed="v === tab"
          @click="tab = v"
        >
          {{ v }}
        </button>
      </nav>
    </header>
    <div class="line controls">
      <div>
        <select aria-label="账号范围" v-model="key" :disabled="busy" @change="changeKey">
          <option value="">全部 OpenAI 账号</option>
          <option v-for="v in keys" :key="v.id" :value="v.id">
            {{ v.name }} · {{ v.id.slice(-6) }}
          </option>
        </select>
        <select
          v-if="plans.length > 1"
          v-model="selected"
          aria-label="套餐"
          :disabled="busy || !!status"
        >
          <option value="*">全部套餐</option>
          <option v-for="p in plans" :key="p" :value="p">{{ planName(p) }}</option>
        </select>
      </div>
      <div>
        <button @click="load()" :disabled="busy">重新读取</button
        ><button
          class="primary"
          @click="refresh(active.map((a) => a.row.id))"
          :disabled="busy || !!status || !active.length || !!error"
        >
          查询额度 ({{ active.length }})
        </button>
      </div>
    </div>
    <small role="status"
      >截止 {{ time(end) }} · {{ rows.filter((a) => a.week && a.short).length }} /
      {{ rows.length }} 号读过历史 · {{ key ? '当前 Key 可接触的共享额度' : '全部账号' }} ·
      仅查询额度会请求上游 {{ status }}</small
    >
    <p v-if="error" class="warn">{{ error }}</p>
    <p v-if="retryIds.length" class="warn">
      查询失败 {{ retryIds.length }} 项，保留上次观测
      <button :disabled="busy || !!status" @click="refresh(retryIds)">重试失败项</button>
    </p>
    <p
      v-if="accounts.some((a) => a.row.retained || a.week.history?.partial || a.short.history?.partial)"
      class="warn"
    >
      部分数据为旧快照或历史不完整，详情可查。
    </p>
    <template v-if="tab === '总览'">
      <div class="summary">
        <button v-for="c in counts" :key="c.state" @click="show(c.ids, c.state)">
          <span>{{ c.state }} ↗</span><strong>{{ c.ids.length }}</strong>
        </button>
      </div>
      <small
        >历史套餐 {{ inferred }} 个 · 套餐未知 {{ unclassified }} 个 · 仅判断已知额度。准入、并发与路由由
        CPR 决定。</small
      >
      <div class="line">
        <h2>容量与需求</h2>
        <div class="controls">
          <select v-model="mode" aria-label="情景">
            <option value="normal">常态</option>
            <option value="busy">忙时模拟</option>
            <option value="custom">自定义</option></select
          ><select v-model="horizon" aria-label="预测范围">
            <option v-for="n in [5, 24, 168]" :key="n" :value="n">
              {{ n === 168 ? '7 天' : n + ' 小时' }}
            </option>
          </select>
        </div>
      </div>
      <p class="empty" v-if="!groups.length">{{ status || '范围内暂无启用账号' }}</p>
      <Capacity
        v-for="g in groups"
        :key="g.plan"
        :plan="g.plan"
        :rows="g.rows"
        :end="end"
        :mode="mode"
        :horizon="horizon"
        @show="show"
      />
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
      :accounts="accounts"
      :plan="selected"
      :keys="keys"
      :usage="usage"
      :error="error || usageError"
      @retry="error ? load() : loadUsage()"
      @show="show"
    />
    <section v-else>
      <h2>策略预演 · 只读</h2>
      <p>
        分析实例 {{ instance }}。专用组、旧策略归属和绑定 Key 未知。下列名单只用于本页假设，不改变 CPR
        候选或续写归属。
      </p>
      <p>
        保留未受限及观测未知成员。仅为已受限成员模拟从来源中按周重置先后补位。周余量 ≤ 5%
        仅提醒。变更候选可能影响续写与缓存。
      </p>
      <div class="grid">
        <div class="stat">
          拟增加 <b>{{ preview.add.map((a) => a.row.name).join('、') || '无' }}</b>
        </div>
        <div class="stat">
          拟移出 <b>{{ preview.remove.map((a) => a.row.name).join('、') || '无' }}</b>
        </div>
      </div>
      <Paged
        :items="active"
        :key="key + '|' + selected"
        label="策略账号"
        :size="12"
        v-slot="{ rows: membersPage }"
      >
        <div class="row" v-for="a in membersPage" :key="a.row.id">
          <span
            >{{ a.row.name }} · {{ reason(a) }}
            {{ a.week.left !== null && a.week.left <= 5 ? '周余量低' : '' }}</span
          >
          <span
            ><label><input type="checkbox" v-model="source" :value="a.row.id" /> 来源</label>
            <label
              ><input type="checkbox" v-model="members" :value="a.row.id" /> 假设当前成员</label
            ></span
          >
        </div>
      </Paged>
    </section>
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
      <article v-for="a in detail.slice(0, limit)" :key="a.row.id">
        <h3>{{ a.row.name }} · {{ reason(a) }}</h3>
        <small
          >{{ planName(a.plan) }} ·
          {{ a.at ? '额度历史 ' + time(a.at) + (a.current ? '' : ' · 历史记录') : '无套餐证据' }}
          {{ a.planReason }}<br />CPR 快照 {{ time(a.row.quota?.observed) }}
          {{ a.row.retained ? '读取失败，沿用旧值' : '' }}</small
        >
        <div v-for="k in windows" :key="k">
          <b>{{ label[k] }} · {{ a[k].reason || num(a[k].left!) + '% 剩余' }}</b> · 重置
          {{ time(a[k].reset) }}
          <small v-for="(w, i) in a[k].raw" :key="i"
            >{{ w.key }} · {{ w.window_seconds }} 秒 · 已用 {{ w.used_percent ?? '未知' }}%
            {{ w.limit_reached ? '受限' : '' }} · {{ time(w.reset_at_ms) }}</small
          >
          <small v-if="a[k].history"
            >历史缺口 {{ a[k].history?.gaps }} · 回退 {{ a[k].history?.rollbacks }} · 24h 增量
            {{
              a[k].history?.increases.length
                ? num(
                    a[k]
                      .history!.increases.filter((v) => v[3] === a.plan)
                      .reduce((sum, v) => sum + v[1], 0),
                  ) + ' 个百分点'
                : '未知'
            }}
            {{ a[k].history?.readIncomplete ? '· 读取不完整' : '' }}
            <template v-if="a[k].history?.mergedResets">
              · 合并重置偏移 {{ a[k].history?.mergedResets }} 次</template
            >
            <template v-if="a[k].history?.omittedIncreases">
              · 省略较早增量 {{ a[k].history?.omittedIncreases }} 段</template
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
