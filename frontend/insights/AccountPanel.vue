<script setup lang="ts">
import { ZButton, ZSegmented, ZTag } from '@codex-proxy/ui'
import { computed, ref, watch } from 'vue'
import { num, planName, time, windows, label, type Account } from './metrics'
import type { Limit } from './limits'
import { amount } from './economics'
import type { Profile } from './portfolio'
import type { Result } from './refresh'
import { readDelivery } from './reports'
import Lifespan from './Lifespan.vue'
import type { LifeReport } from './lifespan'
const props = defineProps<{
  a: Account
  profile?: Profile
  estimate?: Limit
  reason: string
  receipt?: Result
  multi: boolean
  disabled: boolean
  scoped: boolean
  source: string
  rate: string
  stamp: (v: number | null) => string
}>()
const emit = defineEmits<{ query: []; busy: [boolean]; open: [] }>()
const tab = ref('概况'),
  saving = ref(false),
  loading = ref(false),
  failed = ref(false)
const canRegister = computed(
  () =>
    !props.scoped &&
    props.a.row.profile?.auth === 'oauth' &&
    !['', 'free', 'unknown'].includes(props.a.row.profile.plan?.trim().toLowerCase() || ''),
)
const sections = computed(() =>
  ['概况', ...(canRegister.value ? ['采购与交付'] : []), '技术信息'].map((value) => ({
    label: value,
    value,
    disabled: saving.value,
  })),
)
const entry = ref<LifeReport>()
const offset = -new Date().getTimezoneOffset()
async function delivery() {
  const id = props.a.row.id
  failed.value = false
  loading.value = true
  try {
    entry.value = (await readDelivery([id], offset))[0]
  } catch {
    failed.value = true
  } finally {
    loading.value = false
  }
}
watch(tab, (v) => {
  if (v === '采购与交付' && !entry.value && !loading.value) void delivery()
})
function lock(v: boolean) {
  saving.value = v
  emit('busy', v)
}
</script>
<template>
  <article class="account-detail stack">
    <div class="line">
      <div class="controls">
        <ZTag>{{ a.classified ? planName(a.plan) : a.planReason }}</ZTag>
        <b :class="{ warn: a.state !== '有余量' }">{{ reason }}</b>
      </div>
      <ZButton v-if="multi" variant="link" size="small" @click="emit('open')">查看详情</ZButton>
    </div>
    <h3>{{ profile?.name || a.row.id }}</h3>
    <p v-if="a.row.retained" class="warn">读取失败 · 旧值</p>
    <div v-if="receipt" class="receipt">
      <b>{{ stamp(receipt.at) }} · {{ receipt.outcome }}</b>
      <span>{{ receipt.reason }}</span>
      <small>当时快照 {{ stamp(receipt.before) }} → {{ stamp(receipt.observed) }}</small>
    </div>
    <ZSegmented v-if="!multi" v-model="tab" aria-label="账号详情" :options="sections" />
    <div v-show="tab === '概况'" class="stack">
      <div class="quota-card stack">
        <div class="line" v-if="estimate">
          <b>预计可用 {{ amount(estimate.available) }}</b
          ><small>{{ estimate.reason }}</small>
        </div>
        <div v-for="k in windows" :key="k">
          <div class="line">
            <b>{{ label[k] }}</b
            ><strong>{{
              a[k].previous !== null
                ? '上次剩余 ' + num(a[k].previous!) + '%'
                : a[k].reason || (a[k].reference ? '约 ' : '') + num(a[k].left!) + '% 剩余'
            }}</strong>
          </div>
          <span class="track"><i :style="{ width: (a[k].left ?? 0) + '%' }" /></span>
          <div class="line">
            <small>{{ '观测 ' + time(a.row.quota?.observed) }}</small
            ><small>{{ a[k].reset ? time(a[k].reset) + ' 重置' : '重置时间未知' }}</small>
          </div>
          <small v-if="estimate && a[k].applies !== false">
            {{ estimate[k].missing ? '部分计价' : '已计价' }} {{ amount(estimate[k].used) }} ·
            满窗估值 {{ amount(estimate[k].full) }} · {{ estimate[k].source }}
          </small>
          <small v-if="a[k].reference">
            {{ a[k].basis
            }}{{ a[k].basis === '近期观测' ? ' · 近 30 分钟内，部分用量尚未扣减' : '' }} ·
            上次实测剩余 {{ num(a[k].observedLeft!) }}%
            {{ a[k].basis === '预计重置' ? ' · 新窗按 100% 起算' : '' }}
            <template v-if="a[k].deduction">
              · 按{{ a[k].deduction!.source }}扣减 {{ num(a[k].deduction!.points) }} 个百分点
              <template v-if="a[k].deduction!.error != null">
                · 本账号近 7 天组合平均绝对误差 {{ num(a[k].deduction!.error!) }} 个百分点
              </template>
            </template>
            <template v-else> · 未见新请求</template>
          </small>
          <small v-else-if="a[k].previous !== null" class="warn"
            >{{ a[k].reason }}，旧读数仅供回看。</small
          >
        </div>
      </div>
      <p v-if="a.recovery" class="warn">预计 {{ time(a.recovery) }} 恢复供给</p>
      <template v-if="!multi">
        <div v-if="profile && source" class="profile-usage">
          <div>
            近 24h 请求<b>{{ profile.requests ?? '未知' }}</b>
          </div>
          <div>
            最近请求<b>{{ time(profile.last) }}</b>
          </div>
          <div>
            近 7 天周增量<b>{{ profile.seven == null ? '—' : num(profile.seven) + ' 个百分点' }}</b>
          </div>
          <div>
            周利用率 · {{ profile.cycles }} 个周期<b>{{
              profile.utilization != null ? '≥ ' + num(profile.utilization) + '%' : '—'
            }}</b>
          </div>
        </div>
        <div v-if="profile && source" class="profile-usage">
          <div>
            请求成功率<b>{{ profile.success == null ? '—' : num(profile.success) + '%' }}</b>
          </div>
          <div>
            缓存命中率<b>{{ profile.hit == null ? '—' : num(profile.hit) + '%' }}</b>
          </div>
        </div>
        <p v-if="source">请求来源 · {{ source }}</p>
        <p v-if="rate">{{ rate }}，仅按观测区间外推。</p>
        <ZButton v-if="a.row.enabled" :disabled="disabled" @click="emit('query')"
          >查询此号额度</ZButton
        >
      </template>
    </div>
    <div v-if="tab === '技术信息'" class="stack">
      <dl class="metadata">
        <div>
          <dt>账号 ID</dt>
          <dd>{{ a.row.id }}</dd>
        </div>
        <div>
          <dt>分组</dt>
          <dd>{{ a.row.groups?.join('、') || '无' }}</dd>
        </div>
        <div>
          <dt>认证状态</dt>
          <dd>{{ a.row.profile?.state || '未知' }}</dd>
        </div>
        <div>
          <dt>宿主套餐</dt>
          <dd>{{ a.row.profile?.plan ? planName(a.row.profile.plan) : '未知' }}</dd>
        </div>
        <div>
          <dt>额度历史</dt>
          <dd>
            {{
              a.at
                ? planName(a.recorded) + ' · ' + time(a.at) + (a.current ? '' : ' · 历史记录')
                : '无套餐历史'
            }}
          </dd>
        </div>
        <div>
          <dt>CPR 快照</dt>
          <dd>{{ time(a.row.quota?.observed) }} {{ a.short.age }}</dd>
        </div>
      </dl>
      <div v-for="k in windows" :key="k" class="quota-card">
        <b>{{ label[k] }}</b>
        <small v-for="(w, i) in a[k].raw" :key="i"
          >{{ w.key }} · {{ w.window_seconds }} 秒 · 已用 {{ w.used_percent ?? '未知' }}%
          {{ w.limit_reached ? '受限' : '' }} · {{ time(w.reset_at_ms) }}</small
        >
        <small v-if="a[k].history"
          >历史缺口 {{ a[k].history?.gaps }} · 回退 {{ a[k].history?.rollbacks }} · 24h 增量
          {{
            a[k].history?.increases.length
              ? num(a[k].history!.increases.reduce((sum, v) => sum + v[1], 0)) + ' 个百分点'
              : '未知'
          }}
          {{ a[k].history?.readIncomplete ? '· 读取不完整' : '' }}
          <template v-if="a[k].history?.mergedResets">
            · 合并重置偏移 {{ a[k].history?.mergedResets }} 次</template
          >
          <template v-if="a[k].history?.omittedIncreases">
            · 省略较早小时分组 {{ a[k].history?.omittedIncreases }} 段</template
          >
          <template v-if="a[k].history?.omittedEnds">
            · 省略较早周期 {{ a[k].history?.omittedEnds }} 个</template
          ></small
        >
      </div>
    </div>
    <div v-show="tab === '采购与交付'">
      <p v-if="loading">正在读取交付记录…</p>
      <ZButton v-else-if="failed" @click="delivery">读取失败，重试</ZButton>
      <Lifespan v-else-if="entry" :initial="entry" @updated="entry = $event" @busy="lock" />
    </div>
  </article>
</template>
<style scoped>
.metadata {
  margin: 0;
}
.metadata > div {
  display: grid;
  grid-template-columns: 6em 1fr;
  gap: 8px;
  border-bottom: 1px solid var(--edge);
  padding: 8px 0;
}
.metadata dt {
  color: var(--muted);
}
.metadata dd {
  margin: 0;
  min-width: 0;
  user-select: all;
}

.account-detail {
  gap: 14px;
}
.account-detail h3 {
  font-size: 18px;
  line-height: 1.35;
}
.quota-card,
.receipt {
  background: var(--tint);
  padding: 16px;
  border-radius: 12px;
}
.quota-card .track {
  margin: 8px 0;
  height: 7px;
}
.track i {
  background: var(--teal);
  height: 100%;
}
.profile-usage {
  color: var(--muted);
  font-size: 13px;
}
.profile-usage b {
  color: var(--fg);
  font-size: 16px;
  margin-top: 4px;
}
</style>
