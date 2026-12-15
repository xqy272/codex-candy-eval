<script setup lang="ts">
import Paged from './Paged.vue'
import { computed, ref, watch } from 'vue'
import { num, time, label, windows, planName, hour, type Account } from './metrics'
import { post, type Usage, type Counts } from './data'
const props = defineProps<{
  accounts: Account[]
  usage?: Usage
  keys: { id: string; name: string }[]
  error: string
  narrowed: boolean
  clientKey: string
}>()
const emit = defineEmits<{ show: [ids: string[], title: string]; retry: [] }>()
const by = ref<'model' | 'key' | 'transport' | 'size' | 'plan'>('model')
const dimensions = {
  model: '实际模型',
  key: '业务 Key',
  transport: '客户端传输',
  size: '输入规模',
  plan: '最近套餐',
}
const sizes = ['未知', '< 10k', '10k – 100k', '≥ 100k']
const keyName = (key: string) => props.keys.find((v) => v.id === key)?.name || key
const hit = (c: Counts) => (c.input ? num((100 * c.cached) / c.input) + '%' : '不可计算')
const accounts = computed(() => new Map(props.accounts.map((a) => [a.row.id, a])))
const historyStats = computed(() => {
  const histories = props.accounts.flatMap((a) => windows.map((k) => a[k].history))
  return histories.reduce(
    (out, h) => {
      out.merged += h?.mergedResets ?? 0
      out.omitted += h?.omittedEnds ?? 0
      out.incomplete += Number(!!h?.readIncomplete)
      return out
    },
    { merged: 0, omitted: 0, incomplete: 0 },
  )
})
// Round outward so formatting cannot overstate a bound.
const lower = (n: number) => num(Math.floor(n * 100) / 100)
const upperBound = (n: number) => num(Math.ceil(n * 100) / 100)
const cycles = computed(() => {
  const result = new Map<
    string,
    {
      id: string
      reset: number
      distance: number
      upper: number | null
      reason: string
      incomplete: boolean
    }[]
  >()
  for (const a of props.accounts)
    for (const k of windows) {
      for (const [reset, distance, upper, plan, reason] of a[k].history?.ends ?? []) {
        const name = planName(plan) + ' · ' + label[k]
        if (!result.has(name)) result.set(name, [])
        result.get(name)!.push({
          id: a.row.id,
          reset,
          distance,
          upper,
          reason,
          incomplete: !!a[k].history?.readIncomplete,
        })
      }
    }
  return [...result].map(([name, items]) => {
    items.sort((a, b) => b.reset - a.reset)
    const breakdown = new Map<string, number>()
    for (const item of items) {
      const group =
        item.reason ||
        (item.distance <= 300000
          ? '≤ 5 分钟'
          : item.distance <= hour
            ? '5 分钟至 1 小时'
            : '> 1 小时')
      breakdown.set(group, (breakdown.get(group) ?? 0) + 1)
    }
    const usable = items.filter((i) => i.upper !== null)
    return {
      name,
      items,
      breakdown: [...breakdown],
      incomplete: items.filter((i) => i.incomplete).length,
      eligible: usable.length,
      util: usable.length
        ? lower(100 - usable.reduce((s, i) => s + i.upper!, 0) / usable.length) + '%'
        : '未知',
    }
  })
})
const distribution = computed(() => {
  const groups = new Map<string, Counts>()
  for (const g of props.usage?.groups ?? []) {
    const a = accounts.value.get(g.account)
    const v =
      by.value === 'size'
        ? sizes[g.size]
        : by.value === 'plan'
          ? planName(a?.classified ? a.plan : '')
          : g[by.value]
    const row = groups.get(v)
    if (!row) groups.set(v, { ...g.counts })
    else for (const field of Object.keys(row) as (keyof Counts)[]) row[field] += g.counts[field]
  }
  return [...groups].sort((a, b) => b[1].input - a[1].input)
})
const hours = computed(() =>
  Array.from({ length: 24 }, (_, i) => {
    const v = props.usage?.hours[i]
    return v?.comparable ? v.input - v.cached : null
  }),
)
const peak = computed(() => Math.max(1, ...hours.value.map((v) => v ?? 0)))
const size = ref(10000)
const offset = ref(0)
const list = ref<Pick<Usage, 'anomalies' | 'anomalyCount' | 'partial'>>()
const pending = ref(false),
  failed = ref(false)
const selection = computed(() =>
  JSON.stringify([
    props.clientKey,
    props.usage?.end,
    size.value,
    props.narrowed ? props.accounts.map((a) => a.row.id) : null,
  ]),
)
const retry = ref(0)
watch(selection, () => (offset.value = 0))
watch(
  [selection, offset, retry, () => props.usage?.anomalyCount],
  async (_, __, invalidate) => {
    let stale = false
    invalidate(() => (stale = true))
    list.value = undefined
    failed.value = false
    pending.value = false
    const u = props.usage
    if (!u) return
    if (!offset.value && ((!props.narrowed && size.value === 10000) || u.anomalyCount <= 100)) {
      const rows = u.anomalies.filter((a) => a.input >= size.value)
      list.value = {
        anomalies: rows,
        anomalyCount: u.anomalyCount <= 100 ? rows.length : u.anomalyCount,
        partial: u.partial,
      }
      return
    }
    pending.value = true
    try {
      const data = await post<Pick<Usage, 'anomalies' | 'anomalyCount' | 'partial'>>('usage', {
        clientKeyId: props.clientKey || null,
        end: u.end,
        anomalies: {
          minimum: size.value,
          offset: offset.value,
          ids: props.narrowed ? props.accounts.map((a) => a.row.id) : null,
        },
      })
      if (!stale) list.value = data
    } catch {
      if (!stale) failed.value = true
    } finally {
      if (!stale) pending.value = false
    }
  },
  { immediate: true },
)
</script>
<template>
  <section>
    <h2>已结束窗口 <small>近 7 天</small></h2>
    <details>
      <summary>周期统计口径与数据质量</summary>
      <p>
        按可用周期等权平均。假设周期内用量不回退，最后观测后仍可能消耗。距重置越久，下界越保守。提前变化和异常周期单列。
      </p>
      <small v-if="historyStats.merged || historyStats.omitted || historyStats.incomplete">
        当前账号范围 · 合并重置偏移 {{ historyStats.merged }} 次 · 省略较早周期
        {{ historyStats.omitted }} 个 · 读取不完整 {{ historyStats.incomplete }} 个窗口
      </small>
    </details>
    <p v-if="!cycles.length">暂无周期证据</p>
    <details class="cycle" v-for="c in cycles" :key="c.name">
      <summary>
        <b>{{ c.name }}</b>
        <span :class="{ warn: c.eligible * 2 < c.items.length }"
          >有效周期 <b>{{ c.eligible }} / {{ c.items.length }}</b></span
        >
        <span v-if="c.eligible * 2 >= c.items.length"
          >样本平均已用 <b>≥ {{ c.util }}</b></span
        >
        <b v-else class="warn">有效不足一半</b>
        <span>异常 {{ c.items.length - c.eligible }}</span>
      </summary>
      <div class="cycle-breakdown">
        <span v-if="c.eligible && c.eligible * 2 < c.items.length"
          >仅 {{ c.eligible }} 个有效周期平均已用 ≥ {{ c.util }}，不代表整组</span
        >
        <span v-for="[reason, n] in c.breakdown" :key="reason">{{ reason }} · {{ n }}</span>
        <small v-if="c.incomplete">其中 {{ c.incomplete }} 个周期仅读取到部分历史</small>
      </div>
      <Paged :items="c.items" :label="c.name" v-slot="{ rows }">
        <button
          class="record ended"
          v-for="(v, i) in rows"
          :key="i"
          @click="emit('show', [v.id], c.name)"
        >
          <b>{{ accounts.get(v.id)?.row.name }}</b
          ><span>{{ time(v.reset) }}<small v-if="v.incomplete">部分历史</small></span>
          <span>提前 {{ num(v.distance / 60000) }} 分钟观测</span>
          <b
            >{{
              v.reason ||
              (v.upper === null
                ? '无有效读数'
                : '已用 ≥ ' + lower(100 - v.upper) + '% · 未用 ≤ ' + upperBound(v.upper) + '%')
            }}
            ↗</b
          >
        </button></Paged
      >
    </details>
  </section>
  <section>
    <h2>
      输入与缓存 <small>滚动 24h · {{ usage ? time(usage.end) : '' }}</small>
    </h2>
    <p>
      按请求发生时的 Key 统计，{{
        narrowed ? '只计可关联到筛选账号的记录' : '含已移出账号'
      }}。套餐分布用当前资料或近期历史，可能与请求当时不同。客户端传输不代表上游。跨请求恢复无法关联，未缓存输入含新增内容。
    </p>
    <button v-if="error" @click="emit('retry')">{{ error }} · 重试</button>
    <p v-else-if="!usage">正在读取用量…</p>
    <template v-if="usage">
      <p v-if="usage.partial" class="warn">扫描未完成，下列仅为已读部分</p>
      <div class="grid">
        <div class="stat">
          <span>加权缓存命中率</span><strong>{{ hit(usage.total) }}</strong
          ><small>缓存 {{ num(usage.total.cached) }} / 可比输入 {{ num(usage.total.input) }}</small>
        </div>
        <div class="stat">
          <span>未缓存输入 · Token</span
          ><strong>{{
            usage.total.comparable ? num(usage.total.input - usage.total.cached) : '未知'
          }}</strong
          ><small
            >已知输入 {{ num(usage.total.knownInput) }} · 可比 {{ usage.total.comparable }} / 计量
            {{ usage.total.counted }}</small
          >
        </div>
      </div>
      <p>
        <template v-if="!narrowed"
          >原生统计请求 {{ usage.nativeRequests ?? '未知' }} · 唯一记录 {{ usage.unique }} · 重复
          {{ usage.duplicates }} ·</template
        >
        明细请求 {{ usage.total.requests }} · 输入或缓存未知 {{ usage.total.unknown }} · 无效
        {{ usage.total.invalid }} · 失败或未完成 {{ usage.total.failed }} · 恢复标记
        {{ usage.total.recovered }}
      </p>
      <template v-if="!narrowed"
        ><h3>每小时未缓存输入</h3>
        <div class="bars">
          <button
            v-for="(n, i) in hours"
            :key="i"
            :class="{ missing: n === null }"
            :title="time(usage.end + (i - 24) * hour) + ' · ' + (n ?? '未知')"
            @click="
              emit('show', [], time(usage.end + (i - 24) * hour) + ' · 未缓存输入 ' + (n ?? '未知'))
            "
          >
            <i v-if="n !== null" :style="{ height: (100 * n) / peak + '%' }" />
          </button>
        </div>
      </template>
      <div class="line">
        <h3>消耗分布</h3>
        <select aria-label="统计维度" v-model="by">
          <option v-for="(name, id) in dimensions" :key="id" :value="id">{{ name }}</option>
        </select>
      </div>
      <Paged :items="distribution" :key="by" label="消耗分布" v-slot="{ rows }">
        <table>
          <thead>
            <tr>
              <th>{{ dimensions[by] }}</th>
              <th>请求</th>
              <th>可比请求</th>
              <th>可比输入</th>
              <th>未缓存输入</th>
              <th>命中率</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="[v, c] in rows" :key="v">
              <th scope="row">
                {{ by === 'key' ? keyName(v) + ' · ' + v.slice(-6) : v }}
                <span class="track"
                  ><i :style="{ width: (100 * c.input) / (usage.total.input || 1) + '%' }"></i
                ></span>
              </th>
              <td data-label="请求">{{ num(c.requests) }}</td>
              <td data-label="可比请求">{{ num(c.comparable) }}</td>
              <td data-label="可比输入">{{ num(c.input) }}</td>
              <td data-label="未缓存输入">{{ num(c.input - c.cached) }}</td>
              <td data-label="命中率">
                <b>{{ hit(c) }}</b>
              </td>
            </tr>
          </tbody>
        </table></Paged
      >
    </template>
  </section>
  <section v-if="usage">
    <div class="line">
      <h2>
        长输入低命中 <small>命中率 &lt; 50% · 筛选后 {{ list?.anomalyCount ?? '—' }} 条</small>
      </h2>
      <select v-model="size" aria-label="异常输入规模">
        <option :value="10000">≥ 10k</option>
        <option :value="100000">≥ 100k</option>
      </select>
    </div>
    <p v-if="pending">正在筛选全部低命中记录…</p>
    <button v-else-if="failed" @click="retry++">明细读取失败 · 重试</button>
    <template v-else-if="list">
      <p v-if="list.partial" class="warn">仅展示已扫描的部分记录</p>
      <div class="line" v-if="list.anomalyCount > 100 || offset">
        <small
          >当前批次 {{ offset + 1 }}–{{ offset + list.anomalies.length }} /
          {{ list.anomalyCount }}</small
        >
        <div class="controls">
          <button :disabled="!offset" @click="offset -= 100">上 100 条</button>
          <button :disabled="offset + 100 >= list.anomalyCount" @click="offset += 100">
            下 100 条
          </button>
        </div>
      </div>
      <Paged :items="list.anomalies" :key="selection + offset" label="低命中请求" v-slot="{ rows }">
        <div class="record headings">
          <span>时间</span><span>业务 Key</span><span>实际模型</span><span>客户端传输</span
          ><span>缓存 / 输入</span><span>命中率</span>
        </div>
        <button
          class="record"
          v-for="(v, i) in rows"
          :key="i"
          @click="emit('show', v.account ? [v.account] : [], '请求记录 · 无法关联换号')"
        >
          <span>{{ time(v.time) }}</span
          ><span>{{ keyName(v.key) }}</span
          ><b>{{ v.model }}</b
          ><span>{{ v.transport }} {{ v.recovered ? '恢复标记' : '' }}</span>
          <span>{{ num(v.cached) }} / {{ num(v.input) }}</span>
          <b :class="{ warn: !v.cached }"
            >{{ v.cached ? num((v.cached / v.input) * 100) + '%' : '零命中' }} ↗</b
          >
        </button>
      </Paged></template
    >
  </section>
</template>
