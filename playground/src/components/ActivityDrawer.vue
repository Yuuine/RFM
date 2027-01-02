<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import Icon from './Icon.vue'
import type { Activity, Job, LogModule } from '../model/activity'
import {
  filterLogs,
  formatEta,
  formatLogRows,
  formatSpeed,
  LOG_MODULE_OPTIONS,
} from '../model/activity'
import { formatSize } from '../model/files'

const props = defineProps<{
  activity: Activity
  panel: 'jobs' | 'logs' | null
  server?: string
}>()

const emit = defineEmits<{
  (event: 'change', panel: 'jobs' | 'logs'): void
  (event: 'close'): void
  (event: 'locate', server: string, path: string): void
  (event: 'notify', text: string): void
}>()

const moduleFilter = ref<'all' | LogModule>('all')
const onlyErrors = ref(false)
const copyOpen = ref(false)
const filterOpen = ref(false)
const previewRef = ref<HTMLTextAreaElement | null>(null)
const bodyRef = ref<HTMLElement | null>(null)
const filterButtonRef = ref<HTMLButtonElement | null>(null)
const filterMenuRef = ref<HTMLElement | null>(null)
const filterPos = ref({ left: 8, top: 8, width: 152 })

const FILTER_MENU_WIDTH = 152
const FILTER_MENU_HEIGHT = 22 + LOG_MODULE_OPTIONS.length * 30 + 12

const visibleJobs = computed(() =>
  props.server
    ? props.activity.jobs.filter((job) => job.server === props.server)
    : props.activity.jobs
)
const hasFinished = computed(() =>
  visibleJobs.value.some((job) => job.status === 'done' || job.status === 'failed')
)
const visibleLogs = computed(() =>
  filterLogs(props.activity.logs, moduleFilter.value, onlyErrors.value)
)
const copyText = computed(() => formatLogRows(visibleLogs.value).join('\n'))
const moduleLabel = computed(
  () => LOG_MODULE_OPTIONS.find((option) => option.value === moduleFilter.value)?.label ?? '全部'
)
const filterButtonLabel = computed(() =>
  moduleFilter.value === 'all' ? '筛选日志' : moduleLabel.value
)
const filterButtonAria = computed(() => `筛选日志：${moduleLabel.value}`)

watch(
  () => props.panel,
  () => {
    copyOpen.value = false
    closeFilterMenu(false)
  }
)

watch(
  [
    () => props.panel,
    () => props.activity.logs.length,
    moduleFilter,
    onlyErrors,
  ],
  async () => {
    if (props.panel !== 'logs') return
    await nextTick()
    const el = bodyRef.value
    if (el) el.scrollTop = el.scrollHeight
  },
  { immediate: true, flush: 'post' }
)

function selectPanel(panel: 'jobs' | 'logs'): void {
  if (props.panel === panel) return
  emit('change', panel)
}

function percent(job: Job): number {
  return Math.max(0, Math.min(100, Math.floor(job.progress)))
}

function isWaitingReconnect(job: Job): boolean {
  return !props.activity.online(job.server) && (job.status === 'running' || job.status === 'waiting')
}

function statusKey(job: Job): string {
  return isWaitingReconnect(job) ? 'waiting-reconnect' : job.status
}

function statusLabel(job: Job): string {
  if (isWaitingReconnect(job)) return '等待重连'
  switch (job.status) {
    case 'running':
      return job.dir === 'down' ? '下载中' : '上传中'
    case 'paused':
      return '已暂停'
    case 'waiting':
      return '排队等待'
    case 'done':
      return '已完成'
    case 'failed':
      return job.error ? `失败：${job.error}` : '失败'
  }
}

function canToggle(job: Job): boolean {
  return job.status === 'running' || job.status === 'paused'
}

function isRunningOnline(job: Job): boolean {
  return job.status === 'running' && props.activity.online(job.server)
}

function speedText(job: Job): string {
  return isRunningOnline(job) ? formatSpeed(job.speed) : '—'
}

function etaText(job: Job): string {
  return isRunningOnline(job) ? formatEta(job.eta) : '—'
}

function toggleJob(job: Job): void {
  props.activity.toggle(job.id)
}

function cancelJob(job: Job): void {
  props.activity.cancel(job.id)
}

function retryJob(job: Job): void {
  props.activity.retry(job.id)
}

function openLocation(job: Job): void {
  emit('locate', job.server, job.path)
}

function clearFinished(): void {
  const count = visibleJobs.value.filter(
    (job) => job.status === 'done' || job.status === 'failed'
  ).length
  if (count === 0) return
  props.activity.clearFinished(props.server || undefined)
  emit('notify', `已清除 ${count} 个已结束任务`)
}

function openCopyPreview(): void {
  if (visibleLogs.value.length === 0) return
  closeFilterMenu(false)
  copyOpen.value = true
  emit('notify', `已生成 ${visibleLogs.value.length} 条日志文本，请手动选择复制`)
  nextTick(() => previewRef.value?.focus())
}

function positionFilterMenu(): void {
  if (typeof window === 'undefined') return
  const trigger = filterButtonRef.value
  if (!trigger) return
  const rect = trigger.getBoundingClientRect()
  const viewportWidth = window.innerWidth || 1024
  const viewportHeight = window.innerHeight || 768
  const margin = 8
  const gap = 4
  const width = Math.min(FILTER_MENU_WIDTH, Math.max(120, viewportWidth - margin * 2))
  let left = rect.left
  if (left + width > viewportWidth - margin) left = rect.right - width
  left = Math.min(Math.max(margin, left), Math.max(margin, viewportWidth - width - margin))
  const measured = filterMenuRef.value?.offsetHeight || FILTER_MENU_HEIGHT
  const height = Math.min(measured, viewportHeight - margin * 2)
  const above = rect.top - gap - margin
  const below = viewportHeight - rect.bottom - gap - margin
  let top: number
  if (above >= height || above >= below) {
    top = rect.top - gap - height
  } else {
    top = rect.bottom + gap
  }
  top = Math.min(Math.max(margin, top), Math.max(margin, viewportHeight - height - margin))
  filterPos.value = {
    left: Math.round(left),
    top: Math.round(top),
    width: Math.round(width),
  }
}

function onFilterPointerDown(event: PointerEvent): void {
  if (!filterOpen.value) return
  const target = event.target
  if (!(target instanceof Element)) {
    closeFilterMenu(false)
    return
  }
  if (target.closest('.log-filter-menu') || target.closest('.log-filter-btn')) return
  closeFilterMenu(false)
}

function onFilterWindowKeydown(event: KeyboardEvent): void {
  if (!filterOpen.value || event.key !== 'Escape') return
  event.preventDefault()
  event.stopPropagation()
  closeFilterMenu(true)
}

function onFilterWindowResize(): void {
  closeFilterMenu(false)
}

function addFilterListeners(): void {
  if (typeof document === 'undefined' || typeof window === 'undefined') return
  document.addEventListener('pointerdown', onFilterPointerDown, true)
  window.addEventListener('keydown', onFilterWindowKeydown, true)
  window.addEventListener('resize', onFilterWindowResize)
}

function removeFilterListeners(): void {
  if (typeof document === 'undefined' || typeof window === 'undefined') return
  document.removeEventListener('pointerdown', onFilterPointerDown, true)
  window.removeEventListener('keydown', onFilterWindowKeydown, true)
  window.removeEventListener('resize', onFilterWindowResize)
}

function focusFilterOption(which: 'selected' | 'first' | 'last' = 'selected'): void {
  nextTick(() => {
    const root = filterMenuRef.value
    if (!root) return
    const options = Array.from(
      root.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]')
    )
    if (options.length === 0) return
    const selected = options.find((option) => option.getAttribute('aria-checked') === 'true')
    const target =
      which === 'first'
        ? options[0]
        : which === 'last'
          ? options[options.length - 1]
          : (selected ?? options[0])
    target?.focus({ preventScroll: true })
  })
}

function openFilterMenu(): void {
  if (filterOpen.value) return
  positionFilterMenu()
  filterOpen.value = true
  addFilterListeners()
  focusFilterOption('selected')
  nextTick(() => {
    if (filterOpen.value) positionFilterMenu()
  })
}

function closeFilterMenu(restoreFocus: boolean): void {
  if (!filterOpen.value) return
  filterOpen.value = false
  removeFilterListeners()
  if (restoreFocus) {
    nextTick(() => filterButtonRef.value?.focus({ preventScroll: true }))
  }
}

function toggleFilterMenu(): void {
  if (filterOpen.value) {
    closeFilterMenu(true)
    return
  }
  openFilterMenu()
}

function onFilterButtonKeydown(event: KeyboardEvent): void {
  if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
  event.preventDefault()
  if (!filterOpen.value) openFilterMenu()
  else focusFilterOption(event.key === 'ArrowUp' ? 'last' : 'selected')
}

function chooseModule(value: 'all' | LogModule): void {
  moduleFilter.value = value
  closeFilterMenu(true)
}

function onFilterMenuKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    closeFilterMenu(true)
    return
  }
  if (event.key === 'Tab') {
    closeFilterMenu(false)
    return
  }
  if (
    event.key !== 'ArrowDown' &&
    event.key !== 'ArrowUp' &&
    event.key !== 'Home' &&
    event.key !== 'End'
  ) {
    return
  }
  const root = filterMenuRef.value
  if (!root) return
  const options = Array.from(root.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]'))
  if (options.length === 0) return
  event.preventDefault()
  const active = document.activeElement
  let index = options.findIndex((option) => option === active)
  if (event.key === 'Home') index = 0
  else if (event.key === 'End') index = options.length - 1
  else if (event.key === 'ArrowDown') index = index < 0 ? 0 : (index + 1) % options.length
  else index = index < 0 ? options.length - 1 : (index - 1 + options.length) % options.length
  options[index]?.focus()
}

onBeforeUnmount(() => {
  removeFilterListeners()
})
</script>

<template>
  <section
    v-if="props.panel === 'jobs' || props.panel === 'logs'"
    class="drawer"
    aria-label="传输与日志"
    @wheel.stop
  >
    <header class="head">
      <div class="segmented" role="tablist" aria-label="抽屉页面">
        <button
          type="button"
          role="tab"
          class="seg-btn"
          :class="{ active: props.panel === 'jobs' }"
          :aria-selected="props.panel === 'jobs'"
          @click="selectPanel('jobs')"
        >
          <Icon name="swap" :size="14" />
          <span>传输</span>
        </button>
        <button
          type="button"
          role="tab"
          class="seg-btn"
          :class="{ active: props.panel === 'logs' }"
          :aria-selected="props.panel === 'logs'"
          @click="selectPanel('logs')"
        >
          <Icon name="log" :size="14" />
          <span>日志</span>
        </button>
      </div>
      <div class="head-actions">
        <template v-if="props.panel === 'jobs'">
          <button
            type="button"
            class="action-btn"
            :disabled="!hasFinished"
            title="全部清除已结束任务"
            @click="clearFinished"
          >
            全部清除
          </button>
        </template>
        <template v-else>
          <button
            ref="filterButtonRef"
            type="button"
            class="action-btn filter-btn log-filter-btn"
            :class="{ active: moduleFilter !== 'all', open: filterOpen }"
            :aria-label="filterButtonAria"
            aria-haspopup="menu"
            :aria-expanded="filterOpen"
            title="筛选日志"
            @click="toggleFilterMenu"
            @keydown="onFilterButtonKeydown"
          >
            <svg
              class="funnel-icon"
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.75"
              stroke-linecap="round"
              stroke-linejoin="round"
              aria-hidden="true"
            >
              <path d="M3 5h18l-7 8v6l-4-2v-4Z" />
            </svg>
            <span>{{ filterButtonLabel }}</span>
            <Icon class="filter-chevron" name="chev" :size="12" />
          </button>
          <button
            type="button"
            class="action-btn"
            :class="{ active: onlyErrors }"
            :aria-pressed="onlyErrors"
            @click="onlyErrors = !onlyErrors"
          >
            仅错误/警告
          </button>
          <button
            type="button"
            class="icon-btn"
            :disabled="visibleLogs.length === 0"
            title="复制可见日志"
            aria-label="复制可见日志"
            @click="openCopyPreview"
          >
            <Icon name="copy" :size="15" />
          </button>
        </template>
        <button
          type="button"
          class="icon-btn"
          title="关闭面板"
          aria-label="关闭面板"
          @click="emit('close')"
        >
          <Icon name="close" :size="16" />
        </button>
      </div>
    </header>

    <div ref="bodyRef" class="body">
      <template v-if="props.panel === 'jobs'">
        <div v-if="visibleJobs.length === 0" class="empty">
          <Icon name="swap" :size="26" />
          <span>暂无传输任务</span>
        </div>
        <div v-else class="transfer">
          <div class="job-head" role="row">
            <span class="col-name">名称</span>
            <span class="col-target col-target-cell">目标</span>
            <span class="col-progress">进度</span>
            <span class="col-speed">速度</span>
            <span class="col-eta">剩余时间</span>
            <span class="col-status">状态</span>
            <span class="col-actions">操作</span>
          </div>
          <div
            v-for="job in visibleJobs"
            :key="job.id"
            class="job"
            :class="statusKey(job)"
          >
            <div class="col-name name-cell">
              <span class="dir-icon">
                <Icon :name="job.dir === 'down' ? 'download' : 'upload'" :size="17" />
              </span>
              <div class="job-main">
                <div class="job-name" :title="job.name">{{ job.name }}</div>
                <div class="job-sub">{{ formatSize(job.size) }} · {{ job.server }}</div>
              </div>
            </div>
            <div class="col-target col-target-cell" :title="job.path">{{ job.path }}</div>
            <div class="col-progress progress-cell">
              <template v-if="job.status === 'waiting'">
                <span class="muted">—</span>
              </template>
              <template v-else>
                <div
                  class="meter"
                  role="progressbar"
                  aria-valuemin="0"
                  aria-valuemax="100"
                  :aria-valuenow="percent(job)"
                >
                  <i
                    :class="['meter-fill', statusKey(job)]"
                    :style="{ width: percent(job) + '%' }"
                  />
                </div>
                <span class="pct">{{ percent(job) }}%</span>
              </template>
            </div>
            <div class="col-speed speed-cell" :class="{ muted: !isRunningOnline(job) }">
              {{ speedText(job) }}
            </div>
            <div class="col-eta eta-cell" :class="{ muted: !isRunningOnline(job) }">
              {{ etaText(job) }}
            </div>
            <div
              class="col-status status-cell"
              :class="'status-' + statusKey(job)"
              :title="job.error ?? statusLabel(job)"
            >
              {{ statusLabel(job) }}
            </div>
            <div class="col-actions actions-cell">
              <template v-if="job.status === 'done'">
                <button type="button" class="act-btn" @click="openLocation(job)">打开位置</button>
                <button type="button" class="act-btn" @click="cancelJob(job)">移除</button>
              </template>
              <template v-else-if="job.status === 'failed'">
                <button type="button" class="act-btn" @click="retryJob(job)">重试</button>
                <button type="button" class="act-btn" @click="cancelJob(job)">移除</button>
              </template>
              <template v-else>
                <button v-if="canToggle(job)" type="button" class="act-btn" @click="toggleJob(job)">
                  {{ job.status === 'paused' ? '继续' : '暂停' }}
                </button>
                <button type="button" class="act-btn" @click="cancelJob(job)">取消</button>
              </template>
            </div>
          </div>
        </div>
      </template>

      <template v-else>
        <div v-if="visibleLogs.length === 0" class="empty">
          <Icon name="log" :size="26" />
          <span>{{ props.activity.logs.length === 0 ? '暂无日志' : '没有匹配的日志' }}</span>
        </div>
        <div v-else class="log-list" role="log" aria-label="操作日志">
          <div
            v-for="(entry, index) in visibleLogs"
            :key="`${entry.time}-${entry.module}-${entry.level}-${index}`"
            class="logrow"
          >
            <time class="log-time">{{ entry.time }}</time>
            <span class="log-level" :class="'level-' + entry.level">
              {{ entry.level.toUpperCase() }}
            </span>
            <span class="log-message">{{ entry.message }}</span>
          </div>
        </div>
      </template>
    </div>

    <div v-if="copyOpen" class="copy-layer" @click.self="copyOpen = false">
      <div class="copy-box" role="dialog" aria-modal="true" aria-label="可见日志文本预览">
        <header class="copy-head">
          <span>可见日志文本</span>
          <button
            type="button"
            class="icon-btn"
            title="关闭预览"
            aria-label="关闭预览"
            @click="copyOpen = false"
          >
            <Icon name="close" :size="15" />
          </button>
        </header>
        <textarea
          ref="previewRef"
          class="copy-text"
          readonly
          wrap="off"
          spellcheck="false"
          aria-label="可见日志文本"
          :value="copyText"
        />
      </div>
    </div>

    <Teleport to="body">
      <div
        v-if="filterOpen"
        ref="filterMenuRef"
        class="log-filter-menu"
        role="menu"
        aria-label="按模块筛选"
        :style="{
          left: filterPos.left + 'px',
          top: filterPos.top + 'px',
          width: filterPos.width + 'px',
        }"
        @keydown="onFilterMenuKeydown"
      >
        <div class="log-filter-title" aria-hidden="true">按模块筛选</div>
        <button
          v-for="option in LOG_MODULE_OPTIONS"
          :key="option.value"
          type="button"
          role="menuitemradio"
          class="log-filter-option"
          :class="{ selected: moduleFilter === option.value }"
          :aria-checked="moduleFilter === option.value"
          @click="chooseModule(option.value)"
        >
          <span>{{ option.label }}</span>
          <Icon
            v-if="moduleFilter === option.value"
            name="check"
            :size="14"
            class="check-icon"
          />
        </button>
      </div>
    </Teleport>
  </section>
</template>

<style scoped>
.drawer {
  position: relative;
  height: 100%;
  width: 100%;
  min-height: 0;
  min-width: 0;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  background: #fff;
  color: var(--ink, #1c2430);
  font-size: 13px;
}

.head {
  flex: none;
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px 8px;
  padding: 6px 12px;
  border-bottom: 1px solid var(--line, #dce5ef);
}

.segmented {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 8px;
  background: var(--hover, #f7fafd);
}

.seg-btn {
  height: 26px;
  padding: 0 10px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--mut, #647082);
  font: inherit;
  font-size: 12px;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  white-space: nowrap;
  cursor: pointer;
}

.seg-btn:hover {
  color: var(--ink, #1c2430);
}

.seg-btn.active {
  background: #fff;
  color: var(--blue, #1676d2);
  font-weight: 600;
  box-shadow: 0 1px 2px #182d4818;
}

.seg-btn:focus-visible,
.action-btn:focus-visible,
.icon-btn:focus-visible,
.act-btn:focus-visible,
.copy-text:focus-visible,
.log-filter-option:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: -2px;
}

.head-actions {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  flex-wrap: wrap;
  gap: 6px;
  margin-left: auto;
  min-width: 0;
}

.action-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  flex: none;
  box-sizing: border-box;
  height: 28px;
  padding: 0 9px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 7px;
  background: #fff;
  color: var(--mut, #647082);
  font: inherit;
  font-size: 12px;
  line-height: 1;
  white-space: nowrap;
  cursor: pointer;
}

.action-btn:hover:not(:disabled) {
  background: var(--hover, #f7fafd);
  color: var(--ink, #1c2430);
}

.action-btn:disabled {
  color: var(--soft, #a3aebb);
  background: #f8fafc;
  cursor: default;
}

.action-btn.active {
  color: var(--blue, #1676d2);
  border-color: var(--blue, #1676d2);
  background: var(--pale, #e3f0fd);
}

.filter-btn {
  gap: 6px;
  min-width: 112px;
  padding-inline: 10px;
}

.filter-btn > span {
  white-space: nowrap;
  line-height: 1;
}

.filter-btn.open {
  color: var(--blue, #1676d2);
  border-color: var(--blue, #1676d2);
  background: #fff;
}

.funnel-icon {
  flex: none;
  display: block;
}

.filter-btn :deep(.filter-chevron) {
  display: block;
  flex: none;
  transition: transform 0.15s ease;
}

.filter-btn.open :deep(.filter-chevron) {
  transform: rotate(180deg);
}

.log-filter-menu {
  position: fixed;
  z-index: 70;
  box-sizing: border-box;
  max-height: calc(100vh - 16px);
  overflow: auto;
  padding: 6px 0;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 12px;
  background: #fff;
  color: var(--ink, #1c2430);
  box-shadow: 0 10px 30px rgba(23, 41, 67, 0.16);
  font-family: var(--rfm-font-sans, inherit);
  font-size: 13px;
}

.log-filter-title {
  display: flex;
  align-items: center;
  height: 22px;
  padding: 0 14px;
  color: var(--mut, #647082);
  font-size: 11px;
  white-space: nowrap;
}

.log-filter-option {
  display: flex;
  align-items: center;
  gap: 8px;
  width: calc(100% - 12px);
  min-height: 30px;
  margin: 0 6px;
  padding: 0 8px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--ink, #1c2430);
  font: inherit;
  font-size: 13px;
  text-align: left;
  white-space: nowrap;
  cursor: pointer;
}

.log-filter-option:hover,
.log-filter-option.selected {
  background: var(--pale, #e3f0fd);
}

.log-filter-option.selected {
  font-weight: 600;
}

.log-filter-option span {
  flex: 1;
  min-width: 0;
}

.log-filter-option :deep(.check-icon) {
  display: block;
  flex: none;
  color: var(--blue, #1676d2);
}

.icon-btn {
  flex: none;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: #536177;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
}

.icon-btn:hover:not(:disabled) {
  background: var(--hover, #f7fafd);
  color: var(--ink, #1c2430);
}

.icon-btn:disabled {
  color: var(--soft, #a3aebb);
  cursor: default;
}

.body {
  flex: 1 1 auto;
  min-height: 0;
  overflow: auto;
  overscroll-behavior: contain;
  scrollbar-width: thin;
  padding: 0 16px 12px;
}

.empty {
  min-height: 120px;
  height: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  color: #7a899e;
  font-size: 12px;
}

.job-head,
.job {
  display: grid;
  grid-template-columns:
    minmax(110px, 1.5fr) minmax(100px, 1.1fr) 140px 80px 72px 100px 128px;
  column-gap: 8px;
  align-items: center;
}

.job-head {
  position: sticky;
  top: 0;
  z-index: 1;
  height: 32px;
  background: #fff;
  border-bottom: 1px solid var(--line, #dce5ef);
  color: var(--mut, #647082);
  font-size: 12px;
  white-space: nowrap;
}

.job {
  min-height: 46px;
  padding: 4px 0;
  border-bottom: 1px solid #eff2f7;
  font-size: 12px;
}

.job:hover {
  background: #f7fafd;
}

.job-head .col-actions {
  text-align: right;
}

.name-cell {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
}

.dir-icon {
  flex: none;
  width: 22px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--blue, #1676d2);
}

.job-main {
  min-width: 0;
}

.job-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--ink, #1c2430);
  font-size: 13px;
  font-weight: 500;
}

.job-sub {
  margin-top: 1px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--mut, #647082);
  font-size: 11px;
}

.col-target-cell {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--mut, #647082);
}

.progress-cell {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.meter {
  flex: 1;
  min-width: 36px;
  height: 6px;
  overflow: hidden;
  border-radius: 3px;
  background: var(--line, #dce5ef);
}

.meter-fill {
  display: block;
  height: 100%;
  border-radius: 3px;
  background: var(--blue, #1676d2);
  transition: width 0.25s ease;
}

.meter-fill.paused,
.meter-fill.waiting {
  background: #8b9aae;
}

.meter-fill.waiting-reconnect {
  background: #c9891f;
}

.meter-fill.done {
  background: #1cb377;
}

.meter-fill.failed {
  background: #d23b4a;
}

.pct {
  flex: none;
  min-width: 34px;
  text-align: right;
  color: var(--mut, #647082);
  font-variant-numeric: tabular-nums;
}

.speed-cell,
.eta-cell {
  color: var(--ink, #1c2430);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.muted {
  color: var(--soft, #a3aebb);
}

.status-cell {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.status-running,
.status-waiting {
  color: var(--blue, #1676d2);
}

.status-paused {
  color: var(--mut, #647082);
}

.status-waiting-reconnect {
  color: #b87512;
}

.status-done {
  color: #169b6c;
}

.status-failed {
  color: #d23b4a;
}

.actions-cell {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  flex-wrap: wrap;
  gap: 2px;
}

.act-btn {
  height: 24px;
  min-width: 44px;
  padding: 0 5px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--blue, #1676d2);
  font: inherit;
  font-size: 12px;
  white-space: nowrap;
  cursor: pointer;
}

.act-btn:hover {
  background: var(--pale, #e3f0fd);
}

.log-list {
  min-width: 0;
}

.logrow {
  display: grid;
  grid-template-columns: 64px 44px minmax(0, 1fr);
  column-gap: 10px;
  align-items: start;
  min-height: 26px;
  padding: 3px 0;
  font-family: var(--rfm-mono, 'Cascadia Mono', Consolas, 'Courier New', monospace);
  font-size: 12px;
  line-height: 1.5;
}

.logrow:hover {
  background: #f7fafd;
}

.log-time {
  color: var(--mut, #647082);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.log-level {
  font-weight: 500;
  white-space: nowrap;
}

.level-info {
  color: var(--mut, #647082);
}

.level-warn {
  color: #b87512;
}

.level-error {
  color: #d23b4a;
}

.log-message {
  min-width: 0;
  color: var(--ink, #1c2430);
  overflow-wrap: anywhere;
}

.copy-layer {
  position: absolute;
  inset: 0;
  z-index: 8;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 12px;
  background: rgba(18, 39, 69, 0.18);
}

.copy-box {
  width: 100%;
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 10px;
  background: #fff;
  box-shadow: 0 10px 30px #182d4820;
}

.copy-head {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 4px 6px 4px 12px;
  border-bottom: 1px solid var(--line, #dce5ef);
  color: var(--mut, #647082);
  font-size: 12px;
  font-weight: 600;
}

.copy-text {
  flex: 1;
  min-height: 0;
  width: 100%;
  box-sizing: border-box;
  resize: none;
  border: 0;
  outline: none;
  padding: 10px 12px;
  background: #fff;
  color: var(--ink, #1c2430);
  font: 12px/1.6 var(--rfm-mono, 'Cascadia Mono', Consolas, 'Courier New', monospace);
  white-space: pre;
  overflow: auto;
  user-select: text;
}

@media (max-width: 900px) {
  .job-head,
  .job {
    grid-template-columns: minmax(110px, 1fr) 140px 80px 72px 100px 128px;
  }

  .col-target-cell {
    display: none;
  }
}

@media (max-width: 720px) {
  .job-head,
  .job {
    grid-template-columns: minmax(110px, 1fr) 130px 100px 124px;
  }

  .col-target-cell,
  .col-speed,
  .col-eta {
    display: none;
  }
}

@media (max-width: 560px) {
  .head {
    padding: 4px 8px;
  }

  .head-actions {
    gap: 5px;
  }

  .action-btn {
    padding-inline: 8px;
  }

  .filter-btn {
    min-width: 104px;
    padding-inline: 8px;
  }

  .body {
    padding: 0 10px 10px;
  }

  .job-head {
    display: none;
  }

  .job {
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-areas:
      'name status'
      'progress progress'
      'actions actions';
    row-gap: 6px;
    column-gap: 8px;
    padding: 9px 0;
  }

  .job .col-name {
    grid-area: name;
  }

  .job .col-status {
    grid-area: status;
    justify-self: end;
    max-width: 140px;
    text-align: right;
  }

  .job .col-progress {
    grid-area: progress;
  }

  .job .col-actions {
    grid-area: actions;
  }

  .logrow {
    grid-template-columns: 58px 42px minmax(0, 1fr);
    column-gap: 7px;
  }

  .copy-layer {
    padding: 6px;
  }
}
</style>
