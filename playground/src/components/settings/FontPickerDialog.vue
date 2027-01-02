<script setup lang="ts">
import { computed } from 'vue'
import Icon from '../Icon.vue'
import SettingsModal from './SettingsModal.vue'
import {
  FONT_PREVIEW_TEXT,
  MONO_FONT_PRESETS,
  UI_FONT_PRESETS,
} from './settingsData'

const props = defineProps<{
  kind: 'ui' | 'mono'
  current: string
}>()

const emit = defineEmits<{
  (event: 'select', value: string): void
  (event: 'close'): void
}>()

const title = computed(() => (props.kind === 'ui' ? '选择界面字体' : '选择等宽字体'))
const subtitle = computed(() =>
  props.kind === 'ui' ? '用于菜单、按钮和文件列表' : '用于日志、路径和代码块',
)
const presets = computed<readonly string[]>(() =>
  props.kind === 'ui' ? UI_FONT_PRESETS : MONO_FONT_PRESETS,
)

function stackFor(family: string): string {
  const fallback =
    props.kind === 'ui'
      ? 'var(--rfm-font-sans, "Segoe UI", "Microsoft YaHei UI", sans-serif)'
      : 'var(--rfm-mono, "Cascadia Mono", Consolas, monospace)'
  return family ? `${family}, ${fallback}` : fallback
}

function choose(family: string): void {
  emit('select', family)
}
</script>

<template>
  <SettingsModal :title="title" :subtitle="subtitle" @close="emit('close')">
    <div class="font-picker-list" role="listbox" :aria-label="title">
      <button
        type="button"
        class="font-option"
        :class="{ 'is-selected': current === '' }"
        role="option"
        :aria-selected="current === ''"
        data-font="__default__"
        @click="choose('')"
      >
        <span class="font-option-name" :style="{ fontFamily: stackFor('') }">
          <span>默认</span>
          <span class="font-option-hint">跟随系统</span>
        </span>
        <span class="font-option-preview" :style="{ fontFamily: stackFor('') }">
          {{ FONT_PREVIEW_TEXT }}
        </span>
        <Icon v-if="current === ''" name="check" :size="14" class="font-check" />
      </button>
      <button
        v-for="family in presets"
        :key="family"
        type="button"
        class="font-option"
        :class="{ 'is-selected': current === family }"
        role="option"
        :aria-selected="current === family"
        :data-font="family"
        @click="choose(family)"
      >
        <span class="font-option-name" :style="{ fontFamily: stackFor(family) }">
          <span>{{ family }}</span>
        </span>
        <span class="font-option-preview" :style="{ fontFamily: stackFor(family) }">
          {{ FONT_PREVIEW_TEXT }}
        </span>
        <Icon v-if="current === family" name="check" :size="14" class="font-check" />
      </button>
    </div>
  </SettingsModal>
</template>

<style scoped>
.font-picker-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.font-option {
  display: flex;
  align-items: center;
  gap: 12px;
  width: 100%;
  min-height: 44px;
  padding: 8px 12px;
  border-radius: 10px;
  background: transparent;
  color: var(--ink, #1c2430);
  text-align: left;
  cursor: pointer;
  transition: background 0.15s ease;
}

.font-option:hover {
  background: #f5f7fa;
}

.font-option.is-selected {
  background: #f0f4f9;
}

.font-option:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: -2px;
}

.font-option-name {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex: none;
  font-size: 1em;
  color: var(--ink, #1c2430);
  white-space: nowrap;
}

.font-option.is-selected .font-option-name {
  font-weight: 500;
}

.font-option-hint {
  font-size: 0.786em;
  font-weight: 400;
  color: var(--mut, #647082);
}

.font-option-preview {
  flex: 1;
  min-width: 0;
  text-align: right;
  font-size: 0.964em;
  color: var(--mut, #647082);
  overflow-wrap: anywhere;
}

.font-check {
  color: var(--blue, #1676d2);
  flex: none;
}

@media (max-width: 548px) {
  .font-option {
    flex-wrap: wrap;
    row-gap: 4px;
  }

  .font-option-preview {
    flex-basis: 100%;
    text-align: left;
  }
}

@media (prefers-reduced-motion: reduce) {
  .font-option {
    transition: none;
  }
}
</style>
