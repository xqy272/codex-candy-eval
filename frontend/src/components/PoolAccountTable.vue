<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ZButton, ZEmpty, ZInput, ZSelect } from '@codex-proxy/ui'
import { dateTime, percent, planLabel, statusLabel, weeklyRemaining, type PoolAccount } from '../pool'

const props = defineProps<{ accounts: PoolAccount[]; members: string[] }>()
const emit = defineEmits<{ inspect: [string] }>()
const search = ref('')
const filter = ref('all')
const sort = ref('attention')
const page = ref(1)
const pageSize = 10
const filters = [{ value: 'all', label: '全部状态' }, { value: 'attention', label: '待处理' }, { value: 'ready', label: '有周余量' }, { value: 'active', label: '轮转在组' }, { value: 'disabled', label: '已停用' }]
const sorts = [{ value: 'attention', label: '待处理优先' }, { value: 'reset', label: '按重置时间' }, { value: 'remaining', label: '周余量从高到低' }, { value: 'name', label: '按账号名称' }]
const priority = { resetPending: 0, weekLimited: 1, shortLimited: 2, limited: 3, readFailed: 4, stale: 5, unknown: 6, ready: 7, disabled: 8 }
const members = computed(() => new Set(props.members))
const resetAt = (account: PoolAccount) => account.quota.weekly?.resetAtMs ?? Number.MAX_SAFE_INTEGER
const rows = computed(() => {
  const term = search.value.trim().toLocaleLowerCase()
  return props.accounts.filter(account => {
    const status = account.quota.status
    const matches = filter.value === 'all'
      || (filter.value === 'attention' && status !== 'ready' && account.enabled)
      || (filter.value === 'active' && members.value.has(account.id))
      || status === filter.value
    return matches && [account.name, account.email, account.id].some(text => text?.toLocaleLowerCase().includes(term))
  }).sort((a, b) => {
    if (sort.value === 'remaining') return (weeklyRemaining(b) ?? -1) - (weeklyRemaining(a) ?? -1) || resetAt(a) - resetAt(b)
    if (sort.value === 'reset') return resetAt(a) - resetAt(b)
    if (sort.value === 'attention') return priority[a.quota.status] - priority[b.quota.status] || resetAt(a) - resetAt(b)
    return a.name.localeCompare(b.name, 'zh-CN')
  })
})
const pageCount = computed(() => Math.max(1, Math.ceil(rows.value.length / pageSize)))
const visible = computed(() => rows.value.slice((page.value - 1) * pageSize, page.value * pageSize))
watch([search, filter, sort], () => { page.value = 1 })
watch(pageCount, count => { if (page.value > count) page.value = count })
</script>

<template>
  <section class="pool-panel pool-account-panel" aria-labelledby="pool-account-title">
    <header class="pool-panel-heading">
      <h2 id="pool-account-title">账号明细 <span class="pool-count">{{ accounts.length }}</span></h2>
    </header>
    <div class="pool-account-filters">
      <ZInput v-model="search" type="search" clearable aria-label="搜索池内账号" placeholder="搜索账号名称、邮箱或 ID" />
      <ZSelect v-model="filter" :options="filters" aria-label="筛选账号状态" />
      <ZSelect v-model="sort" :options="sorts" aria-label="账号排序" />
    </div>
    <div v-if="rows.length" class="pool-account-table" role="table" aria-label="账号额度">
      <div class="pool-table-head pool-table-grid" role="row">
        <span role="columnheader">账号</span><span role="columnheader">周余量</span><span role="columnheader">预计周重置</span><span role="columnheader">额度状态</span>
      </div>
      <div v-for="account in visible" :key="account.id" class="pool-table-grid pool-table-row" role="row">
        <div class="pool-account-name" role="cell">
          <button type="button" class="pool-text-button" :aria-label="`查看 ${account.name}`" @click="emit('inspect', account.id)">{{ account.name }}</button>
          <small>{{ planLabel(account.history.plan) }}<template v-if="members.has(account.id)"> · 轮转在组</template></small>
        </div>
        <div class="pool-remaining-cell" role="cell">
          <span class="pool-mobile-label">周余量</span>
          <strong>{{ percent(weeklyRemaining(account)) }}</strong>
          <span class="pool-meter" aria-hidden="true"><span v-if="weeklyRemaining(account) != null" :style="{ width: `${weeklyRemaining(account)}%` }" /></span>
        </div>
        <div class="pool-table-reset" role="cell"><span class="pool-mobile-label">预计周重置</span>{{ dateTime(account.quota.weekly?.resetAtMs) }}</div>
        <div class="pool-table-status" role="cell"><span class="pool-status" :data-status="account.quota.status">{{ statusLabel[account.quota.status] }}</span></div>
      </div>
    </div>
    <ZEmpty v-else :description="accounts.length ? '没有符合条件的账号' : '这个范围内没有 OpenAI 账号'" />
    <footer v-if="rows.length" class="pool-table-footer">
      <small>{{ (page - 1) * pageSize + 1 }}–{{ Math.min(page * pageSize, rows.length) }} / {{ rows.length }} 个账号</small>
      <div v-if="pageCount > 1" class="pool-inline-actions" aria-label="账号分页">
        <ZButton size="small" :disabled="page === 1" @click="page--">上一页</ZButton>
        <ZButton size="small" :disabled="page === pageCount" @click="page++">下一页</ZButton>
      </div>
    </footer>
  </section>
</template>
