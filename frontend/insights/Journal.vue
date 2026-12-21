<script setup lang="ts">
import { computed, ref, watch, onMounted } from 'vue'
import { ZCard, ZButton, ZSelect, ZEmpty, ZTable, ZTag, ZConfirmDialog } from '@codex-proxy/ui'
import { trackDialogViewport } from '../src/dialogViewport'
import { journal, updateJournal, syncing, message, journalError } from './journal'
import { amount, personal, factor, pct } from './economics'
import { dateText } from './lifespan'
import { num } from './metrics'
import { useCompactTable } from './layout'
import InfoDialog from './InfoDialog.vue'
import Paged from './Paged.vue'
defineProps<{ manage?: boolean }>()
const compact = useCompactTable()
const days = ref(7),
  confirm = ref(false)
watch(confirm, (v, _, clean) => {
  if (v) clean(trackDialogViewport())
})
onMounted(() => {
  if (!journal.value && !syncing.value) void updateJournal('read')
})
const rows = computed(() =>
  Object.entries(journal.value?.data.days ?? {})
    .map(([key, d]) => {
      const p = personal(d, d.cost, d.version !== null)
      return {
        day: Number(key),
        date: dateText(Number(key)),
        ...p,
        requests: d.traffic.requests,
        speed: d.traffic.speed,
        cache: d.traffic.cache,
        estimated: d.estimated,
        members: d.members,
        priced: d.priced,
        count: d.count,
        cost: d.cost,
      }
    })
    .sort((a, b) => b.day - a.day),
)
const options = {
  rate: '自用倍率',
  net: '个人净支出',
  requests: '请求量',
  cache: '缓存命中率',
  speed: '输出速度',
  shared: '共享占比',
}
const metric = ref<keyof typeof options>('rate')
const span = ref(30)
const points = computed(() => {
  const today = journal.value?.today ?? 0
  const byDay = new Map(rows.value.map((r) => [r.day, r]))
  const result = Array.from(
    { length: span.value },
    (_, i) => byDay.get(today - span.value + i)?.[metric.value] ?? null,
  )
  const values = result.filter((n): n is number => n !== null)
  const begin = Math.max(
    0,
    result.findIndex((n) => n !== null),
  )
  const finish = Math.max(
    begin,
    result.length - 1 - [...result].reverse().findIndex((n) => n !== null),
  )
  const max = Math.max(0, ...values),
    min = Math.min(0, ...values)
  return {
    values,
    first: dateText(today - span.value + begin),
    last: dateText(today - span.value + finish),
    dots: result.map((v, i) =>
      v === null
        ? null
        : {
            x: begin === finish ? 500 : 5 + ((i - begin) * 990) / (finish - begin),
            y: 132 - (122 * (v - min)) / (max - min || 1),
            v,
            date: dateText(today - span.value + i),
          },
    ),
  }
})
const fmt = (n: number) =>
  metric.value === 'rate'
    ? factor(n)
    : metric.value === 'net'
      ? amount(n, '¥')
      : num(n) +
        (['shared', 'cache'].includes(metric.value)
          ? '%'
          : metric.value === 'speed'
            ? ' tok/s'
            : ' 次')
</script>
<template>
  <ZCard v-if="manage" title="每日汇总">
    <template #actions
      ><InfoDialog title="存储与隐私">
        <p>
          全实例共用，按 UTC
          自然日保存付费订阅池的请求、性能、成本与用量合计。只保存汇总，无账号、Key
          或请求明细。最多保留 180 天，写入时清理旧数据。
        </p>
        <p>
          开启时回看 7 天。以后在全部账号范围打开插件时补齐已结束的日期，每次最多补 30
          天。没有定时后台服务。手动重算仅使用 CPR 仍保留的用量，无法恢复已删除历史。
        </p>
        <p>
          无记录的日期留空。扫描不完整不会覆盖旧数据。价格版本优先保留近 30 天，存储紧张时缩至 7
          天，缺少历史成本时仍可观察请求和性能。
        </p>
      </InfoDialog></template
    >
    <div class="stack">
      <div class="line">
        <div class="controls">
          <ZTag :type="journal?.data.enabled ? 'success' : 'default'">{{
            journal?.data.enabled ? '自动补算已开启' : '自动补算已关闭'
          }}</ZTag>
          <span v-if="journal"
            >{{ rows.length }} 天 · {{ num(journal.bytes / 1024) }} / 256 KiB</span
          >
        </div>
        <div class="controls">
          <ZButton @click="updateJournal('read')" :disabled="syncing">重新读取汇总</ZButton>
          <ZButton
            type="primary"
            :disabled="!journal || syncing || journalError"
            @click="updateJournal(journal?.data.enabled ? 'pause' : 'enable')"
            >{{ journal?.data.enabled ? '暂停自动补算' : '开启自动补算' }}</ZButton
          >
        </div>
      </div>
      <p>全池按 UTC 日汇总，保留 180 天。仅在使用插件时补算，不查询上游。</p>
      <div class="line">
        <div class="controls">
          <ZSelect
            size="small"
            class="filter"
            aria-label="重算天数"
            v-model="days"
            :options="[1, 7, 14, 30].map((value) => ({ value, label: '过去 ' + value + ' 天' }))"
          />
          <ZButton
            :disabled="!journal || syncing || journalError"
            @click="updateJournal('rebuild', days)"
            >重算每日汇总</ZButton
          >
        </div>
        <ZButton
          variant="text"
          type="danger"
          :disabled="!rows.length || syncing || journalError"
          @click="confirm = true"
          >清空每日汇总</ZButton
        >
      </div>
      <ZConfirmDialog
        v-model="confirm"
        title="清空每日汇总？"
        description="这会清除本实例的每日汇总并关闭自动补算。CPR 已清理的历史无法恢复。价格、账号登记与上游记录不受影响。"
        destructive
        confirm-text="清空"
        @confirm="updateJournal('clear')"
      /></div
  ></ZCard>
  <p v-if="message || syncing" :class="{ warn: journalError }" aria-live="polite">
    {{ syncing ? '正在处理每日汇总…' : message }}
  </p>
  <ZCard
    :description="
      ['net', 'rate'].includes(metric)
        ? 'UTC 价格模拟，按当时的价格名单计算，不含实付更正或退款。实际逐日费用见订阅 → 账号交付。'
        : undefined
    "
    title="全池日趋势"
    v-if="!manage"
  >
    <template #actions
      ><div class="controls">
        <ZSelect
          size="small"
          class="filter"
          aria-label="每日指标"
          v-model="metric"
          :options="Object.entries(options).map(([value, label]) => ({ value, label }))"
        />
        <ZSelect
          size="small"
          class="filter"
          aria-label="每日范围"
          v-model="span"
          :options="[7, 30, 90, 180].map((value) => ({ value, label: '近 ' + value + ' 天' }))"
        /></div
    ></template>
    <ZEmpty
      v-if="!rows.length"
      title="暂无每日记录"
      description="在「设置 → 数据管理」开启自动补算或手动重算。"
    />
    <div v-else class="stack">
      <div class="daily-summary">
        <b v-if="points.values.length">最近 {{ fmt(points.values[points.values.length - 1]) }}</b>
        <span v-if="points.values.length">最低 {{ fmt(Math.min(...points.values)) }}</span>
        <span v-if="points.values.length">最高 {{ fmt(Math.max(...points.values)) }}</span>
        <span>{{ points.values.length }} / {{ span }} 天有数据</span>
        <small>{{ points.first }} — {{ points.last }} · UTC</small>
      </div>
      <svg
        v-if="points.values.length"
        class="daily-chart"
        viewBox="0 0 1000 145"
        preserveAspectRatio="none"
        role="img"
        :aria-label="options[metric] + '每日变化'"
      >
        <path v-for="v in [10, 71, 132]" :key="v" :d="'M0 ' + v + 'H1000'" stroke="var(--edge)" />
        <template v-for="(dot, i) in points.dots" :key="i">
          <g v-if="dot">
            <path
              v-if="i && points.dots[i - 1]"
              :d="
                'M' +
                points.dots[i - 1]!.x +
                ' ' +
                points.dots[i - 1]!.y +
                'L' +
                dot.x +
                ' ' +
                dot.y
              "
              stroke="currentColor"
              stroke-width="2"
              vector-effect="non-scaling-stroke"
            />
            <circle :cx="dot.x" :cy="dot.y" r="4" fill="currentColor">
              <title>{{ dot.date }} · {{ fmt(dot.v) }}</title>
            </circle>
          </g>
        </template>
      </svg>
      <ZEmpty v-else size="small" title="此时段没有该指标" />
      <Paged
        :items="rows.filter((r) => r.day >= (journal?.today ?? 0) - span)"
        :key="span"
        label="每日汇总"
        v-slot="{ rows: items }"
      >
        <ZTable
          :data="items"
          :columns="
            compact
              ? [{ key: 'date', label: '日期与用量', kind: 'custom' }]
              : [
                  { key: 'date', label: '日期 · UTC', kind: 'custom', minWidth: 155 },
                  { key: 'requests', label: '请求量', kind: 'numeric' },
                  { key: 'speed', label: '速度 tok/s', kind: 'numeric' },
                  { key: 'cache', label: '命中率', kind: 'numeric' },
                  { key: 'shared', label: '共享占比', kind: 'numeric' },
                  { key: 'net', label: '净支出', kind: 'numeric' },
                  { key: 'rate', label: '自用倍率', kind: 'numeric' },
                ]
          "
        >
          <template #date="{ row }"
            ><b>{{ row.date }}</b>
            <ZTag v-if="row.pricedOnly" size="small">计价 {{ row.priced }} / {{ row.count }}</ZTag
            ><ZTag v-if="row.estimated" size="small">回算</ZTag>
            <small v-if="compact"
              >{{ num(row.requests) }} 次 · {{ row.speed == null ? '—' : num(row.speed) }} tok/s ·
              命中 {{ pct(row.cache) }} · 共享 {{ pct(row.shared) }} · {{ amount(row.net, '¥') }} ·
              {{ factor(row.rate) }}</small
            ></template
          >
          <template #requests="{ row }">{{ num(row.requests) }}</template
          ><template #speed="{ row }">{{ row.speed === null ? '—' : num(row.speed) }}</template
          ><template #cache="{ row }">{{ pct(row.cache) }}</template
          ><template #shared="{ row }">{{ pct(row.shared) }}</template
          ><template #net="{ row }">{{ amount(row.net, '¥') }}</template
          ><template #rate="{ row }">{{ factor(row.rate) }}</template>
        </ZTable></Paged
      >
    </div>
  </ZCard>
</template>

<style scoped>
.daily-summary {
  display: flex;
  align-items: baseline;
  gap: 6px 22px;
  flex-wrap: wrap;
  font-variant-numeric: tabular-nums;
}
.daily-summary span,
.daily-summary small {
  font-size: 13px;
  color: var(--muted);
}
.daily-summary b {
  font-size: 18px;
}
</style>
