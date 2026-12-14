<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ZButton, ZCheckbox, ZFormItem, ZSelect } from '@codex-proxy/ui'
import { poolApi, type PoolDirectoryEntry, type Rotation, type RotationSettings } from '../pool'
import HostDialog from './HostDialog.vue'

const props = defineProps<{ rotation: Rotation; fromKey: boolean; scopeAccounts: PoolDirectoryEntry[]; directory: PoolDirectoryEntry[] }>()
const open = defineModel<boolean>({ required: true })
const emit = defineEmits<{ saved: [Rotation] }>()
const saving = ref(false)
const error = ref('')
const draft = ref<RotationSettings>({ enabled: false, sourceAccountIds: null, strategy: 'resetFirst', activeCount: 2, minimumRemaining: 5 })
const revision = ref(0)
const sourceLimit = 100
const sources = [{ value: 'all', label: '全部 OpenAI 账号' }, { value: 'selected', label: '指定账号' }]
const sourceMode = computed({
  get: () => draft.value.sourceAccountIds == null ? 'all' : 'selected',
  set: value => { draft.value.sourceAccountIds = value === 'all' ? null : props.fromKey ? scopedIds() : [] },
})
const names = computed(() => {
  const rows = props.directory.map(account => ({ value: account.id, label: account.name, description: account.enabled ? account.id : `已停用 · ${account.id}` }))
  const known = new Set(rows.map(option => option.value))
  for (const id of draft.value.sourceAccountIds ?? []) {
    if (!known.has(id)) rows.push({ value: id, label: id, description: '账号已删除' })
  }
  return rows
})
const strategies = [{ value: 'resetFirst', label: '即将重置优先' }, { value: 'mostRemaining', label: '周余量比例高的优先' }]
const valid = computed(() => Number.isInteger(draft.value.activeCount) && draft.value.activeCount >= 1 && draft.value.activeCount <= 100
  && Number.isInteger(draft.value.minimumRemaining) && draft.value.minimumRemaining >= 0 && draft.value.minimumRemaining <= 99
  && (draft.value.sourceAccountIds == null || (draft.value.sourceAccountIds.length > 0 && draft.value.sourceAccountIds.length <= sourceLimit)))

function scopedIds() {
  if (props.scopeAccounts.length > sourceLimit) return []
  return props.scopeAccounts.map(account => account.id)
}

watch(open, visible => {
  if (!visible) return
  revision.value = props.rotation.record.revision
  draft.value = { ...(props.rotation.record.settings ?? { enabled: false, sourceAccountIds: props.fromKey ? scopedIds() : null, strategy: 'resetFirst', activeCount: 2, minimumRemaining: 5 }) }
  error.value = ''
})

async function save() {
  if (!valid.value || saving.value) return
  saving.value = true
  error.value = ''
  try {
    const result = await poolApi.saveRotation({ ...draft.value }, revision.value)
    emit('saved', result)
    open.value = false
  } catch (reason) {
    error.value = reason instanceof Error ? reason.message : '保存轮转失败'
  } finally { saving.value = false }
}
</script>

<template>
  <HostDialog v-model="open" title="轮转设置" width="36rem" :draggable="false" :before-close="() => !saving">
    <template #header="{ titleId }"><h2 :id="titleId">轮转设置</h2></template>
    <form id="pool-rotation-settings" class="pool-dialog-form" @submit.prevent="save">
      <div class="pool-setting-intro">
        <ZCheckbox v-model="draft.enabled" :disabled="saving" label="自动同步轮转分组" />
        <p class="muted">CPR 会按专用分组的当前成员处理已绑定 Key 的请求。把需要轮转的业务 Key 绑定到该组后生效。</p>
      </div>
      <ZFormItem label="来源账号池">
        <ZSelect v-model="sourceMode" :options="sources" aria-label="来源账号池" :disabled="saving" />
      </ZFormItem>
      <ZFormItem v-if="draft.sourceAccountIds != null" label="来源账号">
        <ZSelect v-model="draft.sourceAccountIds" :options="names" :multiple="true" filterable collapse-tags :max-collapse-tags="2"
          :multiple-limit="sourceLimit" aria-label="选择来源账号" placeholder="搜索并选择账号" :disabled="saving" />
      </ZFormItem>
      <ZFormItem label="备用补位顺序">
        <ZSelect v-model="draft.strategy" :options="strategies" aria-label="备用补位顺序" :disabled="saving" />
      </ZFormItem>
      <div class="pool-form-grid">
        <label>主力账号数<input v-model.number="draft.activeCount" class="pool-input" type="number" min="1" max="100" required :disabled="saving"></label>
        <label>最低周余量（%）<input v-model.number="draft.minimumRemaining" class="pool-input" type="number" min="0" max="99" required :disabled="saving"></label>
      </div>
      <p class="muted">优先保留仍有充足余量的主力。低于阈值或短窗口受限时，从有新鲜观测的备用账号补位。可用候选不足时由 CPR 继续裁决现有成员。</p>
      <p v-if="draft.enabled" class="muted">组内换位会影响后续请求的账号范围，依赖原账号的续接可能需要由客户端恢复。</p>
      <p v-if="error" class="feedback error" role="alert">{{ error }}</p>
    </form>
    <template #footer>
      <ZButton :disabled="saving" @click="open = false">取消</ZButton>
      <ZButton type="primary" native-type="submit" form="pool-rotation-settings" :loading="saving" :disabled="!valid || saving">保存设置</ZButton>
    </template>
  </HostDialog>
</template>
