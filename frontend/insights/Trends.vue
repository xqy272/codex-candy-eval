<script setup lang="ts">
import { ScopeError } from './data'
import InfoDialog from './InfoDialog.vue'
import { computed, ref, watch } from 'vue'
import { ZButton, ZCard, ZCheckbox, ZDatePicker, ZEmpty, ZSelect, ZTag } from '@codex-proxy/ui'
import { readReport, recomputation } from './reports'
import { ordinal, dateText, localDay, dayMs } from './lifespan'
import { type Account, hour, num, planName, time } from './metrics'
import { amount } from './economics'
const props = defineProps<{
  accounts: Account[]
  clientKey: string
  end: number
  loading: boolean
  error: string
}>()
const emit = defineEmits<{ reset: [] }>()
const fields = {
  reference: 'API 等价值',
  base: '去长上下文加价',
  speed: '输出速度',
  p50: '耗时 P50',
  p95: '耗时 P95',
  requests: '请求量',
  success: '成功率',
  cache: '缓存命中率',
}
type Metric = keyof typeof fields
type Row = Partial<Record<Metric, number | null>> & {
  index: number
  points?: number
  measured?: number
  timed?: number
}
type Line = {
  accounts: number
  cycles: number
  participating: number
  reference: number | null
  base: number | null
  total?: Row
  hours: Row[]
}
type Trend = {
  start: number
  end: number
  partial: boolean
  lines: Record<string, Line>
  models: string[]
  missing: number
  skipped: number
  version: number | null
  estimatedBefore?: number | null
  coverage: { unmatched: number; unpriced: number }
}
const kind = ref(props.clientKey ? 'traffic' : 'week')
const period = ref(7)
const offset = -new Date().getTimezoneOffset()
const today = localDay(props.end || Date.now(), offset)
const from = ref(dateText(today - 7)),
  through = ref(dateText(today - 1))
const days = computed(() => period.value || ordinal(through.value) - ordinal(from.value) + 1)
const anchor = computed(() =>
  period.value ? props.end : (ordinal(through.value) + 1) * dayMs - offset * 60000,
)
const invalidRange = computed(
  () =>
    !Number.isInteger(days.value) ||
    days.value < 1 ||
    days.value > 30 ||
    anchor.value > props.end ||
    anchor.value < props.end - 179 * dayMs,
)
const model = ref('')
const metric = ref<Metric>(props.clientKey ? 'speed' : 'reference')
const quota = computed(() => kind.value !== 'traffic')
watch(quota, (q) => (metric.value = q ? 'reference' : 'speed'))
const options = computed(() =>
  Object.entries(fields)
    .filter(([key]) => ['reference', 'base'].includes(key) === quota.value)
    .map(([value, label]) => ({ label, value })),
)
const result = ref<Trend>()
const retry = ref(0),
  busy = ref(false),
  failure = ref('')
const cursor = ref<number | null>(null)
const hidden = ref<string[]>([])
let lastScope = ''
const query = computed(() =>
  JSON.stringify({
    ids: props.accounts.map((a) => a.row.id).sort(),
    clientKeyId: props.clientKey || null,
    window: kind.value,
    days: days.value,
    end: anchor.value,
    model: model.value || null,
  }),
)
watch(
  [query, () => props.loading, () => props.end, () => props.error, retry, recomputation],
  async (_, __, cleanup) => {
    let stale = false
    cleanup(() => (stale = true))
    const signature = JSON.stringify([
      props.accounts.map((a) => a.row.id).sort(),
      props.clientKey,
      kind.value,
      days.value,
      period.value ? null : anchor.value,
      model.value,
    ])
    if (lastScope !== signature || props.error || !props.end) {
      result.value = undefined
      cursor.value = null
      hidden.value = []
    }
    lastScope = signature
    busy.value = false
    failure.value = ''
    if (
      props.loading ||
      !props.end ||
      props.error ||
      !props.accounts.length ||
      (quota.value && props.clientKey)
    )
      return
    if (invalidRange.value) {
      failure.value = '请选择已结束的日期，连续 1 至 30 天，结束日期在近 179 天内。'
      return
    }
    if (props.accounts.length > 1000) {
      failure.value = '一次最多分析 1,000 个账号，请先筛选。'
      return
    }
    busy.value = true
    try {
      const r = await readReport<Trend>('trends', JSON.parse(query.value), props.end, false)
      if (!r.lines) throw Error()
      if (!stale) result.value = r
    } catch (e) {
      if (!stale && e instanceof ScopeError) result.value = undefined
      if (!stale) failure.value = '趋势读取失败，请缩小范围或重试。'
    } finally {
      if (!stale) busy.value = false
    }
  },
  { immediate: true },
)
function value(v?: Row): number | null {
  if (!v) return null
  if (metric.value === 'success') return v.requests ? (100 * (v.success ?? 0)) / v.requests : null
  return v[metric.value] ?? null
}
function format(n: number | null) {
  if (n === null) return '—'
  if (quota.value) return amount(n)
  if (metric.value === 'speed') return num(n) + ' tok/s'
  if (['p50', 'p95'].includes(metric.value))
    return n >= 1000 ? num(n / 1000) + ' s' : num(n) + ' ms'
  return num(n) + (metric.value === 'requests' ? ' 次' : '%')
}
const length = computed(() => (invalidRange.value ? 0 : days.value * 24))
const charts = computed(() =>
  Object.entries(result.value?.lines ?? {})
    .sort(([a], [b]) => a.localeCompare(b, 'zh-CN', { numeric: true }))
    .map(([plan, line], i) => {
      const entries = new Map(line.hours.map((v) => [v.index, v]))
      const points = Array.from({ length: length.value }, (_, index) => value(entries.get(index)))
      const summary = quota.value
        ? metric.value === 'reference'
          ? line.reference
          : line.base
        : value(line.total)
      return {
        plan,
        line,
        points,
        entries,
        summary,
        color:
          [
            'var(--accent)',
            'var(--teal)',
            'var(--signal)',
            'var(--z-color-error)',
            'var(--z-color-info)',
          ][i] ?? 'hsl(' + i * 137 + ' 60% 52%)',
      }
    }),
)
const visible = computed(() => charts.value.filter((c) => !hidden.value.includes(c.plan)))
const maximum = computed(() =>
  Math.max(0, ...visible.value.map((c) => Math.max(0, ...c.points.map((n) => n ?? 0)))),
)
const observed = computed(() => visible.value.some((c) => c.points.some((n) => n !== null)))
const x = (i: number) => (1000 * i) / (length.value - 1)
const y = (n: number) => 235 - (220 * n) / (maximum.value || 1)
const series = computed(() =>
  visible.value.map((c) => {
    const dots = c.points.flatMap((n, i) => (n === null ? [] : [{ i, x: x(i), y: y(n) }]))
    const path = dots
      .map((p) => (p.i && c.points[p.i - 1] !== null ? 'L' : 'M') + p.x + ',' + p.y)
      .join(' ')
    return { ...c, dots, path }
  }),
)
function toggle(plan: string, checked: boolean) {
  hidden.value = checked ? hidden.value.filter((p) => p !== plan) : [...hidden.value, plan]
}
function locate(event: PointerEvent) {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect()
  cursor.value = Math.min(
    length.value - 1,
    Math.max(0, Math.round(((event.clientX - box.left) / box.width) * (length.value - 1))),
  )
}
const current = computed(() => cursor.value ?? length.value - 1)
const startAt = (i: number) => time((result.value?.start ?? 0) + hour * i)
const zone = Intl.DateTimeFormat().resolvedOptions().timeZone
</script>
<template>
  <ZCard title="额度与性能趋势">
    <template #actions>
      <div class="controls trend-options">
        <ZSelect
          size="small"
          aria-label="趋势类别"
          class="filter"
          v-model="kind"
          :options="[
            { value: 'week', label: '周额度估算' },
            { value: 'short', label: '5H 额度估算' },
            { value: 'traffic', label: '请求性能' },
          ]"
        />
        <ZSelect
          size="small"
          aria-label="趋势指标"
          class="filter"
          v-model="metric"
          :options="options"
        />
        <ZSelect
          size="small"
          aria-label="趋势时段"
          class="filter"
          v-model="period"
          :options="[
            { value: 1, label: '近 24 小时' },
            { value: 7, label: '近 7 天' },
            { value: 30, label: '近 30 天' },
            { value: 0, label: '自定义日期' },
          ]"
        />
      </div>
    </template>
    <div class="stack">
      <div v-if="!period" class="controls">
        <ZDatePicker aria-label="趋势开始日" v-model="from" value-format="YYYY-MM-DD" />
        <span>至</span>
        <ZDatePicker aria-label="趋势结束日" v-model="through" value-format="YYYY-MM-DD" />
      </div>
      <div v-if="clientKey && quota" class="line">
        <small>额度由同一账号下的全部 Key 共享，单个 Key 可查看请求性能。</small
        ><ZButton @click="emit('reset')">切换到全部账号</ZButton>
      </div>
      <p v-else-if="props.error || failure" class="warn">
        {{ props.error || failure }} <ZButton v-if="failure" @click="retry++">重试</ZButton>
      </p>
      <p v-if="(busy || loading) && !result">正在汇总每小时观测…</p>
      <ZEmpty
        v-else-if="!result && !failure && !props.error && !(clientKey && quota)"
        title="暂无可分析的账号"
      />
      <template v-else-if="result">
        <div class="line">
          <small
            >{{ time(result.start) }} – {{ time(result.end) }} · {{ zone }} ·
            每小时一个点，缺测断线</small
          >
          <ZTag v-if="quota" size="small">{{
            result.estimatedBefore
              ? '近 7 天含首版价格回算'
              : result.version === null
                ? '目录价预览'
                : '价格版本 ' + result.version
          }}</ZTag>
          <ZSelect
            size="small"
            aria-label="趋势模型"
            class="wide-field"
            filterable
            v-model="model"
            :options="[
              { label: '全部实际模型', value: '' },
              ...result.models.map((value) => ({ value, label: value })),
            ]"
          />
        </div>
        <small class="warn" v-if="result.partial || result.skipped || result.missing"
          >资料缺失 {{ result.missing }} 个 · 额度历史未读完 {{ result.skipped }} 个。{{
            result.partial ? '扫描未完成，不能代表完整范围。' : ''
          }}</small
        >
        <ZEmpty v-if="!charts.length" title="暂无可用样本" description="请检查范围或切换时段。" />
        <div v-else class="trend-layout">
          <div class="trend-list">
            <small>{{ quota ? '近 12 小时 · 加权中位数' : '所选时段 · ' + fields[metric] }}</small>
            <div v-for="c in charts" :key="c.plan" class="trend-entry">
              <div class="line">
                <ZCheckbox
                  :model-value="!hidden.includes(c.plan)"
                  @update:model-value="toggle(c.plan, $event)"
                >
                  <template #label
                    ><b :style="{ color: c.color }">{{ planName(c.plan) }}</b></template
                  >
                </ZCheckbox>
                <strong>{{ format(c.summary) }}</strong>
              </div>
              <small v-if="quota"
                >{{ c.line.accounts }} 个账号 · {{ c.line.cycles }} 个有效周期样本</small
              >
              <small v-else
                >{{ c.line.total?.requests }} 次请求 · {{ c.line.total?.timed }} 条耗时 ·
                {{ c.line.total?.measured }} 条速度</small
              >
            </div>
          </div>
          <div class="trend-chart" v-if="observed">
            <small>{{ quota ? '每小时加权均值' : fields[metric] }}</small>
            <div class="trend-axis-grid">
              <div class="trend-y">
                <small v-for="k in [1, 0.5, 0]" :key="k">{{ format(k * maximum) }}</small>
              </div>
              <div
                class="trend-plot"
                tabindex="0"
                role="slider"
                aria-label="逐小时趋势"
                :aria-valuemin="0"
                :aria-valuemax="length - 1"
                :aria-valuenow="current"
                :aria-valuetext="startAt(current)"
                @pointermove="locate"
                @pointerdown="locate"
                @keydown.left.prevent="cursor = Math.max(0, current - 1)"
                @keydown.right.prevent="cursor = Math.min(length - 1, current + 1)"
                @keydown.home.prevent="cursor = 0"
                @keydown.end.prevent="cursor = length - 1"
              >
                <svg viewBox="0 0 1000 250" preserveAspectRatio="none" aria-hidden="true">
                  <path
                    v-for="i in [15, 70, 125, 180, 235]"
                    :key="i"
                    :d="'M0,' + i + 'H1000'"
                    stroke="var(--edge)"
                    vector-effect="non-scaling-stroke"
                  />
                  <g v-for="s in series" :key="s.plan" :style="{ color: s.color }">
                    <path
                      :d="s.path"
                      fill="none"
                      stroke="currentColor"
                      stroke-width="2"
                      vector-effect="non-scaling-stroke"
                    />
                    <path
                      v-for="dot in s.dots"
                      :key="dot.i"
                      :d="'M' + dot.x + ',' + dot.y + 'v0.1'"
                      stroke="currentColor"
                      stroke-width="5"
                      stroke-linecap="round"
                      vector-effect="non-scaling-stroke"
                    />
                  </g>
                  <path
                    :d="'M' + x(current) + ',0V250'"
                    stroke="var(--muted)"
                    stroke-dasharray="3 4"
                    vector-effect="non-scaling-stroke"
                  />
                </svg>
              </div>
              <div class="line trend-x">
                <small>{{ startAt(0) }}</small>
                <small>{{ startAt(Math.floor(length / 2)) }}</small>
                <small>{{ startAt(length - 1) }}</small>
              </div>
            </div>
            <div class="controls" aria-live="polite">
              <b>{{ startAt(current) }} 起</b>
              <small v-for="s in series" :key="s.plan" :style="{ color: s.color }"
                >{{ planName(s.plan) }} {{ format(s.points[current]) }}
                <template v-if="s.entries.has(current)"
                  >·
                  {{
                    quota
                      ? num(s.entries.get(current)!.points!) + ' 点'
                      : s.entries.get(current)?.requests + ' 次'
                  }}</template
                ></small
              >
            </div>
          </div>
          <ZEmpty
            v-else
            size="small"
            :title="visible.length ? '没有达到条件的小时样本' : '请勾选要比较的套餐'"
            :description="
              quota
                ? '每小时至少需要 5 个额度百分点和可计价的匹配用量。'
                : '此时段没有完整的对应数据。'
            "
          />
        </div>
        <InfoDialog title="趋势计算说明">
          <p v-if="quota">
            仅统计订阅账号。指定模型后只统计全部请求均属于该型号的观测区间。近 12
            小时按账号和重置周期合并，每组至少 5
            个百分点，按消耗百分点取加权中位数。曲线按区间结束时间归入小时，按套餐汇总等价值 ÷
            消耗百分点 × 100。未匹配 {{ result.coverage.unmatched }} 条，缺价区间涉及
            {{ result.coverage.unpriced }} 条。估算受价格、缓存和使用方式影响。按历史版本计价，最近
            7 天内可按首版补算，未设置价格时预览当前目录。比较同一基准价与 Token 容量见「用量 →
            模型用量与效率 → 长期模型对比」。
          </p>
          <p v-else>
            按请求开始时间分组。输出速度为成功请求的输出 Token
            合计除以对应请求耗时总秒数，包含等待、传输和生成。P50、P95
            表示端到端耗时分位数。缓存命中按可比输入加权。API Key 上游单列。
          </p>
        </InfoDialog>
      </template>
    </div>
  </ZCard>
</template>
