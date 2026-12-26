<script setup lang="ts">
import { computed, ref, shallowRef, watch } from 'vue'
import { ZButton, ZDialog, ZSegmented, ZSelect } from '@codex-proxy/ui'
import { Activity } from '@lucide/vue'
import { trackDialogViewport } from '../src/dialogViewport'
import Paged from './Paged.vue'
import { post } from './data'
import { num, time, planName, shortPerWeek, type Account } from './metrics'

type Event = {
  id: string
  at: number
  kind: string
  plan: string
  window: string
  reset: number | null
  previous: number | null
  used: number | null
  restored: number | null
}
type Summary = {
  id: string
  traffic: {
    requests: number
    success: number
    p50: number | null
    p95: number | null
    cache: number | null
    speed: number | null
  }
  failed: number
  usd: number
  known: number
  delivered: number
  prewarm: number
  uncached: number
  output: number
  metered: number
}
type Report = {
  end: number
  days: number
  at: number
  since: number
  missing: number
  trimmed: boolean
  bytes: number
  limit: number
  events: Event[]
  partial: boolean
  inferred: number
  quality: Summary[]
  sources: Summary[]
}
const props = defineProps<{ rows: Account[]; end: number }>()
const emit = defineEmits<{ show: [ids: string[], title: string] }>()
const open = ref(false),
  period = ref('7'),
  page = ref('运行事件'),
  issue = ref(''),
  loading = ref(false),
  query = ref('全部')
const report = shallowRef<Report>()
const captions: Record<string, string> = {
  constrained: '全部启用账号受限',
  available: '恢复可用读数',
  added: '加入号池',
  enabled: '启用',
  disabled: '停用',
  removed: '移出列表',
  plan: '变更套餐',
  early: '提前恢复',
  shift: '重置改期',
  limited: '窗口受限',
  reset: '进入新窗',
}
const source = (id: string) =>
  ({ api_key: 'API Key', unknown: '未归属', removed: '离池期间', free: 'Free' })[id] ?? planName(id)
const names = computed(() => new Map(props.rows.map((a) => [a.row.id, a])))
const label = (id: string) => names.value.get(id)?.row.name || '历史账号 · ' + id.slice(-5)
const fmt = (value: number | null, unit = '') => (value == null ? '—' : num(value) + unit)
const events = computed(
  () => report.value?.events.filter((e) => query.value === '全部' || e.kind === query.value) ?? [],
)
const quality = computed(() =>
  [...(report.value?.quality ?? [])].sort((a, b) => b.traffic.requests - a.traffic.requests),
)
const volume = computed(() => quality.value.reduce((s, x) => s + x.traffic.requests, 0))
const paired = computed(() =>
  props.rows
    .flatMap((a) => {
      const p = a.short.history?.pairs
      if (!p?.[0] || a.short.history?.latest?.plan_type.trim().toLowerCase() !== a.plan) return []
      return [{ id: a.row.id, plan: a.plan, p, ratio: shortPerWeek(a, props.end) }]
    })
    .sort((a, b) => b.p[0] - a.p[0]),
)
function detail(id: string) {
  if (!names.value.has(id)) return
  open.value = false
  emit('show', [id], '账号详情')
}
const retry = ref(0),
  exported = ref('')
watch(open, (v, _, cleanup) => {
  if (v) cleanup(trackDialogViewport())
})
watch([open, period, () => props.end, retry], async ([visible, days, end], _, cleanup) => {
  let active = true
  cleanup(() => (active = false))
  exported.value = ''
  if (!visible) return
  issue.value = ''
  loading.value = true
  report.value = undefined
  try {
    const result = await post<Report>('operations', { days: Number(days), end })
    if (!active) return
    if (
      result.end !== end ||
      result.days !== Number(days) ||
      !Array.isArray(result.sources) ||
      !Array.isArray(result.quality) ||
      !Array.isArray(result.events)
    )
      throw Error()
    report.value = result
  } catch {
    if (active) issue.value = '读取失败，请重新同步快照或缩短统计范围。'
  } finally {
    if (active) loading.value = false
  }
})
function switchPage(p: string) {
  page.value = p
  exported.value = ''
}
function summary() {
  const r = report.value
  if (!r) return
  exported.value = JSON.stringify(
    {
      end: r.end,
      days: r.days,
      partial: r.partial,
      inferred: r.inferred,
      sources: r.sources,
      events: r.events.map(({ at, kind, plan, window, restored }) => ({
        at,
        kind,
        plan,
        window,
        restored,
      })),
    },
    null,
    2,
  )
}
</script>
<template>
  <ZButton variant="text" size="small" @click="open = true"
    ><Activity :size="15" />运行复盘</ZButton
  >
  <ZDialog v-model="open" title="全池运行复盘" width="52rem" :draggable="false">
    <div class="stack review">
      <div class="line">
        <div class="controls">
          <ZButton
            v-for="p in ['运行事件', '账号质量', '额度换算', '来源核算']"
            :key="p"
            size="small"
            :aria-pressed="page === p"
            :variant="page === p ? 'solid' : 'text'"
            :type="page === p ? 'primary' : 'default'"
            @click="switchPage(p)"
            >{{ p }}</ZButton
          >
        </div>
        <ZSegmented
          v-if="page !== '额度换算'"
          size="small"
          aria-label="复盘范围"
          v-model="period"
          :options="[1, 7, 14].map((n) => ({ value: String(n), label: n + ' 天' }))"
        />
      </div>
      <div v-if="page === '额度换算'" class="stack">
        <small
          >近 24 小时 · 仅配对同账号、同套餐且起止时刻完全相同的双窗正增量。每消耗 1
          个周百分点对应多少 5H 百分点，至少 3 段才列出本号系数。</small
        >
        <Paged :items="paired" label="额度换算" v-slot="{ rows }">
          <div class="record" v-for="r in rows" :key="r.id">
            <button @click="detail(r.id)">{{ label(r.id) }}</button
            ><strong>{{ fmt(r.ratio, ' 倍') }}</strong>
            <small
              >{{ planName(r.plan) }} · {{ r.p[0] }} 段 · 5H {{ num(r.p[1]) }} 点 / 周窗
              {{ num(r.p[2]) }} 点</small
            >
          </div>
        </Paged>
      </div>
      <template v-else>
        <small v-if="loading">按快照截止时间读取 CPR 历史…</small>
        <div class="line" v-if="issue">
          <span class="warn">{{ issue }}</span
          ><ZButton @click="retry++">重试</ZButton>
        </div>
        <template v-if="report">
          <div class="health">
            <div>
              <small>最近保存</small><b>{{ time(report.at) }}</b>
            </div>
            <div>
              <small>窗口或套餐缺测</small><b>{{ report.missing }} 个</b>
            </div>
            <div>
              <small>当前时段事件</small><b>{{ report.events.length }} 条</b>
            </div>
            <div>
              <small>运行记录占用</small
              ><b>{{ num(report.bytes / 1024) }} / {{ Math.round(report.limit / 1024) }} KiB</b>
            </div>
          </div>
          <small
            v-if="report.partial || report.trimmed || !report.at || end - report.at > 600000"
            class="warn"
            >{{ report.partial ? '请求历史未读完，仅列可见小计。' : ''
            }}{{ report.trimmed ? '留存记录已裁剪。' : ''
            }}{{
              !report.at || end - report.at > 600000
                ? '运行记录尚未更新，请核对账号规模和宿主维护状态。'
                : ''
            }}</small
          >
          <template v-if="page === '运行事件'">
            <div class="line">
              <small
                >自
                {{ time(report.since) }} 开始记录。时间为发现时间，窗口受限不代表全池中断。</small
              >
              <ZSelect
                class="filter"
                size="small"
                aria-label="事件类型"
                v-model="query"
                :options="[
                  { value: '全部', label: '全部事件' },
                  ...Object.entries(captions).map(([value, label]) => ({ value, label })),
                ]"
              />
            </div>
            <Paged :key="query" :items="events" label="运行事件" v-slot="{ rows }">
              <div class="record" v-for="(e, i) in rows" :key="i">
                <button :disabled="!names.has(e.id)" @click="detail(e.id)">
                  {{ e.id ? label(e.id) : '整个套餐' }}
                </button>
                <b
                  :class="{
                    warn: e.kind === 'constrained' || e.kind === 'limited' || e.plan === 'free',
                  }"
                  >{{ e.window === 'week' ? '周窗 ' : e.window ? '5H ' : ''
                  }}{{ captions[e.kind] }}</b
                >
                <small
                  >{{ time(e.at) }} · {{ source(e.plan) }}
                  <template v-if="e.previous"
                    >· 原定 {{ time(e.previous) }} · 上窗观测高值 {{ fmt(e.used, '%') }}</template
                  >
                  <template v-if="e.reset"> · 重置 {{ time(e.reset) }}</template
                  ><template v-if="e.restored != null">
                    · 净恢复 {{ num(e.restored) }} 点</template
                  ></small
                >
              </div>
            </Paged>
          </template>
          <template v-if="page === '账号质量'">
            <small
              >按在册账号的计数请求排序。横条为请求占比。耗时包含等待，失败数不含取消与未完成。跨模型、负载和时段比较时请留意样本差异。</small
            >
            <Paged :items="quality" label="账号质量" v-slot="{ rows }">
              <div class="record" v-for="s in rows" :key="s.id">
                <button @click="detail(s.id)">{{ label(s.id) }}</button
                ><b>{{ num(s.traffic.requests) }} 次 · 失败 {{ s.failed }}</b>
                <small
                  >成功 {{ num(s.traffic.success) }} · P50 {{ fmt(s.traffic.p50, ' ms') }} · P95
                  {{ fmt(s.traffic.p95, ' ms') }} · {{ fmt(s.traffic.speed, ' Token/s') }} · 缓存
                  {{ fmt(s.traffic.cache, '%') }}</small
                >
                <div class="bar">
                  <i :style="{ width: (volume ? (100 * s.traffic.requests) / volume : 0) + '%' }" />
                </div>
              </div>
            </Paged>
          </template>
          <template v-else>
            <small
              >按请求时的已观测套餐分组。早于首条记录时参考首个在册套餐，共
              {{ num(report.inferred) }} 条推断。API Key 上游合并展示。金额为 CPR
              已知美元小计，预热单列。</small
            >
            <Paged :items="report.sources" label="来源核算" v-slot="{ rows }">
              <div class="record" v-for="s in rows" :key="s.id">
                <b>{{ source(s.id) }}</b
                ><strong>{{ s.known ? '$' + num(s.usd) : '—' }}</strong>
                <small
                  >请求 {{ num(s.traffic.requests) }} · 计价 {{ num(s.known) }} /
                  {{ num(s.delivered) }} · 预热 {{ num(s.prewarm) }} · 完整计量
                  {{ num(s.metered) }} 条</small
                >
                <small v-if="s.metered"
                  >非缓存输入 {{ num(s.uncached) }} · 输出 {{ num(s.output) }} Token</small
                >
              </div>
            </Paged>
            <ZButton size="small" @click="summary">生成脱敏复盘摘要</ZButton>
            <textarea
              v-if="exported"
              readonly
              aria-label="脱敏复盘摘要"
              rows="6"
              :value="exported"
              @focus="($event.target as HTMLTextAreaElement).select()"
            />
          </template>
        </template>
      </template>
    </div>
  </ZDialog>
</template>
<style scoped>
.review {
  overflow-wrap: anywhere;
}
.health {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  background: var(--tint);
  border-radius: 10px;
  padding: 14px;
  gap: 12px;
}
.health div {
  display: grid;
  gap: 4px;
}
.record {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 5px 10px;
  border-top: 1px solid var(--edge);
  padding-top: 10px;
}
.record button {
  background: transparent;
  padding: 0;
  border: 0;
  color: var(--accent);
  font: inherit;
  cursor: pointer;
  text-align: left;
  overflow-wrap: anywhere;
}
.record button:disabled {
  color: var(--muted);
  cursor: default;
}
.record small,
.bar {
  grid-column: 1/-1;
}
.bar {
  background: var(--tint);
  border-radius: 3px;
  overflow: hidden;
}
.bar i {
  display: block;
  height: 4px;
  background: var(--accent);
}
.review textarea {
  background: var(--panel);
  color: var(--fg);
  border: 1px solid var(--edge);
  width: 100%;
  box-sizing: border-box;
}
@media (max-width: 640px) {
  .health {
    grid-template-columns: 1fr 1fr;
  }
  .record {
    font-size: 13px;
  }
  .review :deep(.z-segmented) {
    max-width: 100%;
  }
}
</style>
