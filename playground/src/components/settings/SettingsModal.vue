<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import Icon from '../Icon.vue'

withDefaults(
  defineProps<{
    title: string
    subtitle?: string
  }>(),
  { subtitle: '' },
)

const emit = defineEmits<{
  (event: 'close'): void
}>()

const cardRef = ref<HTMLElement | null>(null)
let previousFocus: HTMLElement | null = null

function close(): void {
  emit('close')
}

function onBackdropKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    close()
    return
  }
  if (event.key !== 'Tab') return
  const root = cardRef.value
  if (!root || typeof root.querySelectorAll !== 'function') return
  const focusables = Array.from(
    root.querySelectorAll<HTMLElement>('button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'),
  )
  if (focusables.length === 0) {
    event.preventDefault()
    return
  }
  const first = focusables[0]
  const last = focusables[focusables.length - 1]
  const active = typeof document !== 'undefined' ? document.activeElement : null
  if (event.shiftKey && (active === first || active === root)) {
    event.preventDefault()
    last?.focus?.()
  } else if (!event.shiftKey && active === last) {
    event.preventDefault()
    first?.focus?.()
  }
}

onMounted(() => {
  if (typeof document !== 'undefined' && document.activeElement instanceof HTMLElement) {
    previousFocus = document.activeElement
  }
  void nextTick(() => {
    const card = cardRef.value
    if (card && typeof card.focus === 'function') card.focus()
  })
})

onBeforeUnmount(() => {
  previousFocus?.focus?.()
})
</script>

<template>
  <div
    class="settings-modal-backdrop"
    @click.self="close"
    @keydown.stop="onBackdropKeydown"
  >
    <div
      ref="cardRef"
      class="settings-modal-card"
      role="dialog"
      aria-modal="true"
      :aria-label="title"
      tabindex="-1"
    >
      <header class="settings-modal-header">
        <div class="settings-modal-heading">
          <h2 class="settings-modal-title">{{ title }}</h2>
          <p v-if="subtitle" class="settings-modal-subtitle">{{ subtitle }}</p>
        </div>
        <button type="button" class="settings-modal-close" aria-label="关闭" @click="close">
          <Icon name="close" :size="14" />
        </button>
      </header>
      <div class="settings-modal-body">
        <slot />
      </div>
      <footer class="settings-modal-footer">
        <button type="button" class="modal-btn" data-action="modal-close" @click="close">关闭</button>
      </footer>
    </div>
  </div>
</template>

<style scoped>
.settings-modal-backdrop {
  position: absolute;
  inset: 0;
  z-index: 80;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 16px;
  overflow: hidden;
  background: rgba(15, 23, 42, 0.32);
  animation: settings-modal-fade 0.14s ease;
}

.settings-modal-card {
  width: min(560px, 100%);
  max-height: min(82vh, 640px);
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: #ffffff;
  border: 1px solid #dce2ed;
  border-radius: 14px;
  box-shadow: 0 14px 55px rgba(23, 41, 67, 0.18);
  color: var(--ink, #1c2430);
  font-family: var(--rfm-font-sans, "Segoe UI", "Microsoft YaHei UI", sans-serif);
  font-size: var(--rfm-s, var(--s, 14px));
  line-height: 1.45;
  outline: none;
  box-sizing: border-box;
}

.settings-modal-card *,
.settings-modal-card *::before,
.settings-modal-card *::after {
  box-sizing: border-box;
}

.settings-modal-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 16px;
  padding: 20px 24px 12px;
  flex: none;
}

.settings-modal-heading {
  min-width: 0;
}

.settings-modal-title {
  margin: 0;
  font-size: 1.286em;
  font-weight: 700;
  line-height: 1.35;
  color: var(--ink, #1c2430);
}

.settings-modal-subtitle {
  margin: 3px 0 0;
  font-size: 0.893em;
  line-height: 1.4;
  color: var(--mut, #647082);
  overflow-wrap: anywhere;
}

.settings-modal-close {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  flex: none;
  border-radius: 8px;
  color: var(--mut, #647082);
  background: transparent;
  cursor: pointer;
  transition: background 0.15s ease, color 0.15s ease;
}

.settings-modal-close:hover {
  background: #f0f0f0;
  color: var(--ink, #1c2430);
}

.settings-modal-close:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 1px;
}

.settings-modal-body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 4px 24px 16px;
}

.settings-modal-footer {
  display: flex;
  justify-content: flex-end;
  padding: 8px 24px 16px;
  flex: none;
}

.modal-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 32px;
  padding: 0 14px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 8px;
  background: #ffffff;
  color: var(--ink, #1c2430);
  font-size: 0.929em;
  font-weight: 500;
  cursor: pointer;
  transition: background 0.15s ease, border-color 0.15s ease;
}

.modal-btn:hover {
  background: #f2f7fc;
}

.modal-btn:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 1px;
}

@keyframes settings-modal-fade {
  from {
    opacity: 0;
  }
  to {
    opacity: 1;
  }
}

@media (max-width: 548px) {
  .settings-modal-backdrop {
    padding: 10px;
  }

  .settings-modal-header {
    padding: 16px 16px 10px;
  }

  .settings-modal-body {
    padding: 4px 16px 12px;
  }

  .settings-modal-footer {
    padding: 8px 16px 14px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .settings-modal-backdrop {
    animation: none;
  }

  .settings-modal-close,
  .modal-btn {
    transition: none;
  }
}
</style>
