<script setup lang="ts">
import { computed, ref } from 'vue'
import { num, time, label, windows, planName, hour, type Account } from './metrics'
import type { Usage, Counts } from './data'
const props = defineProps<{
  accounts: Account[]
  usage?: Usage
  keys: { id: string; name: string }[]
  error: string
  plan: string
}>()
const emit = defineEmits<{ show: [ids: string[], title: string]; retry: [] }>()
const by = ref<'model' | 'key' | 'transport' | 'size' | 'plan'>('model')
const sizes = ['未知', '< 10k', '10k – 100k', '≥ 100k']
const keyName = (key: string) => props.keys.find((v) => v.id === key)?.name || key
const hit = (c: Counts) => (c.input ? num((100 * c.cached) / c.input) + '%' : '不可计算')
const accounts = computed(() => new Map(props.accounts.map((a) => [a.row.id, a])))
const cycles = computed(() => {
  const result = new Map<
    string,
    { id: string; reset: number; distance: number; upper: number | null; early: boolean }[]
  >()
  for (const a of props.accounts)
    for (const k of windows) {
      for (const [reset, distance, upper, plan, early] of a[k].history?.ends ?? []) {
        if (props.plan !== '*' && props.plan !== plan) continue
        const name = planName(plan) + ' · ' + label[k]
        if (!result.has(name)) result.set(name, [])
        result.get(name)!.push({ id: a.row.id, reset, distance, upper, early })
      }
    }
  return [...result].map(([name, items]) => {
    const usable = items.filter((i) => i.upper !== null)
    return {
      name,
      items,
      eligible: usable.length,
      util: usable.length
        ? num(100 - usable.reduce((s, i) => s + i.upper!, 0) / usable.length) + '%'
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
          ? planName(a?.current ? a.plan : '')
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
</script>
<template>
  <section>
    <h2>已结束窗口 <small>近 7 天</small></h2>
    <p>
      最后观测距重置 ≤ 5 分钟且无已知异常时，剩余量是未用上界。此后仍可能消费。提前变更和缺末样本单列。
    </p>
    <p v-if="!cycles.length" class="empty">暂无周期证据</p>
    <details v-for="c in cycles" :key="c.name">
      <summary>
        {{ c.name }} · 利用率估计 {{ c.util }} · 末样本 {{ c.eligible }} / {{ c.items.length }} · 排除
        {{ c.items.length - c.eligible }}
      </summary>
      <button class="row" v-for="(v, i) in c.items" :key="i" @click="emit('show', [v.id], c.name)">
        {{ accounts.get(v.id)?.row.name }} · {{ time(v.reset) }} · 提前
        {{ num(v.distance / 60000) }} 分钟观测
        <b>{{
          v.early
            ? '周期提前变化'
            : v.upper === null
              ? '末样本不足或异常'
              : '未用 ≤ ' + num(v.upper) + '%'
        }}</b>
      </button>
    </details>
  </section>
  <section>
    <h2>
      输入与缓存 <small>滚动 24h · {{ usage ? time(usage.end) : '' }}</small>
    </h2>
    <p>
      按请求发生时的 Key
      统计，含已移出账号。套餐筛选只影响额度，套餐分布按当前可确认的账号分层。客户端传输不代表上游。跨请求恢复无法关联，未缓存输入含新增内容。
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
        原生统计请求 {{ usage.nativeRequests ?? '未知' }} · 明细请求 {{ usage.total.requests }} · 唯一记录
        {{ usage.unique }} · 重复 {{ usage.duplicates }} · 输入或缓存未知 {{ usage.total.unknown }} · 无效
        {{ usage.total.invalid }} · 失败或未完成 {{ usage.total.failed }} · 恢复标记
        {{ usage.total.recovered }}
      </p>
      <h3>每小时未缓存输入</h3>
      <div class="bars">
        <button
          v-for="(n, i) in hours"
          :key="i"
          :class="{ missing: n === null }"
          :title="time(usage.end + (i - 24) * hour) + ' · ' + (n ?? '未知')"
          @click="emit('show', [], time(usage.end + (i - 24) * hour) + ' · 未缓存输入 ' + (n ?? '未知'))"
        >
          <i v-if="n !== null" :style="{ height: (100 * n) / peak + '%' }" />
        </button>
      </div>
      <div class="line">
        <h3>消耗分布</h3>
        <select aria-label="统计维度" v-model="by">
          <option value="model">实际模型</option>
          <option value="key">业务 Key</option>
          <option value="transport">客户端传输</option>
          <option value="size">输入规模</option>
          <option value="plan">当前套餐</option>
        </select>
      </div>
      <div class="row" v-for="[v, c] in distribution" :key="v">
        <b>{{ by === 'key' ? keyName(v) + ' · ' + v.slice(-6) : v }}</b>
        <span
          >请求 {{ c.requests }} · 可比 {{ c.comparable }} · 输入 {{ num(c.input) }} · 未缓存
          {{ num(c.input - c.cached) }} · {{ hit(c) }}</span
        >
      </div>
      <div class="line">
        <h3>长输入低命中 &lt; 50% · {{ usage.anomalyCount }} 条</h3>
        <select v-model="size" aria-label="异常输入规模">
          <option :value="10000">≥ 10k</option>
          <option :value="100000">≥ 100k</option>
        </select>
      </div>
      <small>最多显示扫描到的前 100 条。429 无法定位具体受限窗口。</small>
      <button
        class="row"
        v-for="(v, i) in usage.anomalies.filter((v) => v.input >= size)"
        :key="i"
        @click="emit('show', v.account ? [v.account] : [], '请求记录 · 无法关联换号')"
      >
        {{ time(v.time) }} · {{ keyName(v.key) }} · {{ v.model }} · {{ v.transport }}
        {{ v.recovered ? '恢复标记' : '' }}
        <b
          >{{ v.cached ? num((v.cached / v.input) * 100) + '%' : '零命中' }} · {{ num(v.cached) }} /
          {{ num(v.input) }}</b
        >
      </button>
    </template>
  </section>
</template>
