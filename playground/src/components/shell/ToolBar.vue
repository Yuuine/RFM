<script setup lang="ts">
import Icon from '../Icon.vue';

defineProps<{
  selectedCount: number;
  hidden: boolean;
  info: boolean;
  disabled: boolean;
}>();

const emit = defineEmits<{
  (e: 'newMenu', event: MouseEvent): void;
  (e: 'uploadMenu', event: MouseEvent): void;
  (e: 'paste'): void;
  (e: 'download'): void;
  (e: 'rename'): void;
  (e: 'copy'): void;
  (e: 'delete'): void;
  (e: 'toggleHidden'): void;
  (e: 'viewMenu', event: MouseEvent): void;
  (e: 'toggleInfo'): void;
}>();
</script>

<template>
  <div class="toolbar" role="toolbar" aria-label="文件操作">
    <button
      class="sbtn is-primary new-btn"
      data-menu-trigger="new"
      title="新建文件或文件夹"
      :disabled="disabled"
      @click="emit('newMenu', $event)"
    >
      <Icon name="plus" :size="17" />
      <span>新建</span>
      <Icon name="chev" :size="13" />
    </button>
    <button
      class="sbtn"
      data-menu-trigger="upload"
      title="上传  Ctrl+U"
      :disabled="disabled"
      @click="emit('uploadMenu', $event)"
    >
      <Icon name="upload" :size="17" />
      <span>上传</span>
      <Icon name="chev" :size="13" />
    </button>
    <button
      class="sbtn paste-btn"
      data-tool="paste"
      title="粘贴上传（模拟）  Ctrl+V"
      :disabled="disabled"
      @click="emit('paste')"
    >
      <Icon name="paste" :size="17" />
      <span class="paste-label">粘贴</span>
    </button>
    <button
      class="sbtn"
      title="下载  Ctrl+D"
      :disabled="disabled || selectedCount === 0"
      @click="emit('download')"
    >
      <Icon name="download" :size="17" />
      <span class="narrow">下载</span>
    </button>
    <i class="split" />
    <button
      class="sbtn"
      data-tool="rename"
      title="重命名  F2"
      :disabled="disabled || selectedCount !== 1"
      @click="emit('rename')"
    >
      <Icon name="rename" :size="17" />
      <span class="optional">重命名</span>
    </button>
    <button
      class="sbtn is-icon"
      data-tool="copy"
      title="复制路径  Ctrl+Shift+C"
      aria-label="复制路径"
      :disabled="disabled || selectedCount === 0"
      @click="emit('copy')"
    >
      <Icon name="copy" :size="17" />
    </button>
    <button
      class="sbtn is-icon"
      data-tool="delete"
      title="删除  Delete"
      aria-label="删除"
      :disabled="disabled || selectedCount === 0"
      @click="emit('delete')"
    >
      <Icon name="trash" :size="17" />
    </button>

    <i class="spacer" />

    <button
      class="sbtn is-icon smallhide"
      :class="{ 'is-on': hidden }"
      title="显示隐藏文件"
      aria-label="显示隐藏文件"
      @click="emit('toggleHidden')"
    >
      <Icon name="eye" :size="17" />
    </button>
    <button
      class="sbtn"
      data-menu-trigger="view"
      title="列表密度与显示选项"
      @click="emit('viewMenu', $event)"
    >
      <Icon name="list" :size="17" />
      <span class="cutlabel">视图</span>
      <Icon name="chev" :size="13" />
    </button>
    <i class="split" />
    <button
      class="sbtn is-icon"
      :class="{ 'is-on': info }"
      title="详细信息"
      aria-label="详细信息"
      @click="emit('toggleInfo')"
    >
      <Icon name="detail" :size="17" />
    </button>
  </div>
</template>

<style scoped>
.toolbar {
  grid-column: 2;
  grid-row: 3;
  display: flex;
  gap: 3px;
  align-items: center;
  padding: 0 16px 3px 20px;
  min-width: 0;
  font-size: calc(var(--rfm-s) - 1px);
  color: #2f3e55;
}

.toolbar .sbtn:not(:disabled):not(.is-primary):not(.is-on) :deep(svg) {
  color: #44546b;
}

.toolbar .is-primary {
  margin-right: 5px;
}

@media (max-width: 1080px) {
  .toolbar {
    gap: 0;
    padding: 0 12px 3px 15px;
  }

  .toolbar .sbtn {
    padding-inline: 8px;
  }

  .toolbar .sbtn.is-icon {
    width: 31px;
  }
}

@media (max-width: 942px) {
  .toolbar .optional,
  .toolbar .cutlabel {
    display: none;
  }
}

@media (max-width: 818px) {
  .toolbar .split {
    margin: 0 4px;
  }

  .toolbar .sbtn {
    padding-inline: 7px;
  }

  .toolbar .is-primary {
    margin-right: 2px;
  }

  .toolbar .sbtn.is-icon {
    width: 29px;
  }
}

@media (max-width: 712px) {
  .toolbar {
    padding-inline: 10px;
  }
}

@media (max-width: 548px) {
  .toolbar {
    padding: 0 7px 4px;
    gap: 1px;
  }

  .toolbar .sbtn {
    padding-inline: 6px;
    gap: 5px;
  }

  .toolbar .smallhide,
  .toolbar [data-tool='rename'],
  .toolbar [data-tool='copy'],
  .toolbar [data-tool='delete'] {
    display: none;
  }

  .toolbar .narrow,
  .toolbar .paste-label,
  .toolbar [data-menu-trigger='view'] span {
    display: none;
  }

  .toolbar .paste-btn {
    width: 29px;
    padding: 0;
    gap: 0;
  }
}

@media (max-width: 390px) {
  .toolbar .sbtn.is-icon {
    width: 25px;
  }

  .toolbar .paste-btn {
    width: 25px;
  }
}

@media (max-width: 360px) {
  .toolbar {
    padding: 0 4px 4px;
    gap: 0;
  }

  .toolbar .sbtn {
    padding-inline: 5px;
    gap: 4px;
  }

  .toolbar .sbtn.is-icon,
  .toolbar .paste-btn {
    width: 24px;
  }

  .toolbar .split {
    display: none;
  }
}
</style>
