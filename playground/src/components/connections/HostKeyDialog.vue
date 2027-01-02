<script setup lang="ts">
import { computed } from 'vue';
import Icon from '../Icon.vue';
import ConnGlyph from './ConnGlyph.vue';
import ModalFrame from './ModalFrame.vue';
import { abbreviateFingerprint } from '../../model/connections';
import type { HostKeyPrompt } from '../../model/connections';

const props = defineProps<{
  prompt: HostKeyPrompt;
}>();

const emit = defineEmits<{
  (event: 'primary'): void;
  (event: 'cancel'): void;
}>();

const changed = computed(() => props.prompt.kind === 'changed');
const savedShort = computed(() => abbreviateFingerprint(props.prompt.savedFingerprint ?? ''));
const currentShort = computed(() => abbreviateFingerprint(props.prompt.currentFingerprint));
const primaryLabel = computed(() => {
  if (!changed.value) return '信任并保存';
  return props.prompt.armed ? '确认更新并继续' : '更新指纹并继续';
});
</script>

<template>
  <ModalFrame
    :label="changed ? '主机指纹已变更' : '确认主机指纹'"
    :z-index="36"
    :danger="changed"
    @cancel="emit('cancel')"
  >
    <div class="hk-dialog">
      <template v-if="!changed">
        <header class="hk-head">
          <div class="hk-title">
            <ConnGlyph name="lock" :size="18" class="primary-glyph" />
            <h2>确认主机指纹</h2>
          </div>
          <button
            type="button"
            class="icon-btn"
            title="取消"
            aria-label="取消主机指纹确认"
            @click="emit('cancel')"
          >
            <Icon name="close" :size="16" />
          </button>
        </header>

        <div class="hk-body">
          <p class="lead">首次连接到 {{ prompt.endpoint }}，无法验证服务器身份。</p>
          <p class="fp-label">密钥指纹（SHA256）</p>
          <div class="fp-box" :title="prompt.currentFingerprint">
            <span>{{ prompt.currentFingerprint }}</span>
          </div>
          <p class="note">请与服务器管理员核对指纹后再继续。</p>
        </div>

        <footer class="hk-foot">
          <button type="button" class="dbtn secondary" data-autofocus @click="emit('cancel')">
            取消
          </button>
          <button type="button" class="dbtn primary" @click="emit('primary')">
            信任并保存
          </button>
        </footer>
      </template>

      <template v-else>
        <header class="hk-head changed">
          <div class="hk-title danger">
            <ConnGlyph name="alert" :size="18" />
            <h2>主机指纹已变更</h2>
          </div>
          <button
            type="button"
            class="icon-btn close-danger"
            title="断开连接"
            aria-label="断开连接"
            @click="emit('cancel')"
          >
            <Icon name="close" :size="16" />
          </button>
        </header>

        <div class="hk-body">
          <p class="lead">
            {{ prompt.endpoint }} 的主机密钥与已保存记录不一致。这可能意味着服务器重装了系统，也可能存在中间人攻击。
          </p>
          <div class="compare-card">
            <div class="compare-row">
              <span class="compare-label muted">已保存</span>
              <span class="compare-value" :title="prompt.savedFingerprint">{{ savedShort }}</span>
            </div>
            <div class="compare-row">
              <span class="compare-label danger">当前</span>
              <span class="compare-value danger" :title="prompt.currentFingerprint">
                {{ currentShort }}
              </span>
            </div>
          </div>
          <div class="interrupted">
            <ConnGlyph name="circle-x" :size="16" />
            <span>连接已中断。</span>
          </div>
          <p class="note">如无法确认原因，请先断开连接并联系服务器管理员。</p>
        </div>

        <footer class="hk-foot">
          <button type="button" class="dbtn danger-outline" @click="emit('primary')">
            {{ primaryLabel }}
          </button>
          <button type="button" class="dbtn primary" data-autofocus @click="emit('cancel')">
            断开（推荐）
          </button>
        </footer>
      </template>
    </div>
  </ModalFrame>
</template>

<style scoped>
.hk-dialog {
  display: flex;
  flex-direction: column;
  min-height: 0;
  max-height: calc(100vh - 24px);
}

.hk-head {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 18px 24px 0;
  min-height: 44px;
}

.hk-head.changed {
  padding: 0 24px;
  height: 55px;
  min-height: 55px;
  background: #fdecec;
  border-bottom: 1px solid #f1b8b4;
}

.hk-title {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.hk-title h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
  line-height: 24px;
  color: var(--ink, #1c2430);
}

.hk-title.danger {
  color: #c0392b;
}

.hk-title.danger h2 {
  color: #c0392b;
}

.primary-glyph {
  color: var(--blue, #1676d2);
}

.icon-btn {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  color: #647082;
}

.icon-btn:hover {
  background: #f0f0f0;
  color: #1c2430;
}

.icon-btn.close-danger {
  color: #a13a30;
}

.icon-btn.close-danger:hover {
  background: #f5d2d4;
}

.icon-btn:focus-visible,
.dbtn:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 2px;
}

.hk-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 0 24px;
  overscroll-behavior: contain;
}

.lead {
  margin: 24px 0 0;
  color: var(--ink, #1c2430);
  font-size: 14px;
  line-height: 22px;
  overflow-wrap: anywhere;
}

.fp-label {
  margin: 20px 0 0;
  color: #647082;
  font-size: 12px;
  line-height: 16px;
}

.fp-box {
  display: flex;
  align-items: center;
  min-height: 48px;
  margin-top: 7px;
  padding: 10px 16px;
  border-radius: 9px;
  background: #f2f6fb;
  color: var(--ink, #1c2430);
  font-family: var(--rfm-mono, Consolas, 'Cascadia Mono', 'Courier New', monospace);
  font-size: 13px;
  line-height: 1.5;
  overflow-wrap: anywhere;
  word-break: break-all;
  user-select: text;
}

.note {
  margin: 18px 0 0;
  color: #647082;
  font-size: 14px;
  line-height: 22px;
}

.note:last-child {
  padding-bottom: 4px;
}

.compare-card {
  margin-top: 12px;
  border: 1px solid #dce5ef;
  border-radius: 9px;
  background: #f7fafd;
  overflow: hidden;
}

.compare-row {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 44px;
  padding: 8px 16px;
}

.compare-row + .compare-row {
  border-top: 1px solid #e9eff5;
}

.compare-label {
  flex: none;
  width: 64px;
  font-size: 13px;
  color: #647082;
}

.compare-label.danger {
  color: #c0392b;
}

.compare-value {
  flex: 1 1 auto;
  min-width: 0;
  color: var(--ink, #1c2430);
  font-family: var(--rfm-mono, Consolas, 'Cascadia Mono', 'Courier New', monospace);
  font-size: 13px;
  line-height: 1.5;
  overflow-wrap: anywhere;
  word-break: break-all;
  user-select: text;
}

.compare-value.danger {
  color: #c0392b;
}

.interrupted {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 22px;
  color: #c0392b;
  font-size: 14px;
  font-weight: 600;
  line-height: 20px;
}

.hk-foot {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  flex-wrap: wrap;
  padding: 18px 24px 24px;
}

.dbtn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 36px;
  min-width: 84px;
  padding: 0 20px;
  border-radius: 10px;
  font: inherit;
  font-size: 14px;
  font-weight: 500;
  white-space: nowrap;
  transition: background-color 0.12s ease, border-color 0.12s ease, color 0.12s ease;
}

.dbtn.secondary {
  border: 1px solid #dce2eb;
  background: #fff;
  color: var(--ink, #1c2430);
}

.dbtn.secondary:hover {
  background: #f2f7fc;
}

.dbtn.primary {
  border: 1px solid var(--blue, #1676d2);
  background: var(--blue, #1676d2);
  color: #fff;
}

.dbtn.primary:hover {
  border-color: #1266b8;
  background: #1266b8;
}

.dbtn.danger-outline {
  border: 1px solid #e8a5a0;
  background: #fff;
  color: #c0392b;
}

.dbtn.danger-outline:hover {
  background: #fdecec;
}

@media (max-width: 560px) {
  .hk-head {
    padding: 14px 16px 0;
  }

  .hk-head.changed {
    padding: 0 16px;
    height: 51px;
    min-height: 51px;
  }

  .hk-body {
    padding: 0 16px;
  }

  .lead {
    margin-top: 18px;
  }

  .hk-foot {
    padding: 14px 16px 16px;
  }

  .dbtn {
    padding: 0 14px;
    min-width: 72px;
  }
}
</style>
