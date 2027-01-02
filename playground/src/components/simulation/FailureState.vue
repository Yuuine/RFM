<script lang="ts">
export const RECONNECT_ATTEMPT_MS = 900
export const RECONNECT_WAIT_SECONDS = 4
export const CRASH_ERROR_TEXT = [
  '错误类型：意外错误（UNEXPECTED_ERROR）',
  '发生时间：2026-12-31 21:40:12',
  '日志文件：%LOCALAPPDATA%\\RemoteFileManager\\logs\\app.log',
].join('\n')

export type FailureKind = 'permission' | 'reconnect' | 'recovery' | 'crash'
export type ReconnectPhase = 'attempting' | 'waiting' | 'retrying'

export interface ReconnectTimelineOptions {
  attemptMs: number
  waitSeconds: number
  isActive: () => boolean
  onPhase: (phase: ReconnectPhase) => void
  onSeconds: (seconds: number) => void
  onRetry: () => void
}

export interface ReconnectTimeline {
  stop: () => void
  retryNow: () => boolean
}

export function createReconnectTimeline(options: ReconnectTimelineOptions): ReconnectTimeline {
  let phase: ReconnectPhase = 'attempting'
  let remaining = options.waitSeconds
  let attemptTimer: ReturnType<typeof setTimeout> | undefined
  let countdownTimer: ReturnType<typeof setInterval> | undefined

  function clearTimers(): void {
    if (attemptTimer !== undefined) {
      clearTimeout(attemptTimer)
      attemptTimer = undefined
    }
    if (countdownTimer !== undefined) {
      clearInterval(countdownTimer)
      countdownTimer = undefined
    }
  }

  options.onPhase('attempting')
  options.onSeconds(options.waitSeconds)
  attemptTimer = setTimeout(() => {
    attemptTimer = undefined
    if (!options.isActive()) return
    phase = 'waiting'
    remaining = options.waitSeconds
    options.onPhase('waiting')
    options.onSeconds(remaining)
    countdownTimer = setInterval(() => {
      if (!options.isActive()) {
        clearTimers()
        return
      }
      if (remaining > 1) {
        remaining -= 1
        options.onSeconds(remaining)
        return
      }
      remaining = 0
      options.onSeconds(0)
      clearTimers()
      phase = 'retrying'
      options.onPhase('retrying')
      options.onRetry()
    }, 1000)
  }, options.attemptMs)

  return {
    stop: clearTimers,
    retryNow(): boolean {
      if (phase !== 'waiting') return false
      clearTimers()
      phase = 'retrying'
      options.onPhase('retrying')
      options.onRetry()
      return true
    },
  }
}
</script>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import Icon from '../Icon.vue'

const props = defineProps<{
  kind: FailureKind
  server: string
  canUp: boolean
}>()

const emit = defineEmits<{
  (event: 'dismiss'): void
  (event: 'up'): void
  (event: 'retry'): void
  (event: 'disconnect'): void
  (event: 'logs'): void
  (event: 'exit'): void
  (event: 'notify', text: string): void
}>()

const reconnectPhase = ref<ReconnectPhase>('attempting')
const reconnectSeconds = ref(RECONNECT_WAIT_SECONDS)
const copyOpen = ref(false)
const dialogRef = ref<HTMLElement | null>(null)
const copyRef = ref<HTMLTextAreaElement | null>(null)
let reconnectTimeline: ReconnectTimeline | undefined

const reconnectMessage = computed(() => {
  const server = props.server || '目标服务器'
  if (reconnectPhase.value === 'attempting') {
    return '连接已断开，正在重连（第 1 次）…'
  }
  if (reconnectPhase.value === 'waiting') {
    return `无法连接到 ${server}：连接超时（第 1 次重连失败）。将在 ${reconnectSeconds.value} 秒后重试。`
  }
  return `正在重新连接 ${server}…`
})

function stopReconnectTimeline(): void {
  reconnectTimeline?.stop()
  reconnectTimeline = undefined
}

function startReconnect(): void {
  stopReconnectTimeline()
  reconnectPhase.value = 'attempting'
  reconnectSeconds.value = RECONNECT_WAIT_SECONDS
  reconnectTimeline = createReconnectTimeline({
    attemptMs: RECONNECT_ATTEMPT_MS,
    waitSeconds: RECONNECT_WAIT_SECONDS,
    isActive: () => props.kind === 'reconnect',
    onPhase: (phase) => {
      reconnectPhase.value = phase
    },
    onSeconds: (seconds) => {
      reconnectSeconds.value = seconds
    },
    onRetry: () => emit('retry'),
  })
}

function retryReconnect(): void {
  reconnectTimeline?.retryNow()
}

function disconnectReconnect(): void {
  stopReconnectTimeline()
  emit('disconnect')
}

function dismiss(): void {
  emit('dismiss')
}

function rebuild(): void {
  emit('notify', '备份并重建成功（模拟）')
  emit('dismiss')
}

function restart(): void {
  emit('notify', '重新启动成功（模拟）')
  emit('dismiss')
}

function openCopy(): void {
  copyOpen.value = true
  emit('notify', '已生成错误信息，请手动选择复制')
  nextTick(() => copyRef.value?.focus())
}

function focusDialog(): void {
  nextTick(() => dialogRef.value?.focus({ preventScroll: true }))
}

onMounted(() => {
  if (props.kind === 'reconnect') startReconnect()
  if (props.kind === 'recovery' || props.kind === 'crash') focusDialog()
})

watch(
  () => props.kind,
  (kind) => {
    copyOpen.value = false
    if (kind === 'reconnect') startReconnect()
    else stopReconnectTimeline()
    if (kind === 'recovery' || kind === 'crash') focusDialog()
  }
)

watch(
  () => props.server,
  () => {
    if (props.kind === 'reconnect') startReconnect()
  }
)

onBeforeUnmount(stopReconnectTimeline)
</script>

<template>
  <div class="failure-state">
    <div
      v-if="props.kind === 'permission'"
      class="failure-layer permission-layer"
      role="alert"
      aria-live="assertive"
    >
      <div class="permission-state">
        <div class="tile tile-danger">
          <Icon name="shield" :size="26" />
        </div>
        <h3 class="permission-title">权限不足，无法读取此目录</h3>
        <p class="permission-subtitle">请检查该目录的权限设置，或返回上一级后重试。</p>
        <div class="state-actions">
          <button type="button" class="btn primary" @click="emit('retry')">
            <Icon name="refresh" :size="14" />
            <span>重试</span>
          </button>
          <button v-if="props.canUp" type="button" class="btn" @click="emit('up')">
            <Icon name="up" :size="14" />
            <span>上一级</span>
          </button>
        </div>
        <p class="footnote">错误码与原始信息已写入日志（不含凭据）</p>
      </div>
    </div>

    <div
      v-else-if="props.kind === 'reconnect'"
      class="failure-layer reconnect-layer"
      role="alert"
      aria-live="assertive"
      :data-phase="reconnectPhase"
    >
      <div class="reconnect-banner">
        <span class="spinner" aria-hidden="true" />
        <span class="reconnect-text">{{ reconnectMessage }}</span>
        <button
          type="button"
          class="btn banner-btn"
          :disabled="reconnectPhase !== 'waiting'"
          @click="retryReconnect"
        >
          立即重试
        </button>
        <button type="button" class="btn banner-btn" @click="disconnectReconnect">断开</button>
      </div>
      <div class="reconnect-mask" aria-hidden="true" />
    </div>

    <div
      v-else-if="props.kind === 'recovery'"
      class="dialog-layer"
      @click.self="dismiss"
      @keydown.esc.stop.prevent="dismiss"
    >
      <section
        ref="dialogRef"
        class="dialog recovery-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="failure-recovery-title"
        tabindex="-1"
      >
        <header class="dialog-head">
          <span class="head-icon warning">
            <Icon name="info" :size="18" />
          </span>
          <h2 id="failure-recovery-title">配置文件无法读取</h2>
          <button type="button" class="back-btn" @click="dismiss">返回演示</button>
        </header>

        <p class="dialog-lead">
          读取连接列表或设置时出错，文件可能已损坏或被其他程序占用。可以先将现有文件备份，再以默认配置启动。
        </p>

        <div class="info-card">
          <div class="info-row">
            <span class="info-label">文件</span>
            <code class="info-code">%APPDATA%\RemoteFileManager\profiles.json</code>
          </div>
          <div class="info-row">
            <span class="info-label">备份为</span>
            <code class="info-code">%APPDATA%\RemoteFileManager\profiles.json.bak</code>
          </div>
        </div>

        <div class="warning-note">
          <Icon name="info" :size="15" />
          <p>备份文件保存在同一目录，原文件不会被删除；如需排查可查看日志。</p>
          <button type="button" class="link-btn" @click="emit('logs')">查看日志</button>
        </div>

        <footer class="dialog-footer">
          <button type="button" class="btn" @click="emit('exit')">退出程序</button>
          <button type="button" class="btn primary" @click="rebuild">备份并重建</button>
        </footer>
      </section>
    </div>

    <div
      v-else
      class="dialog-layer"
      @click.self="dismiss"
      @keydown.esc.stop.prevent="dismiss"
    >
      <section
        ref="dialogRef"
        class="dialog crash-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="failure-crash-title"
        tabindex="-1"
      >
        <header class="crash-head">
          <span class="head-icon danger">
            <Icon name="info" :size="22" />
          </span>
          <div class="crash-heading">
            <h2 id="failure-crash-title">程序遇到意外错误</h2>
            <p>这是程序异常的预览效果：实际客户端崩溃时，进行中的传输会停止并需要重新发起；预览期间不会取消任何演示任务。</p>
          </div>
          <button type="button" class="back-btn" @click="dismiss">返回演示</button>
        </header>

        <div class="info-card">
          <div class="info-row">
            <span class="info-label">错误类型</span>
            <span class="info-value">意外错误（UNEXPECTED_ERROR）</span>
          </div>
          <div class="info-row">
            <span class="info-label">发生时间</span>
            <span class="info-value">2026-12-31 21:40:12</span>
          </div>
          <div class="info-row">
            <span class="info-label">日志文件</span>
            <code class="info-code">%LOCALAPPDATA%\RemoteFileManager\logs\app.log</code>
          </div>
        </div>

        <p class="crash-hint">已保存的连接配置和设置不受影响；按 Esc 或选择“返回演示”即可继续，演示任务不会丢失。</p>

        <div v-if="copyOpen" class="copy-panel">
          <div class="copy-head">
            <span>错误信息文本</span>
            <button type="button" class="link-btn" @click="copyOpen = false">收起</button>
          </div>
          <textarea
            ref="copyRef"
            class="copy-text"
            readonly
            wrap="off"
            spellcheck="false"
            aria-label="虚构错误信息"
            :value="CRASH_ERROR_TEXT"
          />
        </div>

        <footer class="crash-footer">
          <div class="footer-group">
            <button type="button" class="btn" @click="emit('logs')">
              <Icon name="log" :size="15" />
              <span>打开日志文件夹</span>
            </button>
            <button type="button" class="btn" @click="openCopy">
              <Icon name="copy" :size="15" />
              <span>复制错误信息</span>
            </button>
          </div>
          <div class="footer-group end">
            <button type="button" class="btn" @click="emit('exit')">退出程序</button>
            <button type="button" class="btn primary" @click="restart">重新启动</button>
          </div>
        </footer>
      </section>
    </div>
  </div>
</template>

<style scoped>
.failure-state {
  display: contents;
}

.failure-layer {
  position: absolute;
  inset: 0;
  box-sizing: border-box;
  color: var(--ink, #1c2430);
}

.permission-layer {
  z-index: 5;
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: auto;
  padding: 24px;
  background: #fff;
}

.permission-state {
  width: min(420px, 100%);
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
}

.tile {
  flex: none;
  width: 56px;
  height: 56px;
  border-radius: 50%;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.tile-danger {
  background: #fdecee;
  color: #d23b4a;
}

.permission-title {
  margin: 16px 0 0;
  font-size: calc(var(--rfm-s, 14px) + 2px);
  font-weight: 600;
  color: var(--ink, #1c2430);
}

.permission-subtitle {
  margin: 6px 0 0;
  color: var(--mut, #647082);
  font-size: calc(var(--rfm-s, 14px) - 1px);
  line-height: 1.55;
}

.state-actions {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 8px;
  margin-top: 18px;
}

.footnote {
  margin: 12px 0 0;
  color: var(--soft, #a3aebb);
  font-size: 12px;
}

.btn {
  height: 32px;
  min-width: 64px;
  padding: 0 12px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 8px;
  background: #fff;
  color: var(--ink, #1c2430);
  font: inherit;
  font-size: 13px;
  font-weight: 500;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  white-space: nowrap;
  cursor: pointer;
}

.btn:hover:not(:disabled) {
  background: var(--hover, #f7fafd);
}

.btn:disabled {
  color: var(--soft, #a3aebb);
  background: #f8fafc;
  cursor: default;
}

.btn.primary {
  border-color: var(--blue, #1676d2);
  background: var(--blue, #1676d2);
  color: #fff;
}

.btn.primary:hover:not(:disabled) {
  background: #1266bb;
}

.btn:focus-visible,
.back-btn:focus-visible,
.link-btn:focus-visible,
.copy-text:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 2px;
}

.reconnect-layer {
  z-index: 6;
  display: flex;
  flex-direction: column;
  min-height: 0;
}

.reconnect-banner {
  flex: none;
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  padding: 8px 16px;
  min-height: 40px;
  box-sizing: border-box;
  background: #fff7e6;
  border-bottom: 1px solid #f1d08a;
}

.spinner {
  flex: none;
  width: 16px;
  height: 16px;
  border: 2px solid #efd9a7;
  border-top-color: #b87512;
  border-radius: 50%;
  animation: failure-spin 0.9s linear infinite;
}

@keyframes failure-spin {
  to {
    transform: rotate(360deg);
  }
}

.reconnect-text {
  flex: 1;
  min-width: 120px;
  color: #a8650d;
  font-size: 13px;
  line-height: 1.45;
  overflow-wrap: anywhere;
}

.banner-btn {
  height: 28px;
  padding: 0 10px;
  border-color: #d8dfe9;
  font-size: 12px;
}

.reconnect-mask {
  flex: 1;
  min-height: 0;
  background: rgba(255, 255, 255, 0.78);
}

.dialog-layer {
  position: absolute;
  inset: 0;
  z-index: 40;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: auto;
  padding: 16px;
  background: rgba(18, 39, 69, 0.26);
}

.dialog {
  width: min(560px, 100%);
  max-height: 100%;
  box-sizing: border-box;
  overflow: auto;
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 20px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 14px;
  background: #fff;
  color: var(--ink, #1c2430);
  box-shadow: 0 14px 55px #1729432e;
  outline: none;
}

.dialog-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.dialog-head h2,
.crash-heading h2 {
  margin: 0;
  font-size: 17px;
  font-weight: 600;
}

.head-icon {
  flex: none;
  width: 34px;
  height: 34px;
  border-radius: 50%;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.head-icon.warning {
  background: #fff7e6;
  color: #b87512;
}

.head-icon.danger {
  width: 44px;
  height: 44px;
  background: #fdecee;
  color: #d23b4a;
}

.back-btn {
  margin-left: auto;
  flex: none;
  height: 28px;
  padding: 0 9px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 7px;
  background: #fff;
  color: var(--mut, #647082);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.back-btn:hover {
  background: var(--hover, #f7fafd);
  color: var(--ink, #1c2430);
}

.dialog-lead {
  margin: 0;
  font-size: 13px;
  line-height: 1.65;
  color: var(--ink, #1c2430);
  overflow-wrap: anywhere;
}

.info-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px 14px;
  border: 1px solid #e9eef5;
  border-radius: 10px;
  background: var(--hover, #f7fafd);
}

.info-row {
  display: flex;
  align-items: baseline;
  gap: 12px;
  min-width: 0;
}

.info-label {
  flex: none;
  width: 64px;
  color: var(--mut, #647082);
  font-size: 12px;
}

.info-code {
  min-width: 0;
  font-family: var(--rfm-mono, 'Cascadia Mono', Consolas, 'Courier New', monospace);
  font-size: 12px;
  color: var(--ink, #1c2430);
  overflow-wrap: anywhere;
  word-break: break-all;
  user-select: text;
}

.info-value {
  min-width: 0;
  font-size: 13px;
  color: var(--ink, #1c2430);
  overflow-wrap: anywhere;
}

.warning-note {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 10px;
  border: 1px solid #f1d08a;
  border-radius: 9px;
  background: #fff7e6;
  color: #b87512;
}

.warning-note p {
  flex: 1;
  margin: 0;
  min-width: 0;
  color: var(--mut, #647082);
  font-size: 12px;
  line-height: 1.45;
}

.link-btn {
  flex: none;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--blue, #1676d2);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.link-btn:hover {
  text-decoration: underline;
}

.dialog-footer,
.crash-footer {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  flex-wrap: wrap;
  gap: 8px;
  padding-top: 12px;
  border-top: 1px solid #e9eef5;
}

.crash-dialog {
  width: min(600px, 100%);
}

.crash-head {
  display: flex;
  align-items: flex-start;
  gap: 12px;
}

.crash-heading {
  flex: 1;
  min-width: 0;
}

.crash-heading p {
  margin: 4px 0 0;
  color: var(--mut, #647082);
  font-size: 13px;
  line-height: 1.55;
}

.crash-hint {
  margin: 0;
  color: var(--mut, #647082);
  font-size: 12px;
  line-height: 1.55;
}

.copy-panel {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 9px;
  background: var(--hover, #f7fafd);
}

.copy-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  color: var(--mut, #647082);
  font-size: 12px;
  font-weight: 600;
}

.copy-text {
  width: 100%;
  height: 86px;
  box-sizing: border-box;
  resize: none;
  padding: 8px 10px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 6px;
  background: #fff;
  color: var(--ink, #1c2430);
  font: 12px/1.6 var(--rfm-mono, 'Cascadia Mono', Consolas, 'Courier New', monospace);
  white-space: pre;
  overflow: auto;
  user-select: text;
}

.crash-footer {
  justify-content: space-between;
  align-items: center;
}

.footer-group {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  min-width: 0;
}

.footer-group.end {
  margin-left: auto;
  justify-content: flex-end;
}

@media (max-width: 560px) {
  .permission-layer {
    padding: 16px;
  }

  .reconnect-banner {
    padding: 8px 10px;
  }

  .reconnect-text {
    min-width: 100%;
    order: 3;
  }

  .dialog-layer {
    padding: 8px;
  }

  .dialog {
    padding: 16px;
    gap: 12px;
  }

  .crash-head {
    flex-wrap: wrap;
  }

  .crash-heading {
    flex-basis: calc(100% - 56px);
  }

  .crash-head .back-btn {
    margin-left: 56px;
  }

  .info-row {
    gap: 8px;
  }

  .info-label {
    width: 58px;
  }

  .dialog-footer .btn,
  .crash-footer .btn {
    flex: 1 1 auto;
  }

  .footer-group,
  .footer-group.end {
    width: 100%;
    margin-left: 0;
  }

  .footer-group .btn {
    flex: 1 1 auto;
  }
}

@media (max-width: 360px) {
  .crash-head .back-btn {
    margin-left: 0;
  }

  .warning-note {
    flex-wrap: wrap;
  }

  .warning-note p {
    flex-basis: calc(100% - 24px);
  }
}
</style>
