<script setup lang="ts">
import ModelDistribution from './ModelDistribution.vue'
import InfoDialog from './InfoDialog.vue'
import { computed, ref } from 'vue'
import { ZCard, ZButton, ZEmpty, ZInputNumber, ZTag, ZTable } from '@codex-proxy/ui'
import { amount, efficiency, type Report } from './economics'
import { num, planName, time, hour } from './metrics'
import { useCompactTable } from './layout'
import Paged from './Paged.vue'
const props = defineProps<{ report: Report }>()
const emit = defineEmits<{ show: [ids: string[], heading: string] }>()
const compact = useCompactTable()
const utilization = ref(85)
const rows = computed(() => efficiency(props.report, utilization.value))
const active = ref('')
const identity = (row: { plan: string; model: string | null }) =>
  JSON.stringify([row.plan, row.model])
const current = computed(
  () => rows.value.find((row) => identity(row) === active.value) ?? rows.value[0],
)
const weekly = computed(() => props.report.window === 'week')
const name = (model: string | null) => model ?? '混合模型'
const percent = (n: number | null) => (n === null ? '—' : (n > 0 ? '+' : '') + num(n) + '%')
</script>
<template>
  <ZCard
    title="模型用量与效率"
    :description="weekly ? '按每 100 个周额度百分点折算' : '按每 100 个 5H 额度百分点折算'"
  >
    <template #actions>
      <div class="controls">
        <InfoDialog title="折算说明">
          <p>
            用量和缓存按在册账号的当前套餐汇总。消耗和折算只使用同套餐下可匹配的观测。混合区间可展开查看组成。
            同一账号的相邻观测按结束时间落入的 10
            分钟时间段合并，再按记录中的模型归类。同套餐、同窗口内累计至少 5
            个百分点后才折算。已计价的零增量区间一并累计，混合模型单列。外部使用和整数读数会影响估算。
          </p>
          <p v-if="report.days === 1">
            切换到近 7 天，可比较最近 24 小时与此前 6 天去加价后的单位额度价值。
          </p>
          <p v-else>
            变化按去加价后的单位额度价值计算，比较最近 24 小时与此前 6 天。两段都需达到 5
            个百分点。变化可能来自缓存、档位或价格调整，不能单独证明上游变更额度。
          </p>
          <p v-if="weekly">
            每 $1
            成本按各观测段内的参与时长和生效价格折算周成本，再按消耗百分点加权，除以匹配金额及假设利用率。修改假设不改变期间收支。
          </p> </InfoDialog
        ><template v-if="weekly"
          >假设利用率
          <ZInputNumber
            class="daily"
            v-model="utilization"
            aria-label="假设利用率"
            :min="1"
            :max="100"
            unit="%"
        /></template>
      </div>
    </template>
    <div class="stack">
      <ZEmpty
        v-if="!rows.length"
        title="尚无匹配的额度区间"
        description="需要同套餐、同重置周期内间隔不超过 4 小时的两次观测，以及区间内可计价的用量。可切换到近 7 天。"
      />
      <Paged v-else :items="rows" label="模型效率" v-slot="{ rows: batch }">
        <ZTable
          :data="batch"
          :columns="
            compact
              ? [{ key: 'model', kind: 'custom', label: '模型与额度', minWidth: 185 }]
              : [
                  { key: 'model', label: '实际模型 / 套餐', minWidth: 190 },
                  { key: 'usage', label: '用量 / 缓存', kind: 'numeric', minWidth: 116 },
                  { key: 'points', label: '消耗百分点', kind: 'numeric', minWidth: 120 },
                  { key: 'ref', label: weekly ? '等效周额度' : '等效 5H', kind: 'numeric' },
                  { key: 'base', label: '去加价', kind: 'numeric' },
                  { key: 'change', label: '近 24h 变化', kind: 'numeric', minWidth: 120 },
                  ...(weekly
                    ? [
                        {
                          key: 'unit',
                          label: '每 $1 成本',
                          kind: 'numeric' as const,
                          minWidth: 124,
                        },
                      ]
                    : []),
                ]
          "
        >
          <template #model="{ row }">
            <ZButton
              class="account-link"
              variant="link"
              type="primary"
              @click="active = identity(row)"
              :title="name(row.model)"
              ><span class="ellipsis">{{ name(row.model) }}</span></ZButton
            >
            <small
              >{{ planName(row.plan) }} · {{ row.stats.records }} 条 ·
              {{ row.stats.intervals }} 段</small
            >
            <small v-if="row.model === null">点选查看模型组成</small>
            <template v-if="compact"
              ><small
                >{{ num(row.stats.points) }} 个百分点 · 折算 {{ amount(row.ref) }} · 去加价
                {{ amount(row.base) }}</small
              >
              <small
                >近 24h 变化 {{ percent(row.change) }}
                <template v-if="weekly"
                  >· 每 $1 成本 {{ amount(row.unit, '¥', 4) }}</template
                ></small
              ></template
            >
          </template>
          <template #usage="{ row }">
            <template v-if="row.traffic"
              ><b>{{ num(row.traffic.count) }} 条</b>
              <small
                >{{ num(row.traffic.input + row.traffic.output) }} Token ·
                {{
                  row.traffic.input
                    ? num((100 * row.traffic.cached) / row.traffic.input) + '%'
                    : '—'
                }}</small
              ></template
            >
            <span v-else>—</span>
          </template>
          <template #points="{ row }">{{ num(row.stats.points) }}</template>
          <template #ref="{ row }">{{ amount(row.ref) }}</template>
          <template #base="{ row }">{{ amount(row.base) }}</template>
          <template #change="{ row }">{{ percent(row.change) }}</template>
          <template #unit="{ row }">{{ amount(row.unit, '¥', 4) }}</template>
        </ZTable>
      </Paged>
    </div>
  </ZCard>
  <ZCard
    v-if="current"
    :title="name(current.model)"
    :description="planName(current.plan) + ' · 按区间结束时间分组'"
  >
    <template #actions
      ><ZButton size="small" @click="emit('show', current.ids, '参与核算的账号')"
        >查看 {{ current.ids.length }} 个账号</ZButton
      ></template
    >
    <div class="stack">
      <ModelDistribution
        v-if="current.model === null"
        :key="current.plan"
        :report="report"
        :mixed-plan="current.plan"
      />
      <div class="money-grid">
        <div>
          <small>匹配用量</small><strong>{{ amount(current.stats.reference) }}</strong
          ><small>去加价 {{ amount(current.stats.base) }}</small>
        </div>
        <div>
          <small>有效区间</small><strong>{{ current.stats.intervals }} 段</strong
          ><small>合计 {{ num(current.stats.duration / hour) }} 账号小时</small>
        </div>
        <div>
          <small>每 1% 等价值</small
          ><strong>{{ amount(current.ref === null ? null : current.ref / 100, '$', 4) }}</strong
          ><small>{{ num(current.stats.points) }} 个百分点</small>
        </div>
        <div>
          <small>每 1% 去加价</small
          ><strong>{{ amount(current.base === null ? null : current.base / 100, '$', 4) }}</strong
          ><ZTag v-if="current.ref === null" type="warning" size="small">累计不足 5 个百分点</ZTag>
        </div>
      </div>
      <div class="estimate-note" v-if="current.ref !== null">
        <span
          >{{ amount(current.stats.reference, '$', 4) }} × {{ num(100 / current.stats.points) }} ≈
          <b>{{ amount(current.ref) }}</b> / 满窗</span
        >
        <span v-if="weekly && current.unit !== null">
          折算成本 {{ amount(current.consumed, '¥', 4) }} ÷ 匹配金额 ÷ {{ utilization }}% ≈
          <b>{{ amount(current.unit, '¥', 4) }}</b> / $1
        </span>
        <span v-else-if="weekly && current.consumed === null">成本覆盖不全，暂不折算单位成本</span>
        <span v-if="current.stats.points < 10" class="warn"
          >样本较少，单个读数变化 1 点就会影响超过 10% 的累计百分点。</span
        >
      </div>
      <template v-if="report.days === 7">
        <div v-for="d in current.daily" :key="d.day" class="eff-day">
          <span>{{ time(report.start + d.day * 24 * hour) }} 起</span>
          <span class="track"
            ><i
              :style="{
                width: (100 * d.points) / Math.max(1, ...current.daily.map((v) => v.points)) + '%',
              }"
          /></span>
          <small>{{ d.intervals ? num(d.points) + ' 点' : '缺测' }}</small>
          <span>折算 {{ amount(d.ref) }} · 去加价 {{ amount(d.normalized) }}</span>
        </div>
      </template>
    </div>
  </ZCard>
  <details>
    <summary>模型使用分布 · 含混合和未匹配记录</summary>
    <ModelDistribution :report="report" />
  </details>
  <small
    >未匹配请求 {{ report.coverage.unmatched }} 条 · 缺价区间涉及 {{ report.coverage.unpriced }} 条
    · 无用量区间 {{ report.coverage.empty }} 段 · 未分配
    {{ num(report.coverage.unallocated) }} 个百分点 · 历史不完整
    {{ report.coverage.incomplete }} 个账号</small
  >
</template>
