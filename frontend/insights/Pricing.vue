<script setup lang="ts">
import InfoDialog from './InfoDialog.vue'
import { computed, ref, onMounted, watch } from 'vue'
import {
  ZButton,
  ZCard,
  ZCheckbox,
  ZEmpty,
  ZInput,
  ZInputNumber,
  ZSelect,
  ZTag,
} from '@codex-proxy/ui'
import { post } from './data'
import { amount, type Settings, type Config, type Rates } from './economics'
import { type Account, planName } from './metrics'
import Paged from './Paged.vue'
const props = defineProps<{
  accounts: Account[]
  keys: { id: string; name: string }[]
  disabled: boolean
  scoped: boolean
}>()
const emit = defineEmits<{ saved: []; reset: [] }>()
const data = ref<Settings>()
const initial: Config = {
  purchase: { price: 0, days: 30 },
  overrides: {},
  fixed: 0,
  risk: 0,
  sale: 0,
  billed: [],
  manual: [],
}
const draft = ref<Config>(structuredClone(initial))
const backfill = ref(false),
  busy = ref(false),
  message = ref(''),
  failed = ref(false)
const saving = ref(false)
const baseline = ref('')
const dirty = computed(
  () => !!data.value && (backfill.value || baseline.value !== JSON.stringify(draft.value)),
)
watch(
  [draft, backfill],
  () => {
    if (!busy.value) message.value = ''
  },
  { deep: true, flush: 'sync' },
)
const purchaseId = ref('')
const selected = ref(0)
const model = ref('')
const history = computed(() => data.value?.versions.slice().reverse() ?? [])
const version = computed(() => history.value[selected.value])
const currentBook = computed(() =>
  version.value ? data.value?.books[version.value.book] : data.value?.catalog,
)
const models = computed(() => Object.keys(currentBook.value ?? {}).sort())
const names = ['输入', '缓存读取', '输出', '缓存写入']
const members = computed(() =>
  props.accounts.filter(
    (a) =>
      a.row.profile?.auth === 'oauth' &&
      a.row.profile.plan &&
      !['', 'free', 'unknown'].includes(a.row.profile.plan.trim().toLowerCase()),
  ),
)
const label = (id: string) => {
  const a = members.value.find((a) => a.row.id === id)
  return a
    ? a.row.name + ' · ' + planName(a.plan) + ' · ' + id.slice(-6)
    : '已不在订阅池 · ' + id.slice(-6)
}
const available = computed(() =>
  members.value
    .filter((a) => !Object.hasOwn(draft.value.overrides, a.row.id))
    .map((a) => ({ value: a.row.id, label: label(a.row.id) })),
)
const keyNames = computed(() =>
  props.keys.map((k) => ({ value: k.id, label: k.name + ' · ' + k.id.slice(-6) })),
)
const staleKeys = computed(() =>
  draft.value.billed.filter((id) => !props.keys.some((k) => k.id === id)),
)
const currentIds = computed(() => new Set(members.value.map((a) => a.row.id)))
const expiredPrices = computed(() =>
  Object.keys(draft.value.overrides).filter((id) => !currentIds.value.has(id)),
)
const invalid = computed(() => {
  const c = draft.value
  if (props.scoped) return '编辑前请切换到全部账号。'

  if (props.disabled) return '账号读取中或不完整，请等待完成或重新读取账号。'
  if (staleKeys.value.length) return '请先移除已失效的共享 Key。'
  if (
    c.manual.some((m) => !m.model || /\s/.test(m.model)) ||
    new Set(c.manual.map((m) => m.model)).size !== c.manual.length
  )
    return '模型 ID 必须唯一且不能有空格。'
  if ([c.purchase, ...Object.values(c.overrides)].some((p) => !Number.isInteger(p.days)))
    return '分摊天数请填写整数。'
  return ''
})
const clone = <T,>(v: T): T => JSON.parse(JSON.stringify(v))
const stamp = (at: number) => new Date(at).toLocaleString('zh-CN', { hour12: false })
function addAccount() {
  if (!purchaseId.value || !available.value.some((a) => a.value === purchaseId.value)) return
  draft.value.overrides[purchaseId.value] = clone(draft.value.purchase)
  purchaseId.value = ''
}
function manual() {
  draft.value.manual.push({
    model: '',
    standard: [0, 0, 0, 0],
    long: null,
  })
}
async function sync(save = false) {
  if (busy.value || (save && (invalid.value || props.disabled))) return
  saving.value = save
  busy.value = true
  message.value = ''
  failed.value = false
  try {
    const next = await post<Settings>(
      'rates',
      save
        ? {
            config: {
              ...draft.value,
              overrides: Object.fromEntries(
                Object.entries(draft.value.overrides).filter(([id]) => currentIds.value.has(id)),
              ),
            },
            version: data.value?.version,
            backfill: backfill.value,
          }
        : {},
    )
    if (next.blocked) {
      failed.value = true
      message.value = next.blocked
      return
    }
    if (next.full) {
      failed.value = true
      message.value = '价格历史已达到存储上限，本次未写入。请减少分析价格或待旧版本超过 7 天。'
      return
    }
    if (!Array.isArray(next.versions)) throw Error()
    if (save && (!next.version || next.version === data.value?.version || !next.versions.length))
      throw Error()
    data.value = next
    draft.value = clone(next.versions.at(-1)?.config ?? initial)
    baseline.value = JSON.stringify(draft.value)
    selected.value = 0
    model.value = models.value.includes(model.value) ? model.value : (models.value[0] ?? '')
    backfill.value = false
    if (save) {
      message.value = '已保存价格版本 ' + next.version
      emit('saved')
    }
  } catch {
    failed.value = true
    message.value = save
      ? '未确认保存。请重新载入核对版本、账号和 Key，再决定是否修改。'
      : '无法读取价格历史，请重试。'
  } finally {
    busy.value = false
    saving.value = false
  }
}
onMounted(() => sync())
</script>
<template>
  <div class="stack">
    <ZCard
      title="采购与共享"
      description="全实例共享。仅用于分析，保存不会改变 CPR 账单、模型价格或账号状态。"
    >
      <template #actions>
        <div class="controls">
          <InfoDialog title="成本说明">
            <p>
              登记金额优先，其次使用单号价、首次在册默认价。按首次成功日估算一次采购，默认 30
              天。超期不追加，提前结束当天结清，退款按到账日冲减。固定开销未分配部分计入全池。风险准备金仅用于价格模拟。
            </p>
            <p>
              共享 Key 按 API 等价值乘单价计算，其他 Key 仅计成本。自动估算可用 CPR
              美元金额补算补贴。
            </p>
            <p>
              自定义型号仅使用填写的标准和长输入价格。长输入留空时按标准价，其他服务档留空。后续改价从保存时生效。
            </p>
          </InfoDialog>
          <ZButton size="small" @click="sync()" :disabled="busy">重新载入价格</ZButton>
          <ZButton
            v-if="data && !scoped"
            type="primary"
            :disabled="busy || !!invalid"
            :loading="saving"
            @click="sync(true)"
            >保存并冻结价格</ZButton
          >
        </div>
      </template>
      <div class="stack">
        <div v-if="scoped" class="line">
          <small>设置覆盖整个实例。请先清除 Key 范围。</small
          ><ZButton @click="emit('reset')">切换到全部账号</ZButton>
        </div>
        <p v-if="!data">{{ message || '正在读取价格目录…' }}</p>
        <div v-if="data && !scoped" class="stack" :inert="busy">
          <div class="line">
            <div class="controls">
              <ZTag v-if="dirty" type="warning" size="small">有未保存的修改</ZTag>
              <small aria-live="polite" :class="{ warn: failed || !!invalid }">{{
                message ||
                invalid ||
                (data.version === null ? '未保存过价格' : '当前价格版本 ' + data.version)
              }}</small>
            </div>
            <ZCheckbox v-if="data.version === null" v-model="backfill"
              ><template #label>首次按当前设置回算近 7 天</template></ZCheckbox
            >
          </div>
          <small v-if="!data.catalog" class="warn"
            >CPR
            价格目录不可用。仍可保存成本和手填价格，已有的目录价沿用上次快照。缺价用量暂不计价。</small
          >
          <div class="price-grid">
            <div>
              <small>默认采购价 · 元</small
              ><ZInputNumber
                aria-label="单号采购价"
                v-model="draft.purchase.price"
                :min="0"
                :max="1000000"
                :precision="2"
              />
            </div>
            <div>
              <small>固定开销 · 元 / 30 天</small
              ><ZInputNumber
                aria-label="固定开销"
                v-model="draft.fixed"
                :min="0"
                :max="1000000"
                :precision="2"
              />
            </div>
            <div>
              <small>补贴单价 · 元 / $1</small
              ><ZInputNumber
                aria-label="补贴单价"
                v-model="draft.sale"
                :min="0"
                :max="10000"
                :precision="6"
                :step="0.01"
              />
            </div>
          </div>
          <details class="assumptions">
            <summary>
              首购预计期限 · {{ draft.purchase.days }} 天 · 准备金 {{ draft.risk }}%
            </summary>
            <div class="price-grid">
              <div>
                <small>分摊天数</small
                ><ZInputNumber
                  aria-label="分摊天数"
                  v-model="draft.purchase.days"
                  :min="1"
                  :max="3660"
                  :precision="0"
                />
              </div>
              <div>
                <small>模拟采购风险准备金 · %</small
                ><ZInputNumber
                  aria-label="采购风险准备金"
                  v-model="draft.risk"
                  :min="0"
                  :max="100"
                  :precision="2"
                />
              </div>
            </div>
          </details>
          <span>本次保存覆盖 {{ members.length }} 个订阅账号，含停用账号。</span>
          <h3>共享 Key</h3>
          <ZSelect
            multiple
            filterable
            clearable
            collapse-tags
            v-model="draft.billed"
            aria-label="共享 Key"
            placeholder="未选择的 Key 计为自用"
            :options="keyNames"
          />
          <div class="controls" v-if="staleKeys.length">
            <ZTag
              v-for="id in staleKeys"
              :key="id"
              closable
              @close="draft.billed = draft.billed.filter((k) => k !== id)"
              >{{ '已失效 · ' + id.slice(-6) }}</ZTag
            >
          </div>

          <h3>单独定价 · 未登记账号</h3>
          <div class="controls">
            <ZSelect
              class="wide-field"
              filterable
              aria-label="单独定价账号"
              placeholder="按名称或 ID 尾号选择"
              v-model="purchaseId"
              :options="available"
            />
            <ZButton @click="addAccount" :disabled="!purchaseId">添加账号</ZButton>
          </div>
          <small v-if="expiredPrices.length"
            >已离池 {{ expiredPrices.length }} 个 · 旧价保留在历史记录，保存时从新名单排除。</small
          >
          <div
            v-for="(p, id) in draft.overrides"
            :key="id"
            v-show="currentIds.has(String(id))"
            class="price-row"
          >
            <span class="price-name">{{ label(String(id)) }}</span>
            <div class="controls">
              <ZInputNumber
                class="daily"
                :aria-label="'采购价 ' + id"
                unit="元"
                v-model="p.price"
                :min="0"
                :max="1000000"
                :precision="2"
              />
              <ZInputNumber
                class="daily"
                :aria-label="'天数 ' + id"
                unit="天"
                v-model="p.days"
                :min="1"
                :max="3660"
                :precision="0"
              />
              <ZButton size="small" variant="text" @click="delete draft.overrides[id]"
                >移除</ZButton
              >
            </div>
          </div>
        </div>
      </div>
    </ZCard>
    <ZCard
      v-if="data && !scoped"
      title="模型分析价格"
      description="美元 / 百万 Token。默认采用 CPR 同步与内置目录，不读取手工调价和倍率。"
    >
      <div class="stack" :inert="busy">
        <div class="line">
          <small v-if="data.catalog"
            >本次保存将冻结当前目录（{{ Object.keys(data.catalog ?? {}).length }} 个型号）。</small
          >
          <ZButton size="small" @click="manual" :disabled="draft.manual.length >= 100"
            >添加模型价格</ZButton
          >
        </div>
        <div class="stack cycle" v-for="(m, i) in draft.manual" :key="i">
          <div class="line">
            <ZInput
              class="wide-field"
              :aria-label="'实际模型 ID ' + (i + 1)"
              v-model="m.model"
              placeholder="实际模型 ID"
            />
            <ZCheckbox
              :model-value="!!m.long"
              @update:model-value="m.long = $event ? clone(m.standard) : null"
              ><template #label>单列超过 272k 的价格</template></ZCheckbox
            >
            <ZButton size="small" variant="text" @click="draft.manual.splice(i, 1)"
              >移除此价格</ZButton
            >
          </div>
          <div
            v-for="(rates, j) in [m.standard, m.long].filter((v): v is Rates => !!v)"
            :key="j"
            class="price-grid"
          >
            <div v-for="(field, k) in names" :key="field">
              <small>{{ j ? '长输入' : '标准' }} · {{ field }}</small>
              <ZInputNumber
                :aria-label="i + 1 + ' ' + (j ? '长输入' : '标准') + ' ' + field"
                v-model="rates[k]"
                :min="0"
                :max="1000000"
                :precision="4"
                :step="0.1"
              />
            </div>
          </div>
        </div>
        <div class="line" v-if="draft.manual.length">
          <small :class="{ warn: !!invalid || failed }">{{
            invalid || (failed ? '请在上方查看保存失败的原因。' : '同时保存上方采购与共享设置。')
          }}</small>
          <ZButton :disabled="!!invalid || busy" :loading="saving" @click="sync(true)"
            >保存全部设置</ZButton
          >
        </div>
      </div>
    </ZCard>
    <ZCard v-if="data" title="价格历史">
      <div class="stack">
        <ZSelect
          class="wide-field"
          aria-label="历史价格版本"
          v-if="history.length"
          :model-value="selected"
          @update:model-value="selected = $event ?? 0"
          :options="
            history.map((v, i) => ({ value: i, label: stamp(v.at) + (i === 0 ? ' · 当前' : '') }))
          "
        />
        <template v-if="version">
          <small
            >生效 {{ stamp(version.at) }} · 保存 {{ stamp(version.saved) }} ·
            {{ version.members.length }} 个账号 · 默认
            {{ amount(version.config.purchase.price, '¥') }} / {{ version.config.purchase.days }} 天
            · 固定 {{ amount(version.config.fixed, '¥') }} / 30 天 · 风险 {{ version.config.risk }}%
            · 补贴 {{ amount(version.config.sale, '¥', 4) }} / $1</small
          >
          <small
            >共享 Key
            {{
              version.config.billed
                .map((id) => keyNames.find((k) => k.value === id)?.label || id.slice(-6))
                .join('、') || '无'
            }}</small
          >
          <details v-if="Object.keys(version.config.overrides).length">
            <summary>单号定价 · {{ Object.keys(version.config.overrides).length }} 个</summary>
            <Paged
              :items="Object.entries(version.config.overrides)"
              label="历史采购价"
              v-slot="{ rows }"
            >
              <div v-for="[id, p] in rows" :key="id" class="history-rate">
                <span>{{ label(id) }}</span
                ><b>{{ amount(p.price, '¥') }}</b
                ><span>{{ p.days }} 天</span><span>{{ amount(p.price / p.days, '¥') }} / 天</span>
              </div>
            </Paged>
          </details>
        </template>
        <small v-else>尚无已保存的价格版本。下方展示当前目录。</small>
        <ZSelect
          v-if="models.length"
          filterable
          class="wide-field"
          aria-label="查看模型价格"
          v-model="model"
          :options="models.map((value) => ({ value, label: value }))"
        />
        <div v-for="(rates, band) in currentBook?.[model]" :key="band" class="model-rate">
          <ZTag size="small">{{ band }}</ZTag>
          <small v-for="(rate, i) in rates" :key="i"
            >{{ names[i] }} {{ amount(rate, '$', 4) }}</small
          >
        </div>
        <ZEmpty size="small" v-if="!currentBook?.[model]" title="此版本没有该型号价格" />
      </div>
    </ZCard>
  </div>
</template>

<style scoped>
.price-row,
.history-rate,
.model-rate {
  display: grid;
  gap: 10px;
  align-items: center;
  padding: 8px 0;
  max-width: 870px;
  grid-template-columns: minmax(0, 1fr) 390px;
  border-bottom: 1px solid var(--edge);
  font-variant-numeric: tabular-nums;
}
.history-rate {
  grid-template-columns: minmax(0, 1fr) 74px 68px 95px;
  overflow-wrap: anywhere;
}
.model-rate {
  grid-template-columns: repeat(auto-fit, minmax(min(130px, 100%), 1fr));
}
.price-row .price-name {
  min-width: 0;
}
.price-grid {
  max-width: 760px;
}
summary {
  cursor: pointer;
  color: var(--accent);
}
@media (max-width: 740px) {
  .price-row {
    grid-template-columns: 1fr;
  }
  .history-rate {
    grid-template-columns: repeat(3, auto);
  }
  .history-rate span:first-child {
    grid-column: 1/-1;
  }
}
</style>
