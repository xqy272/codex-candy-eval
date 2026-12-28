<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ZCard, ZButton, ZInput, ZSelect, ZSegmented } from '@codex-proxy/ui'
import { num, type Account } from './metrics'
import { post } from './data'
type Rule = { group: boolean; id: string; site: string; paid: boolean }
type Stats = {
  success: number
  failed: number
  other: number
  tokens: number
  metered: number
  delivered: number
  last: number
}
type Row = { site: string; paid: boolean; stats: Stats }
type Report = {
  end: number
  partial: boolean
  since: number | null
  version: number | null
  rules: Rule[]
  rows: Row[]
  trimmed: boolean
  details: (Row & { id: string; model: string })[]
}
const props = defineProps<{ accounts: Account[] }>()
const hours = ref('24'),
  report = ref<Report>(),
  issue = ref(''),
  busy = ref(false),
  editing = ref(false),
  draft = ref<Rule[]>([])
const mode = ref('分组'),
  target = ref(''),
  kind = ref('公益站'),
  site = ref('')
const groups = computed(() => [...new Set(props.accounts.flatMap((a) => a.row.groups ?? []))])
const names = computed(() => new Map(props.accounts.map((a) => [a.row.id, a.row.name])))
const options = computed(() =>
  mode.value === '分组'
    ? groups.value.map((value) => ({ value, label: value }))
    : props.accounts.map(({ row }) => ({
        value: row.id,
        label: row.name + ' · ' + row.id.slice(-6),
      })),
)
watch(mode, () => (target.value = ''))
function add() {
  if (!target.value || !site.value.trim()) return
  const group = mode.value === '分组'
  draft.value = draft.value.filter((r) => r.id !== target.value || r.group !== group)
  draft.value.push({
    id: target.value,
    group,
    site: site.value.trim(),
    paid: kind.value === '付费 API',
  })
  target.value = ''
  site.value = ''
}
async function load(save = false) {
  if (busy.value) return
  busy.value = true
  issue.value = ''
  let written = false
  try {
    if (save) {
      await post('sites', { version: report.value?.version, rules: draft.value })
      written = true
      editing.value = false
      report.value = undefined
    }
    const data = await post<Report>('sites', { hours: Number(hours.value) })
    if (!Array.isArray(data.rows) || !Array.isArray(data.rules)) throw Error()
    report.value = data
    draft.value = data.rules.map((r) => ({ ...r }))
  } catch {
    issue.value =
      save && !written
        ? '保存结果未确认，请放弃草稿并重新读取核对。'
        : written
          ? '规则已保存，报表读取失败。'
          : '站点报表读取失败，请重试。'
  } finally {
    busy.value = false
  }
}
watch(
  hours,
  () => {
    report.value = undefined
    void load()
  },
  { immediate: true },
)
const stats = computed(() => {
  const rows = report.value?.rows ?? []
  const publicRows = rows.filter((a) => a.site && !a.paid)
  const sum = (list: Row[], k: keyof Stats) => list.reduce((n, r) => n + r.stats[k], 0)
  return {
    success: sum(publicRows, 'success'),
    all: sum(rows, 'success'),
    tokens: sum(publicRows, 'tokens'),
    metered: sum(publicRows, 'metered'),
    delivered: sum(publicRows, 'delivered'),
  }
})
const pct = (n: number, d: number) => (d ? ((100 * n) / d).toFixed(1) + '%' : '无样本')
const rate = (s: Stats) => pct(s.success, s.success + s.failed + s.other)
const stamp = (t: number) => new Date(t).toLocaleString('zh-CN')
const preview = computed(() =>
  props.accounts.map(({ row }) => {
    const direct = draft.value.find((r) => !r.group && r.id === row.id)
    const sites = new Set(
      draft.value
        .filter((r) => r.group && row.groups?.includes(r.id))
        .map((r) => (r.paid ? '付费 · ' : '公益 · ') + r.site),
    )
    return [
      row.name,
      direct
        ? (direct.paid ? '付费 · ' : '公益 · ') + direct.site
        : sites.size > 1
          ? '分组冲突，待分类'
          : ([...sites][0] ?? '未分类'),
    ]
  }),
)
</script>
<template>
  <ZCard title="公益站分担与请求质量"
    ><div class="stack sites">
      <div class="line">
        <ZSegmented
          aria-label="站点时段"
          v-model="hours"
          :disabled="busy || editing"
          :options="[
            { label: '1 小时', value: '1' },
            { label: '24 小时', value: '24' },
            { label: '7 天', value: '168' },
          ]"
        />
        <ZButton
          :disabled="busy"
          @click="
            () => {
              editing = false
              target = site = ''
              load()
            }
          "
          >{{ editing ? '放弃草稿并重读' : '重新读取' }}</ZButton
        >
        <ZButton v-if="report && !editing" @click="editing = true">来源归类</ZButton>
      </div>
      <small v-if="busy">正在核对站点记录…</small
      ><small v-if="issue" class="warn">{{ issue }}</small>
      <template v-if="report">
        <div v-if="editing" class="stack" :inert="busy">
          <b>指定站点 · 仅影响统计</b>
          <small
            >单号优先于分组。分组按请求记录中的路由组匹配，多组冲突或缺少信息时保留未分类。规则从保存时生效，不追溯旧请求。</small
          >
          <div class="controls">
            <ZSegmented
              aria-label="归类依据"
              v-model="mode"
              :options="['分组', '账号'].map((value) => ({ value, label: value }))"
            />
            <ZSelect
              class="field"
              filterable
              aria-label="归类对象"
              placeholder="选择对象"
              v-model="target"
              :options="options"
            />
            <ZSelect
              class="field"
              aria-label="来源类型"
              v-model="kind"
              :options="['公益站', '付费 API'].map((value) => ({ value, label: value }))"
            />
            <ZInput
              v-model="site"
              aria-label="站点名称"
              :maxlength="32"
              placeholder="站点简称，勿填密钥"
            />
            <ZButton :disabled="!target || !site.trim()" @click="add">添加或替换</ZButton>
          </div>
          <div class="line" v-for="(r, i) in draft" :key="i">
            <span
              >{{
                r.group ? '分组 ' + r.id : (names.get(r.id) || '历史账号') + ' · ' + r.id.slice(-6)
              }}
              → {{ r.paid ? '付费 API' : '公益站' }} · {{ r.site }}</span
            ><ZButton size="small" @click="draft.splice(i, 1)">移除规则</ZButton>
          </div>
          <details>
            <summary>按当前分组预览 {{ preview.length }} 个账号</summary>
            <div v-for="(p, i) in preview" :key="i">{{ p.join(' → ') }}</div>
          </details>
          <ZButton
            type="primary"
            :disabled="busy || !!issue || !!target || !!site.trim() || draft.length > 128"
            @click="load(true)"
            >保存 {{ draft.length }} 条规则</ZButton
          >
        </div>
        <small v-if="!report.rules.length"
          >尚未归类。点击“来源归类”指定站点，保存后开始统计。</small
        >
        <small v-if="report.partial || report.trimmed" class="warn"
          >{{ report.partial ? '仅读取部分请求，以下是已读小计。' : ''
          }}{{ report.trimmed ? '明细只列前 300 个组合。' : '' }}</small
        >
        <div class="money-grid">
          <div>
            公益成功请求<strong>{{ num(stats.success) }}</strong>
          </div>
          <div>
            占全部成功请求<strong>{{ pct(stats.success, stats.all) }}</strong>
          </div>
          <div>
            已知公益 Token<strong>{{ stats.metered ? num(stats.tokens) : '—' }}</strong
            ><small>覆盖 {{ stats.metered }} / {{ stats.delivered }} 条交付</small>
          </div>
        </div>
        <details v-for="r in report.rows" :key="String(r.paid) + r.site">
          <summary>
            <span>{{
              r.site ? (r.paid ? '付费 API · ' : '公益站 · ') + r.site : '其他与未分类'
            }}</span>
            · 成功 {{ r.stats.success }} · 失败 {{ r.stats.failed }} · 取消或未完整结束
            {{ r.stats.other }} · {{ rate(r.stats) }}
          </summary>
          <small
            >最近成功 {{ r.stats.last ? stamp(r.stats.last) : '无记录' }} ·
            {{ r.stats.metered ? num(r.stats.tokens) + ' Token' : '无完整用量' }}</small
          >
          <div
            class="line"
            v-for="a in report.details.filter((d) => d.site === r.site && d.paid === r.paid)"
            :key="JSON.stringify([a.id, a.model])"
          >
            <span>{{ names.get(a.id) || '历史账号' }} · {{ a.id.slice(-6) }} · {{ a.model }}</span
            ><span
              >成功 {{ a.stats.success }} · 失败 {{ a.stats.failed }} · {{ rate(a.stats) }} ·
              {{ a.stats.metered ? num(a.stats.tokens) + ' Token' : '—' }}</span
            >
          </div>
        </details>
        <small
          >截至 {{ stamp(report.end) }} · 使用 CPR
          计数记录，排除预热。成功率按已结束请求计算，分担比例含未分类成功请求。用量记录没有 HTTP
          状态码，限流及冷却请在公益站管理核对。</small
        >
      </template>
    </div></ZCard
  >
</template>
<style scoped>
.sites {
  overflow-wrap: anywhere;
  font-variant-numeric: tabular-nums;
}
.field {
  width: 13rem;
  max-width: 100%;
}
.sites details {
  border-top: 1px solid var(--edge);
  padding: 10px 0;
}
.sites summary span {
  font-weight: 600;
}
</style>
