<script setup lang="ts">
import Icon from '../Icon.vue';
import ConnGlyph from './ConnGlyph.vue';
import ModalFrame from './ModalFrame.vue';

defineProps<{
  name: string;
}>();

const emit = defineEmits<{
  (event: 'confirm'): void;
  (event: 'cancel'): void;
}>();
</script>

<template>
  <ModalFrame label="删除连接" :z-index="34" @cancel="emit('cancel')">
    <div class="delete-dialog">
      <header class="del-head">
        <div class="del-title">
          <Icon name="trash" :size="18" />
          <h2>删除连接</h2>
        </div>
        <button
          type="button"
          class="icon-btn"
          title="取消"
          aria-label="取消删除"
          @click="emit('cancel')"
        >
          <Icon name="close" :size="16" />
        </button>
      </header>

      <div class="del-body">
        <p class="question">确定要删除连接“{{ name }}”吗？</p>
        <div class="warning">
          <ConnGlyph name="alert" :size="16" />
          <span>模拟保存的密码或口令也会一并清除，此操作不可恢复。</span>
        </div>
      </div>

      <footer class="del-foot">
        <button type="button" class="dbtn secondary" data-autofocus @click="emit('cancel')">
          取消
        </button>
        <button type="button" class="dbtn danger" @click="emit('confirm')">删除</button>
      </footer>
    </div>
  </ModalFrame>
</template>

<style scoped>
.delete-dialog {
  display: flex;
  flex-direction: column;
  min-height: 0;
  max-height: calc(100vh - 24px);
}

.del-head {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 18px 24px 0;
  min-height: 44px;
}

.del-title {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.del-title :deep(svg) {
  color: #c0392b;
}

.del-title h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
  line-height: 24px;
  color: var(--ink, #1c2430);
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

.icon-btn:focus-visible,
.dbtn:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 2px;
}

.del-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 16px 24px 0;
  overscroll-behavior: contain;
}

.question {
  margin: 0;
  color: var(--ink, #1c2430);
  font-size: 14px;
  line-height: 22px;
  overflow-wrap: anywhere;
}

.warning {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin-top: 12px;
  padding: 9px 12px;
  border: 1px solid #f1d08a;
  border-radius: 8px;
  background: #fff6e8;
  color: var(--ink, #1c2430);
  font-size: 13px;
  line-height: 18px;
  overflow-wrap: anywhere;
}

.warning :deep(.conn-glyph) {
  margin-top: 1px;
  color: #b45309;
}

.del-foot {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  flex-wrap: wrap;
  padding: 22px 24px 24px;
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

.dbtn.danger {
  border: 1px solid #c0392b;
  background: #c0392b;
  color: #fff;
}

.dbtn.danger:hover {
  border-color: #a93226;
  background: #a93226;
}

@media (max-width: 560px) {
  .del-head {
    padding: 14px 16px 0;
  }

  .del-body {
    padding: 14px 16px 0;
  }

  .del-foot {
    padding: 16px 16px 16px;
  }

  .dbtn {
    padding: 0 14px;
    min-width: 72px;
  }
}
</style>
