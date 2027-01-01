<script setup lang="ts">
import Icon from '../Icon.vue';
import { formatSize } from '../../model/files';

withDefaults(
  defineProps<{
    online: boolean;
    query: string;
    visibleCount: number;
    selectedCount: number;
    selectedSize: number;
    unfinishedJobs: number;
    jobSummary: string;
    panel: 'jobs' | 'logs' | null;
    pageKind?: 'file' | 'settings' | 'connections';
  }>(),
  { pageKind: 'file' },
);

const emit = defineEmits<{
  (e: 'envMenu', event: MouseEvent): void;
  (e: 'reconnect'): void;
  (e: 'jobs'): void;
  (e: 'logs'): void;
  (e: 'reset'): void;
}>();
</script>

<template>
  <footer class="statusbar" :class="{ 'with-rail': pageKind === 'file' }" aria-label="状态栏">
    <div v-if="pageKind === 'file'" class="side-rail">
      <div class="who" :class="{ off: !online }" role="status">
        <Icon name="shield" :size="15" />
        <span class="who-text">{{ online ? '已连接' : '已断开' }}</span>
        <span v-if="online" class="ping">SFTP · 18 ms</span>
        <button
          v-else
          type="button"
          class="sbtn reconnect"
          title="重新连接"
          aria-label="重新连接"
          @click="emit('reconnect')"
        >
          <Icon name="refresh" :size="13" />
          <span>重连</span>
        </button>
      </div>
    </div>

    <button
      class="sbtn env-badge"
      data-menu-trigger="env"
      title="模拟环境与连接状态"
      @click="emit('envMenu', $event)"
    >
      <i class="env-dot" />
      <span>模拟环境</span>
    </button>

    <template v-if="pageKind === 'file'">
      <span class="stat-text">{{ query ? '找到 ' : '' }}{{ visibleCount }} 项</span>
      <template v-if="selectedCount">
        <i class="split countsep" />
        <span class="count">
          已选 {{ selectedCount }} 项<template v-if="selectedSize > 0"> · {{ formatSize(selectedSize) }}</template>
        </span>
      </template>
    </template>
    <span v-if="jobSummary" class="job-summary" :title="jobSummary">
      <Icon name="swap" :size="13" />
      <span class="cut">{{ jobSummary }}</span>
    </span>

    <i class="spacer" />

    <button
      type="button"
      class="sbtn drawer-btn"
      :class="{ 'is-on': panel === 'jobs' }"
      title="传输任务  Ctrl+J"
      aria-label="传输任务"
      :aria-pressed="panel === 'jobs'"
      @click="emit('jobs')"
    >
      <Icon name="swap" :size="15" />
      <span class="drawer-label">传输</span>
      <span v-if="unfinishedJobs" class="badge">{{ unfinishedJobs }}</span>
    </button>
    <button
      type="button"
      class="sbtn drawer-btn"
      :class="{ 'is-on': panel === 'logs' }"
      title="操作日志"
      aria-label="操作日志"
      :aria-pressed="panel === 'logs'"
      @click="emit('logs')"
    >
      <Icon name="log" :size="15" />
      <span class="drawer-label">日志</span>
    </button>
    <i class="split" />
    <button class="sbtn reset-btn" title="一键还原所有状态" @click="emit('reset')">
      <Icon name="refresh" :size="14" />
      <span>重置</span>
    </button>
  </footer>
</template>

<style scoped>
.statusbar {
  grid-column: 1 / -1;
  grid-row: 6;
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  padding: 0 11px 0 18px;
  border-top: 1px solid #dfe5ee;
  background: #f8fafd;
  font-size: calc(var(--rfm-s) - 2px);
  color: #576781;
}

.statusbar.with-rail {
  padding-left: 0;
}

.side-rail {
  flex: none;
  align-self: stretch;
  width: var(--rfm-left, 0px);
  min-width: 0;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  margin-right: 13px;
  padding: 0 10px 0 14px;
  background: #f5f8fc;
  border-right: 1px solid #d6e0ec;
}

.statusbar .split {
  height: 13px;
  margin: 0 8px;
}

.statusbar .sbtn {
  height: 25px;
  gap: 6px;
  padding: 0 7px;
}

.env-badge {
  background: #e8f0ff;
  color: #1f59c9;
  font-weight: 600;
  font-size: 11px;
  height: 22px;
  padding: 0 8px;
  border-radius: 6px;
  gap: 5px;
  flex-shrink: 0;
}

.env-badge:hover {
  background: #dce8ff;
  color: #1850c0;
}

.env-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: #2164eb;
  display: block;
  flex: none;
}

.who {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
  min-width: 0;
  font-size: clamp(11px, calc(var(--rfm-s) - 3px), 13px);
  line-height: 1;
  white-space: nowrap;
}

.who :deep(svg) {
  color: #059768;
}

.who.off :deep(svg) {
  color: #cf3445;
}

.who.off .who-text {
  color: #b02a3a;
  font-weight: 600;
}

.ping {
  margin-left: 6px;
  color: #76849a;
  font-size: 11px;
  white-space: nowrap;
}

.who .reconnect {
  flex: none;
  height: 22px;
  padding: 0 7px;
  gap: 4px;
  background: var(--blue, #2164eb);
  color: #fff;
  font-weight: 500;
  font-size: inherit;
  white-space: nowrap;
}

.who .reconnect:hover {
  background: #1958d6;
  color: #fff;
}

.count {
  color: var(--blue, #2164eb);
  font-weight: 500;
}

.stat-text,
.count {
  white-space: nowrap;
  padding: 0 2px;
}

.job-summary {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  max-width: 230px;
  margin-left: 4px;
  padding: 0 6px;
  white-space: nowrap;
  color: #53657f;
}

.job-summary :deep(svg) {
  color: var(--blue, #2164eb);
  flex: none;
}

.badge {
  background: #e3edff;
  color: #185ed9;
  font-size: 11px;
  line-height: 16px;
  min-width: 17px;
  padding: 0 4px;
  border-radius: 5px;
  font-weight: 600;
  text-align: center;
  margin-left: 2px;
}

.drawer-btn :deep(svg) {
  color: #576781;
}

.drawer-btn.is-on :deep(svg) {
  color: #185de0;
}

.reset-btn {
  color: #41536c;
  gap: 5px;
}

@media (max-width: 1080px) {
  .side-rail {
    padding-left: 12px;
  }
}

@media (max-width: 942px) {
  .side-rail {
    padding-left: 10px;
  }
}

@media (max-width: 818px) {
  .statusbar {
    padding-inline: 10px;
  }

  .job-summary {
    display: none;
  }
}

@media (max-width: 712px) {
  .statusbar.with-rail {
    padding-left: 10px;
  }

  .side-rail {
    width: auto;
    align-self: center;
    margin-right: 0;
    padding: 0;
    background: transparent;
    border-right: 0;
  }

  .ping {
    display: none;
  }
}

@media (max-width: 548px) {
  .statusbar {
    font-size: 11.5px;
    gap: 3px;
    padding-inline: 6px;
  }

  .statusbar.with-rail {
    padding-left: 6px;
  }

  .statusbar .split {
    margin: 0 4px;
  }

  .statusbar .sbtn {
    gap: 4px;
    padding-inline: 4px;
  }
}

@media (max-width: 390px) {
  .statusbar {
    gap: 2px;
  }

  .who :deep(svg),
  .countsep,
  .drawer-label {
    display: none;
  }

  .statusbar .split {
    margin: 0 1px;
  }

  .env-badge {
    padding: 0 6px;
  }
}

@media (max-width: 340px) {
  .stat-text,
  .count {
    display: none;
  }
}
</style>
