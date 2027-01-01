<script setup lang="ts">
import { nextTick, onMounted, reactive, ref } from 'vue';
import Icon from '../Icon.vue';
import type { DialogModel } from '../../shell/dialogs';

const props = defineProps<{
  model: DialogModel;
  error: string;
}>();

const emit = defineEmits<{
  (e: 'confirm', value: string, options: Record<string, boolean>): void;
  (e: 'cancel'): void;
}>();

const value = ref(props.model.input?.initial ?? '');
const checked = reactive<Record<string, boolean>>({});
for (const option of props.model.options) checked[option.key] = option.checked;
const cardEl = ref<HTMLFormElement | null>(null);
const inputEl = ref<HTMLInputElement | null>(null);

onMounted(() => {
  nextTick(() => {
    const input = inputEl.value;
    if (input) {
      input.focus();
      input.select();
      return;
    }
    const first = cardEl.value?.querySelector<HTMLElement>('button');
    first?.focus();
  });
});

function submit(): void {
  emit('confirm', value.value, { ...checked });
}

function selectAll(event: FocusEvent): void {
  const target = event.target;
  if (target instanceof HTMLInputElement) target.select();
}

function trapTab(event: KeyboardEvent): void {
  if (event.key !== 'Tab') return;
  const root = cardEl.value;
  if (!root) return;
  const focusables = Array.from(root.querySelectorAll<HTMLElement>('input, button')).filter(
    (el) => !el.hasAttribute('disabled'),
  );
  const first = focusables[0];
  const last = focusables[focusables.length - 1];
  if (!first || !last) return;
  const active = document.activeElement;
  if (event.shiftKey) {
    if (active === first) {
      event.preventDefault();
      last.focus();
    }
  } else if (active === last) {
    event.preventDefault();
    first.focus();
  }
}
</script>

<template>
  <div class="modal-layer">
    <form
      ref="cardEl"
      class="dialog"
      role="dialog"
      aria-modal="true"
      :aria-label="model.title"
      @submit.prevent="submit"
      @keydown="trapTab"
    >
      <h2>
        <Icon :name="model.icon" :size="20" />
        <span>{{ model.title }}</span>
      </h2>
      <p v-if="model.context">{{ model.context }}</p>

      <template v-if="model.kind === 'console'">
        <div class="console">
          <span>demo@{{ model.server }}</span>:<b>{{ model.consolePath }}</b>$ ▍
        </div>
        <p class="note">{{ model.description }}</p>
        <label v-for="option in model.options" :key="option.key" class="option-row">
          <input
            v-model="checked[option.key]"
            type="checkbox"
            :aria-label="option.label"
          />
          <span>{{ option.label }}</span>
        </label>
      </template>

      <template v-else-if="model.kind === 'copy'">
        <p class="note">{{ model.description }}</p>
        <input
          ref="inputEl"
          class="copy-input"
          :value="model.input?.initial ?? ''"
          readonly
          aria-label="复制路径"
          @focus="selectAll"
        />
      </template>

      <template v-else>
        <p v-if="model.description" class="note">{{ model.description }}</p>
        <p v-if="model.warning" class="dialog-warning">{{ model.warning }}</p>
        <p v-if="model.listText" class="list-text">{{ model.listText }}</p>
        <input
          v-if="model.input"
          ref="inputEl"
          v-model="value"
          data-field="name"
          :readonly="model.input?.readonly === true"
          :aria-label="model.title"
          autocomplete="off"
          spellcheck="false"
        />
      </template>

      <div class="error" role="alert">{{ error }}</div>

      <div class="actions">
        <button v-if="model.showCancel" type="button" class="sbtn is-outline" @click="emit('cancel')">
          取消
        </button>
        <button type="submit" class="sbtn is-primary" :class="{ delete: model.danger }">
          {{ model.confirmLabel }}
        </button>
      </div>
    </form>
  </div>
</template>

<style scoped>
.modal-layer {
  position: absolute;
  inset: 0;
  z-index: 13;
  display: grid;
  place-items: center;
  background: #12274530;
}

.dialog {
  padding: 22px;
  background: #fff;
  border: 1px solid #dce2ed;
  border-radius: 14px;
  width: min(412px, 94%);
  box-shadow: 0 14px 55px #1729432e;
  color: var(--ink, #1b2639);
  overflow-wrap: anywhere;
  font-size: calc(var(--rfm-s) - 1px);
}

.dialog h2 {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 12px;
  font-size: calc(var(--rfm-s) + 2px);
  font-weight: 600;
}

.dialog h2 :deep(svg) {
  color: #34465f;
}

.dialog p {
  color: #627085;
  line-height: 1.7;
  max-height: 8em;
  overflow: auto;
}

.dialog input {
  width: 100%;
  height: 36px;
  margin-top: 14px;
  padding: 0 10px;
  border: 1px solid #d4dce8;
  border-radius: 6px;
  user-select: text;
}

.dialog input:focus {
  border-color: #4082ee;
  box-shadow: 0 0 0 2px #dceaff;
}

.list-text {
  margin-top: 12px;
}

.dialog-warning {
  margin-top: 10px;
  padding: 8px 10px;
  border-radius: 8px;
  background: #fff7e6;
  border: 1px solid #f1d08a;
  color: #8a5a12;
  font-size: calc(var(--rfm-s) - 2px);
  line-height: 1.6;
}

.option-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 12px;
  font-size: calc(var(--rfm-s) - 1px);
  color: #34465f;
  cursor: pointer;
  user-select: none;
}

.option-row input[type='checkbox'] {
  width: 15px;
  height: 15px;
  margin: 0;
  padding: 0;
  border: 0;
  flex: none;
  accent-color: var(--blue, #2164eb);
}

.console {
  margin: 13px 0;
  padding: 16px;
  background: #15233a;
  border-radius: 8px;
  color: #edf3ff;
  font: 13px/1.9 Consolas, monospace;
  user-select: text;
  max-height: 12em;
  overflow: auto;
}

.console span {
  color: #83e4c4;
}

.console b {
  color: #91bdff;
}

.error {
  color: #be2e3d;
  padding-top: 8px;
}

.actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 20px;
}

.actions .sbtn {
  min-width: 72px;
  height: 36px;
}

.actions .delete {
  background: #d23b4a;
  color: #fff;
}

.actions .delete:hover {
  background: #bf2f3f;
  color: #fff;
}
</style>
