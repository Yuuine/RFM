<script setup lang="ts">
import { nextTick, onMounted, reactive, ref, watch } from 'vue';
import Icon from '../Icon.vue';
import type { MenuItem } from '../../shell/menus';

const props = defineProps<{
  items: MenuItem[];
  x: number;
  y: number;
  appWidth: number;
  appHeight: number;
}>();

const emit = defineEmits<{
  (e: 'select', item: MenuItem, event: MouseEvent): void;
}>();

const menuEl = ref<HTMLElement | null>(null);
const pos = reactive({ left: props.x, top: props.y });

function adjust(): void {
  const el = menuEl.value;
  if (!el) return;
  const width = el.offsetWidth;
  const height = el.offsetHeight;
  const widthLimit = props.appWidth > 0 ? props.appWidth : window.innerWidth;
  const heightLimit = props.appHeight > 0 ? props.appHeight : window.innerHeight;
  const maxLeft = Math.max(5, widthLimit - width - 7);
  const left = Math.max(5, Math.min(props.x, maxLeft));
  let top = props.y;
  if (top + height > heightLimit - 6) top = Math.max(5, props.y - height - 12);
  top = Math.max(5, Math.min(top, Math.max(5, heightLimit - height - 6)));
  pos.left = left;
  pos.top = top;
}

onMounted(() => {
  adjust();
});

watch(
  () => [props.x, props.y, props.items],
  () => {
    nextTick(adjust);
  },
);
</script>

<template>
  <div
    ref="menuEl"
    class="shell-menu"
    role="menu"
    :style="{ left: pos.left + 'px', top: pos.top + 'px' }"
    @click.stop
    @contextmenu.prevent
  >
    <template v-for="(item, index) in items" :key="index">
      <div v-if="item.kind === 'divider'" class="menu-divider" role="separator" />
      <div v-else-if="item.kind === 'section'" class="menu-section">{{ item.label }}</div>
      <button
        v-else
        class="sbtn menu-item"
        :class="{ 'is-on': item.checked, 'is-danger': item.danger }"
        :disabled="item.disabled"
        role="menuitem"
        @click="emit('select', item, $event)"
      >
        <span class="menu-col-icon">
          <Icon v-if="item.icon" :name="item.icon" :size="16" />
        </span>
        <span class="cut menu-col-label">{{ item.label }}</span>
        <span class="menu-col-tail">
          <template v-if="item.hint">{{ item.hint }}</template>
          <Icon v-else-if="item.checked" name="check" :size="16" class="menu-check" />
        </span>
      </button>
    </template>
  </div>
</template>

<style scoped>
.shell-menu {
  position: absolute;
  z-index: 11;
  min-width: 204px;
  max-height: calc(100% - 20px);
  overflow: auto;
  padding: 5px;
  background: #fff;
  border: 1px solid #dfe5ed;
  border-radius: 10px;
  box-shadow: 0 6px 23px #273d6224, 0 2px 6px #243c5c0a;
  font-size: calc(var(--rfm-s) - 1px);
}

.menu-item {
  display: grid;
  grid-template-columns: 18px minmax(0, 1fr) auto;
  align-items: center;
  column-gap: 10px;
  width: 100%;
  height: 34px;
  padding: 0 11px;
  border-radius: 6px;
  text-align: left;
}

.menu-col-icon {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  color: #44546b;
}

.menu-item.is-on .menu-col-icon {
  color: #185de0;
}

.menu-item.is-danger .menu-col-icon {
  color: #cf3445;
}

.menu-col-label {
  text-align: left;
  min-width: 0;
}

.menu-col-tail {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  justify-self: end;
  min-width: 16px;
  gap: 6px;
  white-space: nowrap;
  color: var(--soft, #8490a3);
  font-size: calc(var(--rfm-s) - 2px);
}

.menu-item.is-danger .menu-col-tail {
  color: inherit;
}

.menu-check {
  color: #185de0;
}

.menu-divider {
  height: 1px;
  background: var(--line, #e4e8ef);
  margin: 4px 6px;
}

.menu-section {
  display: flex;
  align-items: center;
  height: 27px;
  padding: 0 11px 0 39px;
  font-size: calc(var(--rfm-s) - 2px);
  font-weight: 500;
  letter-spacing: 0.25px;
  color: #758299;
}
</style>
