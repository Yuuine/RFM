<script setup lang="ts">
import { computed } from 'vue'

type SegmentedValue = string | number

interface SegmentedOption {
  value: SegmentedValue
  label: string
}

const props = withDefaults(
  defineProps<{
    modelValue: SegmentedValue
    options: readonly SegmentedOption[]
    disabled?: boolean
    wide?: boolean
    ariaLabel?: string
  }>(),
  { disabled: false, wide: false, ariaLabel: '' },
)

const emit = defineEmits<{
  (event: 'update:modelValue', value: SegmentedValue): void
}>()

const activeIndex = computed(() => {
  const index = props.options.findIndex((option) => option.value === props.modelValue)
  return index < 0 ? 0 : index
})

const thumbStyle = computed(() => {
  const count = Math.max(1, props.options.length)
  return {
    width: `calc((100% - 4px) / ${count})`,
    transform: `translateX(${activeIndex.value * 100}%)`,
  }
})

function select(value: SegmentedValue): void {
  if (props.disabled || value === props.modelValue) return
  emit('update:modelValue', value)
}
</script>

<template>
  <div
    class="segmented"
    :class="{ 'is-disabled': disabled, 'is-wide': wide }"
    role="group"
    :aria-label="ariaLabel"
  >
    <span class="segmented-thumb" :style="thumbStyle" aria-hidden="true"></span>
    <button
      v-for="option in options"
      :key="String(option.value)"
      type="button"
      class="segmented-option"
      :class="{ 'is-active': option.value === modelValue }"
      :disabled="disabled"
      :aria-pressed="option.value === modelValue"
      :data-value="String(option.value)"
      @click="select(option.value)"
    >
      {{ option.label }}
    </button>
  </div>
</template>

<style scoped>
.segmented {
  position: relative;
  display: inline-flex;
  align-items: center;
  height: 30px;
  padding: 2px;
  border: 1px solid var(--line, #dce5ef);
  border-radius: 8px;
  background: #f2f6fb;
  font-size: 0.929em;
  line-height: 1;
  flex: none;
  max-width: 100%;
}

.segmented.is-wide {
  --seg-min: 58px;
}

.segmented-thumb {
  position: absolute;
  top: 2px;
  bottom: 2px;
  left: 2px;
  border-radius: 6px;
  background: #ffffff;
  box-shadow: 0 1px 2px rgba(24, 45, 72, 0.14);
  transition: transform 0.18s ease;
  pointer-events: none;
}

.segmented-option {
  position: relative;
  z-index: 1;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 24px;
  min-width: var(--seg-min, 44px);
  padding: 0 10px;
  border-radius: 6px;
  background: transparent;
  color: var(--mut, #647082);
  font-size: inherit;
  white-space: nowrap;
  cursor: pointer;
  transition: color 0.15s ease;
}

.segmented-option:hover:not(.is-active):not(:disabled) {
  color: var(--ink, #1c2430);
}

.segmented-option.is-active {
  color: var(--ink, #1c2430);
  font-weight: 500;
}

.segmented-option:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 0;
}

.segmented.is-disabled .segmented-option {
  color: var(--soft, #a3aebb);
  cursor: default;
}

.segmented.is-disabled .segmented-thumb {
  opacity: 0.55;
}

@media (prefers-reduced-motion: reduce) {
  .segmented-thumb,
  .segmented-option {
    transition: none;
  }
}

@media (max-width: 548px) {
  .segmented-option {
    min-width: 38px;
    padding: 0 8px;
  }

  .segmented.is-wide {
    --seg-min: 52px;
  }
}
</style>
