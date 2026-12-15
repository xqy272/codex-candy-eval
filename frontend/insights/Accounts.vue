<script setup lang="ts">
import { ZButton, ZInput, ZCheckbox, ZSelect } from '@codex-proxy/ui'
import { computed, ref, watch } from 'vue'
import { num, time, planName, hour } from './metrics'
import { series, compare, type Profile, type Series } from './portfolio'
import type { Usage } from './data'
import Paged from './Paged.vue'
const props = defineProps<{
  items: Profile[]
  end: number
  usage?: Usage
  error: string
  selected: string[]
}>()
const emit = defineEmits<{
  show: [ids: string[], title: string]
  pick: [ids: string[]]
  retry: []
}>()
const term = ref(''),
  status = ref(''),
  chart = ref<Series>('requests')
const fields = {
  requests: '请求量',
  last: '最近请求',
  share: '请求占比',
  week: '周剩余',
  short: '5H 剩余',
  reset: '周重置',
  delta: '24h 周增量',
  seven: '7 天周增量',
  utilization: '周利用率',
  success: '成功率',
  hit: '缓存命中',
}
const order = ref<keyof typeof fields>('requests'),
  desc = ref(true)
const selected = computed(() => new Set(props.selected))
const visible = computed(() => {
  const q = term.value.trim().toLowerCase()
  return props.items
    .filter(
      (p) =>
        (!status.value || p.a.state === status.value) &&
        [p.id, p.name].some((s) => s.toLowerCase().includes(q)),
    )
    .sort((a, b) => {
      const x = a[order.value],
        y = b[order.value]
      if (x === y) return a.name.localeCompare(b.name, 'zh-CN', { numeric: true })
      if (x === null || y === null) return x === null ? 1 : -1
      return desc.value ? y - x : x - y
    })
})
function toggle(list: Profile[], checked: boolean) {
  const ids = new Set(props.selected)
  for (const p of list)
    if (checked) ids.add(p.id)
    else ids.delete(p.id)
  emit('pick', [...ids])
}
const both = computed(() =>
  [true, false].map((checked) =>
    compare(props.items.filter((p) => selected.value.has(p.id) === checked)),
  ),
)
const unit = computed(() => (chart.value === 'requests' ? ' 次' : ' 个百分点'))
const matrix = computed(() =>
  visible.value.map((p) => ({ p, cells: series(p.a, chart.value, props.end, props.usage) })),
)
const peak = computed(() =>
  matrix.value.reduce((n, r) => Math.max(n, ...r.cells.map((c) => c.value ?? 0)), 0),
)
const pct = (n: number | null) => (n === null ? '—' : num(n) + '%')
const format = (n: number | null) => (n === null ? '—' : num(n))
const stamp = (i: number) => time(props.end + (i - 24) * hour)
const descCell = (p: Profile, i: number, n: number | null, reset: boolean) =>
  p.name +
  ' · ' +
  stamp(i) +
  ' 起 · ' +
  (n === null ? '缺测' : num(n) + unit.value) +
  (reset ? ' · 重置' : '')
function choose(id: Series) {
  chart.value = id
  focus.value = ''
}
const focus = ref('')

watch(
  () => [props.end, props.items.length],
  () => (focus.value = ''),
)
const pageKey = computed(() => [term.value, status.value, order.value, desc.value].join('/'))
</script>
<template>
  <section class="portfolio">
    <div class="line">
      <h2>
        账号对比 <small>{{ visible.length }} / {{ items.length }} 个账号</small>
      </h2>
      <div class="controls">
        <ZInput type="search" aria-label="查找账号" placeholder="名称或账号 ID" v-model="term" clearable />
        <ZSelect class="filter" aria-label="账号状态" v-model="status"
          :options="['','有余量','可参考','受限','待确认','停用'].map(value=>({value,label:value || '全部状态'}))" />
        <ZSelect class="filter" aria-label="排序依据" v-model="order"
          :options="Object.entries(fields).map(([value,label])=>({value,label}))" />
        <ZButton @click="desc = !desc">{{ desc ? '从高到低 ↓' : '从低到高 ↑' }}</ZButton>
      </div>
    </div>
    <ZButton v-if="error" @click="emit('retry')">{{ error }} · 重试</ZButton>
    <p v-else-if="!usage">正在读取请求记录…</p>
    <p v-else-if="usage.partial" class="warn">仅统计已读请求，未读到记录的账号不判为空闲。</p>
    <div class="line">
      <div class="controls">
        <nav aria-label="热力图指标">
          <ZButton
            v-for="(name, id) in { requests: '请求量', week: '周增量', short: '5H 增量' }"
            :key="id"
            :aria-pressed="chart === id" :type="chart===id?'primary':'default'" variant="text"
            @click="choose(id)"
          >
            {{ name }}
          </ZButton>
        </nav>
        <ZButton @click="toggle(visible, true)" :disabled="!visible.length">全选筛选结果</ZButton>
        <ZButton v-if="selected.size" @click="emit('pick', [])">清空选择</ZButton>
      </div>
      <small v-if="selected.size">已选 {{ selected.size }} 个 · 可跨页勾选</small>
      <span v-else class="legend"
        >0 <i v-for="i in 5" :key="i" :style="{ opacity: i / 5 }"></i>{{ num(peak)
        }}{{ unit }}</span
      >
    </div>
    <div v-if="selected.size" class="grid compare">
      <div class="stat" v-for="(g, i) in both" :key="i">
        <b>{{ i ? '其余' : '已选' }} · {{ g.size }} 个</b>
        <span
          >请求 {{ format(g.requests) }} 次 · {{ g.active }} 个活跃 · 命中 {{ pct(g.hit) }}</span
        >
        <small>平均周剩余 {{ pct(g.average) }} · {{ g.known }} 个启用账号有读数</small>
      </div>
    </div>
    <small class="cell-info">{{
      focus || '过去 24 小时 · 每格一小时 · 斜纹为缺测，橙线为重置'
    }}</small>
    <Paged :items="matrix" label="账号对比" :size="10" :key="pageKey" v-slot="{ rows }">
      <table class="profiles">
        <thead>
          <tr>
            <th>账号 / 套餐</th>
            <th class="pattern">
              <div class="ticks">
                <span v-for="i in [0, 6, 12, 18]" :key="i">{{ stamp(i).slice(-5) }}</span>
              </div>
            </th>
            <th>5H 剩余</th>
            <th>周剩余</th>
            <th>周重置</th>
            <th>周增量<br />24h / 7 天</th>
            <th>请求 / 占比</th>
            <th>成功率</th>
            <th>缓存命中</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="{ p, cells } in rows" :key="p.id" :class="{ picked: selected.has(p.id) }">
            <th scope="row">
              <div class="account-name">
                <ZCheckbox :aria-label="'选择 ' + p.name" :model-value="selected.has(p.id)"
                  @update:model-value="toggle([p], $event)" />
                <div>
                  <button class="plain" :title="p.name" @click="emit('show', [p.id], '账号详情')">
                    {{ p.name }} ↗
                  </button>
                  <small
                    >{{ p.a.classified ? planName(p.a.plan) : p.a.planReason }} ·
                    {{ p.a.state }}</small
                  >
                </div>
              </div>
            </th>
            <td class="pattern" data-label="过去 24 小时">
              <div class="cells">
                <button
                  v-for="(c, i) in cells"
                  :key="i"
                  :class="{ blank: c.value === null, reset: c.reset }"
                  :style="{
                    '--level': (c.value ? 20 + 80 * Math.sqrt(c.value / (peak || 1)) : 0) + '%',
                  }"
                  :aria-label="descCell(p, i, c.value, c.reset)"
                  :title="descCell(p, i, c.value, c.reset)"
                  @mouseleave="focus = ''"
                  @blur="focus = ''"
                  @focus="focus = descCell(p, i, c.value, c.reset)"
                  @mouseenter="focus = descCell(p, i, c.value, c.reset)"
                  @click="emit('show', [p.id], descCell(p, i, c.value, c.reset))"
                ></button>
              </div>
            </td>
            <td v-for="k in ['short', 'week'] as const" :key="k" :data-label="fields[k]">
              <template v-if="p[k] !== null"
                ><b>{{ pct(p[k]) }}</b
                ><span class="track"><i :style="{ width: p[k] + '%' }"></i></span
              ></template>
              <template v-else-if="p.a[k].previous !== null"
                ><b>{{ p.a[k].reference ? '参考' : '上次' }} {{ pct(p.a[k].previous) }}</b
                ><small>{{ p.a[k].age }}</small></template
              >
              <small v-else>{{ p.a[k].reason }}</small>
            </td>
            <td data-label="周重置">{{ p.reset ? time(p.reset) : '—' }}</td>
            <td data-label="周增量 · 24h / 7天">{{ format(p.delta) }} / {{ format(p.seven) }}</td>
            <td data-label="请求 / 占比">
              <b>{{ format(p.requests) }}</b
              ><small>{{ pct(p.share) }}</small>
            </td>
            <td data-label="成功率">{{ pct(p.success) }}</td>
            <td data-label="缓存命中">{{ pct(p.hit) }}</td>
          </tr>
        </tbody>
      </table>
    </Paged>
    <small
      >请求按所选 Key 的近 24
      小时记录统计，占比以筛选分组和套餐前为准。额度为账号共享。周增量用百分点表示，点账号查看最近请求和周利用率。—
      表示缺少可用数据。</small
    >
  </section>
</template>
