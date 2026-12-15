<script setup lang="ts">
import { computed, ref } from 'vue'
import {
  forecast,
  hour,
  label,
  num,
  planName,
  summarize,
  time,
  windows,
  type Account,
} from './metrics'
const props = defineProps<{
  rows: Account[]
  plan: string
  end: number
  mode: string
  horizon: number
}>()
const emit = defineEmits<{ show: [ids: string[], title: string] }>()
const reasons = computed(() => {
  const counts = new Map<string, number>()
  for (const { planReason } of props.rows) counts.set(planReason, (counts.get(planReason) ?? 0) + 1)
  return [...counts].map(([reason, n]) => reason + ' ' + n + ' 个').join('、')
})
const historical = computed(() =>
  props.rows.filter((a) => a.classified && a.origin === '额度历史' && !a.current),
)
const custom = ref(1)
const stats = computed(() => windows.map((k) => ({ k, ...summarize(props.rows, k, props.end) })))
const projection = computed(() =>
  forecast(props.rows, props.end, props.horizon, props.mode, custom.value),
)
const max = computed(() =>
  Math.max(0.01, ...projection.value.points.flatMap((p) => [p.left, p.gap])),
)
const risk = computed(() => projection.value.points.find((p) => p.gap > 0.00001))
const next = computed(
  () => props.rows.filter((a) => a.recovery).sort((a, b) => a.recovery! - b.recovery!)[0],
)
const peak = computed(() => Math.max(0.01, ...stats.value[0].bins.map((b) => b.points)))
const busy = computed(() => stats.value[0].bins.findIndex((b) => b.points === peak.value))
</script>
<template>
  <section>
    <div class="line">
      <h2>
        {{ planName(plan) }} <small>· {{ rows.length }} 个启用</small>
      </h2>
      <label v-if="mode === 'custom' && plan"
        >周份额 / 天 <input type="number" min="0.01" step=".1" v-model.number="custom"
      /></label>
      <button v-if="next" class="link" @click="emit('show', [next.row.id], '下一次可能恢复')">
        可能恢复 {{ time(next.recovery) }} ↗
      </button>
      <small v-else-if="rows.some((a) => a.state === '受限')">受限账号缺少恢复时间</small>
    </div>
    <p v-if="historical.length">
      含 {{ historical.length }} 个按历史套餐归类的账号，最早记录
      {{ time(Math.min(...historical.map((a) => a.at!))) }}。份数按该套餐估算。
    </p>
    <p v-if="!plan">{{ reasons }}。仅对有效账号等权平均，不折算套餐份数。</p>
    <div class="grid">
      <button
        v-for="s in stats"
        :key="s.k"
        class="stat"
        @click="
          emit(
            'show',
            rows.map((a) => a.row.id),
            label[s.k] + ' · 观测依据',
          )
        "
      >
        <span>{{ label[s.k] }} · {{ plan ? '账面余量' : '平均剩余' }} ↗</span>
        <strong>{{
          !plan && s.average !== null
            ? num(s.average) + '%'
            : s.known
              ? num(s.shares) + ' 份'
              : s.applicable || s.unknown
                ? '未知'
                : '不适用'
        }}</strong>
        <span v-if="s.average !== null" class="track"
          ><i
            :style="{ width: (plan ? (100 * s.shares) / (s.applicable || 1) : s.average) + '%' }"
          ></i
        ></span>
        <small
          >有效 {{ s.known }} / 适用 {{ s.applicable
          }}<template v-if="s.unknown"> · 适用性未知 {{ s.unknown }}</template></small
        >
        <small v-if="plan"
          >受限账号余量 {{ num(s.frozen) }} 份 · 24h 增量
          {{ s.samples ? num(s.total / 100) + ' 份' : '未知' }}（{{ s.samples }} 号）</small
        >
      </button>
    </div>
    <template v-if="plan"
      ><div class="line">
        <h3>周窗口趋势</h3>
        <b :class="{ warn: risk }">{{
          risk
            ? '首个缺口时段截至 ' + time(risk.time)
            : projection.points.length
              ? projection.included < projection.total
                ? '覆盖账号内未见缺口'
                : '情景内未见缺口'
              : mode === 'custom'
                ? '请检查需求与可用余量'
                : projection.included
                  ? '未观测到正消耗，可自定义需求'
                  : '暂无符合条件的账号，可自定义需求'
        }}</b>
      </div>
      <p>
        推演覆盖 {{ projection.included }} / {{ projection.total }} 个账号<template
          v-if="projection.included < projection.total"
        >
          · 只计算覆盖账号的需求与余量，不代表整池</template
        >
      </p>
      <div class="controls" v-if="projection.excluded.size">
        <small>未纳入</small>
        <button
          class="link"
          v-for="[reason, ids] in projection.excluded"
          :key="reason"
          @click="emit('show', ids, '未纳入推演 · ' + reason)"
        >
          {{ reason }} · {{ ids.length }} 个 ↗
        </button>
      </div>
      <div class="plots">
        <div>
          <small>已用增量 · 过去 24h / 每小时</small>
          <div class="bars">
            <button
              v-for="(bin, i) in stats[0].bins"
              :key="i"
              :class="{ missing: !bin.ids.size }"
              :aria-label="
                time(end + (i - 24) * hour) +
                ' · ' +
                (bin.ids.size ? num(bin.points / 100) + ' 份' : '缺数据')
              "
              :title="
                time(end + (i - 24) * hour) +
                ' · ' +
                (bin.ids.size ? num(bin.points / 100) + ' 份' : '缺数据')
              "
              @click="
                emit(
                  'show',
                  [...bin.ids],
                  time(end + (i - 24) * hour) +
                    ' · 观测增量 ' +
                    (bin.ids.size ? num(bin.points / 100) + ' 份' : '未知'),
                )
              "
            >
              <i
                v-if="bin.ids.size"
                :style="{ height: Math.max(2, (bin.points / peak) * 100) + '%' }"
              />
            </button>
          </div>
          <small
            >峰值
            {{ busy >= 0 ? num(peak / 100) + ' 份 · ' + time(end + (busy - 24) * hour) : '未知' }} ·
            斜纹缺测</small
          >
        </div>
        <div>
          <small>预计余量 / <span class="warn">累计缺口</span> · 未来 {{ horizon }}h</small>
          <div v-if="projection.points.length" class="bars forecast">
            <button
              v-for="p in projection.points"
              :key="p.time"
              :title="time(p.time) + ' · 剩 ' + num(p.left) + ' / 缺 ' + num(p.gap)"
              :aria-label="time(p.time) + ' 预计余量 ' + num(p.left) + ' 缺口 ' + num(p.gap)"
              @click="
                emit(
                  'show',
                  p.ids,
                  time(p.time) + ' · 剩 ' + num(p.left) + ' / 缺 ' + num(p.gap) + ' 份',
                )
              "
            >
              <i :style="{ height: (p.left / max) * 100 + '%' }" /><i
                class="gap"
                :style="{ height: (p.gap / max) * 100 + '%' }"
              />
            </button>
          </div>
          <div v-else class="empty">没有可靠速率或余量</div>
          <small
            >当前 → {{ time(end + horizon * hour) }} ·
            {{ projection.dual ? '双窗配对推演' : '仅周窗估算，5H 另见排期' }}</small
          >
        </div>
      </div>
      <div v-if="stats[1].applicable">
        <small>5H 已用增量 · 过去 24h / 每小时 · 独立刻度</small>
        <div class="bars short">
          <button
            v-for="(bin, i) in stats[1].bins"
            :key="i"
            :class="{ missing: !bin.ids.size }"
            :title="
              time(end + (i - 24) * hour) +
              ' · ' +
              (bin.ids.size ? num(bin.points / 100) + ' 份' : '缺数据')
            "
            @click="
              emit(
                'show',
                [...bin.ids],
                time(end + (i - 24) * hour) +
                  ' · 5H 增量 ' +
                  (bin.ids.size ? num(bin.points / 100) + ' 份' : '未知'),
              )
            "
          >
            <i
              v-if="bin.ids.size"
              :style="{
                height:
                  Math.max(
                    2,
                    (bin.points / Math.max(0.01, ...stats[1].bins.map((b) => b.points))) * 100,
                  ) + '%',
              }"
            />
          </button>
        </div>
      </div>
      <details>
        <summary>推演依据与覆盖</summary>
        常态取滚动 24h 观测增量除以
        24，忙时模拟其中最高单小时。自动推演只纳入周余量有效、限制可定位、过去一天至少 3 段且覆盖 12
        小时的账号，读取不完整或增量截断的账号除外。双窗另需两个窗口均满足条件且每号至少 3
        次同步增长。按周重置先后消耗，区间末仅计一次已知重置，后续 5H
        起点未知。缺口累计，恢复仍需实测。自定义仅指定周需求。不同窗口和套餐不能相加。
      </details></template
    >
  </section>
</template>
