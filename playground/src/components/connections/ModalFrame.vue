<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue';

const props = withDefaults(
  defineProps<{
    label: string;
    zIndex?: number;
    danger?: boolean;
  }>(),
  { zIndex: 30, danger: false },
);

const emit = defineEmits<{
  (event: 'cancel'): void;
}>();

const cardEl = ref<HTMLElement | null>(null);
let previousFocus: HTMLElement | null = null;

function focusables(): HTMLElement[] {
  const root = cardEl.value;
  if (!root) return [];
  return Array.from(
    root.querySelectorAll<HTMLElement>(
      'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])',
    ),
  ).filter((element) => element.tabIndex >= 0);
}

onMounted(() => {
  if (typeof document !== 'undefined' && document.activeElement instanceof HTMLElement) {
    previousFocus = document.activeElement;
  }
  nextTick(() => {
    const root = cardEl.value;
    if (!root) return;
    const preferred =
      root.querySelector<HTMLElement>('[data-autofocus]') ?? focusables()[0] ?? null;
    preferred?.focus({ preventScroll: true });
  });
});

function isFocusable(el: HTMLElement): boolean {
  if (!el.isConnected) return false;
  if (typeof document !== 'undefined' && (el === document.body || el === document.documentElement)) {
    return false;
  }
  if (el.closest('[inert]')) return false;
  if ('disabled' in el && (el as HTMLButtonElement | HTMLInputElement).disabled) return false;
  return true;
}

function restoreFocus(): void {
  const target = previousFocus;
  previousFocus = null;
  nextTick(() => {
    if (target && isFocusable(target)) {
      target.focus({ preventScroll: true });
      if (document.activeElement === target) return;
    }
    const cards = Array.from(
      document.querySelectorAll<HTMLElement>('.modal-layer .modal-card'),
    ).filter((card) => card.getClientRects().length > 0);
    const card = cards[cards.length - 1];
    if (!card) {
      document.querySelector<HTMLElement>('.rfm-shell')?.focus({ preventScroll: true });
      return;
    }
    const fallback =
      card.querySelector<HTMLElement>('[data-autofocus]:not([disabled])') ??
      Array.from(
        card.querySelectorAll<HTMLElement>(
          'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href]',
        ),
      )[0];
    fallback?.focus({ preventScroll: true });
  });
}

onBeforeUnmount(restoreFocus);

function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.preventDefault();
    event.stopPropagation();
    emit('cancel');
    return;
  }
  if (event.key !== 'Tab') return;
  const items = focusables();
  if (items.length === 0) {
    event.preventDefault();
    return;
  }
  const first = items[0];
  const last = items[items.length - 1];
  if (!first || !last) return;
  const active = document.activeElement;
  const inside = active instanceof Node && cardEl.value?.contains(active);
  if (event.shiftKey) {
    if (!inside || active === first) {
      event.preventDefault();
      last.focus();
    }
  } else if (!inside || active === last) {
    event.preventDefault();
    first.focus();
  }
  event.stopPropagation();
}
</script>

<template>
  <div
    class="modal-layer"
    :class="{ danger: props.danger }"
    :style="{ zIndex: props.zIndex }"
    @keydown="onKeydown"
  >
    <div
      ref="cardEl"
      class="modal-card"
      role="dialog"
      aria-modal="true"
      :aria-label="props.label"
    >
      <slot />
    </div>
  </div>
</template>

<style scoped>
.modal-layer {
  position: fixed;
  inset: 0;
  display: grid;
  place-items: center;
  padding: 12px;
  background: rgba(15, 23, 42, 0.24);
}

.modal-card {
  width: min(560px, calc(100vw - 24px));
  max-height: calc(100vh - 24px);
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: #fff;
  border: 1px solid #dce5ef;
  border-radius: 18px;
  box-shadow: 0 14px 55px rgba(23, 41, 67, 0.18);
  color: var(--ink, #1c2430);
  font-size: calc(var(--rfm-s, 14px) - 1px);
}

.modal-layer.danger .modal-card {
  border-color: #e8a5a0;
}

@media (max-width: 420px) {
  .modal-layer {
    padding: 8px;
  }

  .modal-card {
    width: calc(100vw - 16px);
    max-height: calc(100vh - 16px);
    border-radius: 14px;
  }
}
</style>
