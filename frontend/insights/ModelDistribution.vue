<script setup lang="ts">
import { computed } from 'vue'
import { amount, distribution, pct, type Report } from './economics'
import { num } from './metrics'
import Paged from './Paged.vue'
const props = defineProps<{ report: Report; mixedPlan?: string }>()
const items = computed(() => distribution(props.report, props.mixedPlan))
</script>
<template>
  <div class="distribution">
    <small v-if="mixedPlan"
      >仅含本套餐混合区间内的已计价用量。额度变化由多个模型共同观测，无法分摊到单个模型。</small
    >
    <small v-else
      >覆盖率 = 单模型有效区间内的记录数 ÷ 该模型全部用量记录数。金额占比只含已计价部分。</small
    >
    <Paged :items="items" :label="mixedPlan ? '混合区间组成' : '全部模型'" v-slot="{ rows }">
      <div v-for="m in rows" :key="m.model" class="model-line">
        <div>
          <b>{{ m.model || '缺少模型' }}</b>
          <small
            >{{ num(m.count) }} 条 · {{ pct(m.records)
            }}<template v-if="m.priced !== m.count"> · 已计价 {{ num(m.priced) }}</template></small
          >
        </div>
        <div>
          <b>{{ m.priced ? amount(m.reference) : '—' }}</b> · {{ pct(m.share) }}
          <span class="track"><i :style="{ width: (m.share ?? 0) + '%' }" /></span>
          <small>去加价 {{ m.priced ? amount(m.base) : '—' }}</small>
        </div>
        <div>
          输入 {{ num(m.input) }} · 输出 {{ num(m.output) }}
          <small>缓存 {{ num(m.cached) }} · {{ pct(m.cache) }}</small>
        </div>
        <div v-if="!mixedPlan">
          <b>{{ pct(m.coverage) }}</b
          ><small>独立归因覆盖率</small>
        </div>
      </div>
    </Paged>
  </div>
</template>
<style scoped>
.model-line {
  display: grid;
  align-items: center;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) minmax(0, 1.4fr) auto;
  gap: 10px 24px;
  padding: 14px 0;
  border-bottom: 1px solid var(--edge);
  font-variant-numeric: tabular-nums;
  overflow-wrap: anywhere;
}
.model-line:last-child {
  border: 0;
}
.model-line small {
  display: block;
  margin-top: 3px;
}
.model-line .track {
  display: block;
  margin: 6px 0;
  height: 5px;
}
@media (max-width: 960px) {
  .model-line {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
@media (max-width: 480px) {
  .model-line {
    grid-template-columns: 1fr;
    gap: 6px;
  }
}
</style>
