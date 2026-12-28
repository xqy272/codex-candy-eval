<script setup lang="ts">
import { computed, ref } from 'vue'
import { ZButton, ZCard, ZCheckbox, ZDatePicker } from '@codex-proxy/ui'
import { type LifeReport, ordinal, dateText, localDay, invested } from './lifespan'
import { type Account } from './metrics'
import { post } from './data'
import { updateDelivery } from './reports'
import Paged from './Paged.vue'
const props = defineProps<{ accounts: Account[]; history: LifeReport[]; pending: boolean }>()
const emit = defineEmits<{ updated: [row: LifeReport]; open: [row: LifeReport] }>()
const roster = computed(() => new Map(props.accounts.map((a) => [a.row.id, a.row])))
const paused = computed(() =>
  props.accounts.filter((a) => !a.row.enabled && a.row.profile?.auth === 'oauth'),
)
const candidates = computed(() =>
  props.history.filter((r) => {
    const p = roster.value.get(r.id)?.profile
    return (
      r.identity?.freeSince &&
      !r.purchase?.last &&
      !r.closure &&
      p?.auth === 'oauth' &&
      p.plan?.trim().toLowerCase() === 'free'
    )
  }),
)
const draft = ref(new Map<string, { row: LifeReport; date: string | null; name: string }>())
const common = ref<string | null>(null)
const saving = ref(false),
  review = ref(false)
const results = ref<string[]>([])
const picked = computed(() => [...draft.value.values()])
function choose(row: LifeReport, on: boolean) {
  if (on)
    draft.value.set(row.id, {
      row,
      date: common.value,
      name: roster.value.get(row.id)?.name || row.id.slice(-6),
    })
  else draft.value.delete(row.id)
}
const invalid = computed(
  () =>
    !picked.value.length ||
    picked.value.some(({ row, date }) => {
      const d = date ? ordinal(date) : NaN
      return (
        !Number.isInteger(d) ||
        d < (row.purchase?.start ?? 1) ||
        d > row.today ||
        row.purchase?.charges?.some((c) => c.kind !== 'refund' && c.day > d)
      )
    }),
)
async function submit() {
  if (invalid.value || saving.value || props.pending) return
  saving.value = true
  results.value = []
  try {
    for (const { row, date, name } of picked.value) {
      const fresh = candidates.value.find((r) => r.id === row.id)
      if (!fresh || fresh.version !== row.version || props.pending) {
        results.value.push(name + ' · 名单已变化，已跳过')
        continue
      }
      try {
        const saved = await post<LifeReport>('lifespan', {
          id: row.id,
          offset: row.offset,
          archived: true,
          version: row.version,
          expireFree: ordinal(date!),
        })
        if (saved.id !== row.id || (saved.purchase?.last ?? saved.closure?.last) !== ordinal(date!))
          throw Error()
        updateDelivery(row.id, row.offset)
        emit('updated', saved)
        results.value.push(name + ' · 已确认到期 · ' + snapshot(saved))
      } catch {
        updateDelivery(row.id, row.offset)
        results.value.push(name + ' · 未确认，请重新计算核对状态和日期后再操作')
      }
    }
  } finally {
    draft.value.clear()
    review.value = false
    saving.value = false
    common.value = null
  }
}
function snapshot(r: LifeReport) {
  return r.end
    ? (r.partial || r.truncated || r.archiveError ? '部分留存' : '交付快照') +
        '截至 ' +
        new Date(r.end).toLocaleString('zh-CN')
    : '缺少交付快照'
}
</script>
<template>
  <ZCard v-if="candidates.length || paused.length || results.length || draft.size" title="到期核对">
    <div class="stack" :inert="saving">
      <details v-if="paused.length">
        <summary>停用 {{ paused.length }} 个 · 停用不结算，恢复后按可用状态计入</summary>
        <div v-for="{ row } in paused" :key="row.id">
          {{ row.name }} · {{ row.profile?.plan || '套餐未知' }}
        </div>
      </details>
      <template v-if="!review && candidates.length">
        <div class="line">
          <b>付费转 Free · {{ candidates.length }} 个待核对</b
          ><ZButton
            size="small"
            :disabled="pending"
            @click="
              draft.size === candidates.length
                ? draft.clear()
                : candidates.forEach((r) => choose(r, true))
            "
            >{{ draft.size === candidates.length ? '取消全选' : '全选候选' }}</ZButton
          >
        </div>
        <small
          >只勾选已确认正常到期的账号。暂时异常请保留，套餐恢复后自动退出名单。删除前核对交付截止时间。</small
        >
        <Paged :items="candidates" label="到期候选" v-slot="{ rows }">
          <div class="line" v-for="r in rows" :key="r.id">
            <ZCheckbox
              :disabled="pending"
              :model-value="draft.has(r.id)"
              @update:model-value="(v) => choose(r, v)"
              ><template #label>{{ roster.get(r.id)?.name }}</template></ZCheckbox
            >
            <small
              >{{ r.identity?.plan }} → Free ·
              {{ dateText(localDay(r.identity!.freeSince!, r.offset)) }} 发现 ·
              {{ snapshot(r) }}</small
            >
            <ZButton variant="link" @click="emit('open', r)">核对历史</ZButton>
          </div></Paged
        >
        <ZButton v-if="draft.size" :disabled="pending" @click="review = true"
          >核对 {{ draft.size }} 个账号的最后有效日</ZButton
        >
      </template>
      <template v-if="review">
        <div class="line">
          共同最后有效日（含当天）<ZDatePicker
            aria-label="共同最后有效日"
            value-format="YYYY-MM-DD"
            v-model="common"
          /><ZButton :disabled="!common" @click="picked.forEach((a) => (a.date = common))"
            >应用到已选账号</ZButton
          >
        </div>
        <div class="line" v-for="a in picked" :key="a.row.id">
          <b>{{ a.name }}</b
          ><small
            >末次成功 {{ a.row.last ? dateText(localDay(a.row.last, a.row.offset)) : '未知' }} ·
            {{ a.row.purchase ? '登记净额 ¥' + invested(a.row.purchase).toFixed(2) : '未登记实付' }}
            · {{ snapshot(a.row) }}</small
          >
          <ZDatePicker
            :aria-label="a.name + ' 最后有效日'"
            value-format="YYYY-MM-DD"
            v-model="a.date"
          />
        </div>
        <small v-if="invalid" class="warn"
          >请逐号确认最后有效日，不能早于采购或续费，也不能晚于今天。</small
        >
        <small>本次只结束所选周期，不新增实付或删除 CPR 账号。</small>
        <div class="controls">
          <ZButton @click="review = false">返回选择</ZButton
          ><ZButton type="primary" :loading="saving" :disabled="pending || invalid" @click="submit"
            >确认 {{ draft.size }} 个账号正常到期</ZButton
          >
        </div>
      </template>
      <div aria-live="polite">
        <div v-for="(message, i) in results" :key="i">{{ message }}</div>
      </div>
    </div></ZCard
  >
</template>
