<script setup lang="ts">
import { computed } from 'vue'
import Icon from './Icon.vue'
import type { Activity, Job } from '../model/activity'
import { formatSize } from '../model/files'

const props = defineProps<{
  activity: Activity
  server?: string
}>()

const emit = defineEmits<{
  (event: 'open'): void
}>()

const filteredJobs = computed(() =>
  props.server
    ? props.activity.jobs.filter((job) => job.server === props.server)
    : props.activity.jobs
)

const activeJob = computed<Job | undefined>(() =>
  filteredJobs.value.find(
    (job) => job.status === 'running' || job.status === 'paused' || job.status === 'waiting'
  )
)

const idleLabel = computed(() => {
  if (filteredJobs.value.some((job) => job.status === 'failed')) {
    return '有传输失败，查看任务'
  }
  return '传输已结束'
})

function percent(job: Job): number {
  return Math.max(0, Math.min(100, Math.floor(job.progress)))
}

function transferred(job: Job): number {
  return Math.max(0, Math.floor((job.size * percent(job)) / 100))
}

function isWaitingReconnect(job: Job): boolean {
  return !props.activity.online(job.server) && (job.status === 'running' || job.status === 'waiting')
}

function stateLabel(job: Job): string {
  if (job.status === 'paused') return '已暂停'
  if (isWaitingReconnect(job)) return '等待重连'
  if (job.status === 'waiting') return '排队等待'
  return job.dir === 'down' ? '正在下载' : '正在上传'
}

function toggleLabel(job: Job): string {
  return job.status === 'paused' ? '继续传输' : '暂停传输'
}

function toggleIcon(job: Job): string {
  return job.status === 'paused' ? 'play' : 'pause'
}

function open(): void {
  emit('open')
}

function onKey(event: KeyboardEvent): void {
  if (event.target !== event.currentTarget) return
  if (event.key === 'Enter' || event.key === ' ') {
    event.preventDefault()
    open()
  }
}
</script>

<template>
  <div class="active-job">
    <div
      v-if="activeJob"
      class="card"
      :class="{ paused: activeJob.status === 'paused', reconnect: isWaitingReconnect(activeJob) }"
      role="button"
      tabindex="0"
      :aria-label="`查看传输任务：${activeJob.name}`"
      @click="open"
      @keydown="onKey"
    >
      <div class="top">
        <span class="top-icon">
          <Icon :name="activeJob.dir === 'down' ? 'download' : 'upload'" :size="15" />
        </span>
        <span>{{ stateLabel(activeJob) }}</span>
        <span class="spacer" />
        <button
          v-if="activeJob.status === 'running' || activeJob.status === 'paused'"
          type="button"
          class="icon-btn"
          :title="toggleLabel(activeJob)"
          :aria-label="toggleLabel(activeJob)"
          @click.stop="props.activity.toggle(activeJob.id)"
        >
          <Icon :name="toggleIcon(activeJob)" :size="14" />
        </button>
      </div>
      <div class="row">
        <span class="name" :title="activeJob.name">{{ activeJob.name }}</span>
        <span class="spacer" />
        <span class="count">{{ percent(activeJob) }}%</span>
      </div>
      <div
        class="meter"
        role="progressbar"
        aria-valuemin="0"
        aria-valuemax="100"
        :aria-valuenow="percent(activeJob)"
      >
        <i :style="{ width: percent(activeJob) + '%' }" />
      </div>
      <div class="meta">{{ formatSize(transferred(activeJob)) }} / {{ formatSize(activeJob.size) }}</div>
    </div>
    <button v-else-if="filteredJobs.length > 0" type="button" class="idle" @click="open">
      <span class="idle-icon">
        <Icon name="check" :size="16" />
      </span>
      <span>{{ idleLabel }}</span>
    </button>
  </div>
</template>

<style scoped>
.active-job {
  flex: none;
  margin-top: auto;
  padding: 14px 6px 19px;
}

.card {
  cursor: pointer;
  padding: 2px 4px 4px;
  border-radius: 8px;
  color: var(--ink, #1b2639);
}

.card:hover {
  background: var(--hover, #f1f4f8);
}

.card:focus-visible,
.idle:focus-visible,
.icon-btn:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 2px;
}

.top {
  display: flex;
  align-items: center;
  gap: 7px;
  margin: 0 0 6px;
  color: #43536d;
  font-weight: 500;
  font-size: 12px;
}

.top-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--blue, #2164eb);
}

.icon-btn {
  flex: none;
  width: 23px;
  height: 23px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: #536177;
  font: inherit;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.icon-btn:hover {
  background: #e7ebf2;
  color: var(--ink, #1b2639);
}

.row {
  display: flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
  font-weight: 500;
  font-size: 13px;
  color: var(--ink, #1b2639);
}

.name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.count {
  flex: none;
  color: var(--blue, #2164eb);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.meter {
  height: 4px;
  margin: 9px 0 7px;
  overflow: hidden;
  border-radius: 5px;
  background: #e0e7f1;
}

.meter i {
  display: block;
  height: 100%;
  border-radius: 5px;
  background: var(--blue, #2164eb);
  transition: width 0.25s ease;
}

.card.paused .meter i,
.card.reconnect .meter i {
  background: #8798b0;
}

.meta {
  color: var(--mut, #5d6c80);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}

.spacer {
  flex: 1 1 auto;
}

.idle {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 32px;
  padding: 0 6px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--mut, #5d6c80);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.idle:hover {
  background: var(--hover, #f1f4f8);
  color: var(--ink, #1b2639);
}

.idle-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: #1cb377;
}

@media (max-width: 548px) {
  .active-job {
    padding: 10px 2px 12px;
  }
}
</style>
