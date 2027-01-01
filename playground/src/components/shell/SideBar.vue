<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import FileIcon from '../FileIcon.vue';
import Icon from '../Icon.vue';
import { HOME } from '../../model/files';
import { baseName } from '../../shell/paths';

const props = defineProps<{
  cwd: string;
  pins: string[];
  server: string;
  online: boolean;
}>();

const emit = defineEmits<{
  (e: 'go', path: string): void;
  (e: 'unpin', path: string): void;
  (e: 'addPin', event: MouseEvent): void;
  (e: 'manage'): void;
  (e: 'switchServer'): void;
  (e: 'disconnect'): void;
  (e: 'reconnect'): void;
  (e: 'reorderPins', from: number, to: number): void;
  (e: 'closeSide'): void;
}>();

const home = HOME;
const pinItems = computed(() => props.pins.map((path) => ({ path, label: baseName(path) })));

const connOpen = ref(false);
const connWrap = ref<HTMLElement | null>(null);
const connButton = ref<HTMLButtonElement | null>(null);
const connMenu = ref<HTMLElement | null>(null);
const connLabel = computed(
  () => `${props.online ? '已连接' : '已断开'} · ${props.server || '未连接'}`,
);

function menuItems(): HTMLButtonElement[] {
  return Array.from(
    connMenu.value?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? [],
  );
}

function closeConnMenu(focusTrigger = false): void {
  if (!connOpen.value) return;
  connOpen.value = false;
  if (focusTrigger) {
    nextTick(() => connButton.value?.focus({ preventScroll: true }));
  }
}

function openConnMenu(which: 'first' | 'last' = 'first'): void {
  connOpen.value = true;
  nextTick(() => {
    const items = menuItems();
    if (!items.length) return;
    const target = which === 'last' ? items[items.length - 1] : items[0];
    target?.focus({ preventScroll: true });
  });
}

function toggleConnMenu(): void {
  if (connOpen.value) closeConnMenu(false);
  else openConnMenu();
}

function choose(action: 'switch' | 'manage' | 'disconnect' | 'reconnect'): void {
  closeConnMenu(true);
  if (action === 'switch') emit('switchServer');
  else if (action === 'manage') emit('manage');
  else if (action === 'disconnect') emit('disconnect');
  else emit('reconnect');
}

function onTriggerKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && connOpen.value) {
    event.preventDefault();
    event.stopPropagation();
    closeConnMenu(true);
    return;
  }
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault();
    event.stopPropagation();
    if (!connOpen.value) openConnMenu(event.key === 'ArrowUp' ? 'last' : 'first');
    else {
      const items = menuItems();
      if (!items.length) return;
      const target = event.key === 'ArrowUp' ? items[items.length - 1] : items[0];
      target?.focus({ preventScroll: true });
    }
  }
}

function onMenuKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.preventDefault();
    event.stopPropagation();
    closeConnMenu(true);
    return;
  }
  if (event.key === 'Tab') {
    event.preventDefault();
    event.stopPropagation();
    closeConnMenu(true);
    return;
  }
  const items = menuItems();
  if (!items.length) return;
  const active = document.activeElement;
  const current = active instanceof HTMLButtonElement ? items.indexOf(active) : -1;
  let next = -1;
  if (event.key === 'ArrowDown') next = current < 0 ? 0 : (current + 1) % items.length;
  else if (event.key === 'ArrowUp') {
    next = current < 0 ? items.length - 1 : (current - 1 + items.length) % items.length;
  } else if (event.key === 'Home') next = 0;
  else if (event.key === 'End') next = items.length - 1;
  if (next >= 0) {
    event.preventDefault();
    event.stopPropagation();
    items[next]?.focus({ preventScroll: true });
  }
}

function onDocumentPointerDown(event: PointerEvent): void {
  if (!connOpen.value) return;
  const wrap = connWrap.value;
  if (wrap && event.target instanceof Node && wrap.contains(event.target)) return;
  closeConnMenu(false);
}

watch(
  () => [props.server, props.online] as const,
  () => closeConnMenu(false),
);

onMounted(() => {
  document.addEventListener('pointerdown', onDocumentPointerDown, true);
});

onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', onDocumentPointerDown, true);
});

const dragIndex = ref<number | null>(null);
const overIndex = ref<number | null>(null);

function onPinDragStart(event: DragEvent, index: number): void {
  const target = event.target instanceof Element ? event.target : null;
  if (target?.closest('.unpin')) {
    event.preventDefault();
    return;
  }
  dragIndex.value = index;
  overIndex.value = null;
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData('text/plain', String(index));
  }
}

function onPinDragOver(index: number): void {
  if (dragIndex.value === null) return;
  overIndex.value = index;
}

function onPinDragLeave(index: number): void {
  if (overIndex.value === index) overIndex.value = null;
}

function onPinDrop(index: number): void {
  const from = dragIndex.value;
  dragIndex.value = null;
  overIndex.value = null;
  if (from !== null && from !== index) emit('reorderPins', from, index);
}

function onPinDragEnd(): void {
  dragIndex.value = null;
  overIndex.value = null;
}
</script>

<template>
  <aside class="side" aria-label="连接、位置与快捷访问">
    <button
      class="sbtn is-icon side-close"
      title="关闭侧边栏"
      aria-label="关闭侧边栏"
      @click="emit('closeSide')"
    >
      <Icon name="close" :size="16" />
    </button>

    <div ref="connWrap" class="conn-wrap">
      <button
        ref="connButton"
        type="button"
        class="sbtn conn-trigger"
        :class="{ off: !online, open: connOpen }"
        :title="connLabel"
        :aria-label="connLabel"
        aria-haspopup="menu"
        :aria-expanded="connOpen"
        @click="toggleConnMenu"
        @keydown="onTriggerKeydown"
      >
        <span class="conn-dot" :class="{ off: !online }" aria-hidden="true" />
        <span class="cut conn-text">{{ connLabel }}</span>
        <Icon name="chev" :size="14" class="conn-chev" />
      </button>
      <div
        v-if="connOpen"
        ref="connMenu"
        class="conn-menu"
        role="menu"
        aria-label="连接操作"
        @keydown="onMenuKeydown"
      >
        <button
          type="button"
          class="sbtn conn-item"
          role="menuitem"
          @click="choose('switch')"
        >
          <Icon name="swap" :size="16" />
          <span>切换连接</span>
        </button>
        <button
          type="button"
          class="sbtn conn-item"
          role="menuitem"
          @click="choose('manage')"
        >
          <Icon name="settings" :size="16" />
          <span>管理连接</span>
        </button>
        <div class="conn-sep" role="separator" />
        <button
          v-if="online"
          type="button"
          class="sbtn conn-item danger"
          role="menuitem"
          title="断开连接（模拟）"
          @click="choose('disconnect')"
        >
          <Icon name="cloud" :size="16" />
          <span>断开连接</span>
        </button>
        <button
          v-else
          type="button"
          class="sbtn conn-item reconnect"
          role="menuitem"
          @click="choose('reconnect')"
        >
          <Icon name="refresh" :size="16" />
          <span>重新连接</span>
        </button>
      </div>
    </div>

    <div class="section">远程位置</div>
    <button
      class="sbtn item"
      :class="{ 'is-on': cwd === home }"
      :title="home"
      @click="emit('go', home)"
    >
      <Icon name="home" :size="18" />
      <span class="cut">主目录</span>
    </button>
    <button
      class="sbtn item"
      :class="{ 'is-on': cwd === '/' }"
      title="/"
      @click="emit('go', '/')"
    >
      <Icon name="disk" :size="18" />
      <span class="cut">根目录</span>
    </button>

    <div class="rule" />

    <div class="section">
      快捷访问
      <button
        class="sbtn is-icon pin-add"
        data-menu-trigger="choosePin"
        title="添加快捷访问"
        aria-label="添加快捷访问"
        @click="emit('addPin', $event)"
      >
        <Icon name="plus" :size="15" />
      </button>
    </div>

    <div class="pins">
      <div
        v-for="(p, index) in pinItems"
        :key="p.path"
        class="item pin-item"
        :class="{
          'is-on': cwd === p.path,
          dragging: dragIndex === index,
          'drag-over': overIndex === index && dragIndex !== index,
        }"
        role="button"
        tabindex="0"
        :title="p.path + '（可拖动排序）'"
        draggable="true"
        @dragstart="onPinDragStart($event, index)"
        @dragover.prevent="onPinDragOver(index)"
        @dragleave="onPinDragLeave(index)"
        @drop.prevent="onPinDrop(index)"
        @dragend="onPinDragEnd"
        @click="emit('go', p.path)"
        @keydown.enter.prevent="emit('go', p.path)"
        @keydown.space.prevent="emit('go', p.path)"
      >
        <FileIcon :name="p.label" :dir="true" :size="18" />
        <span class="cut">{{ p.label }}</span>
        <span class="pin-grip" aria-hidden="true"><Icon name="dots" :size="14" /></span>
        <button
          class="sbtn is-icon unpin"
          title="取消固定"
          aria-label="取消固定"
          draggable="false"
          @click.stop="emit('unpin', p.path)"
        >
          <Icon name="close" :size="14" />
        </button>
      </div>
    </div>

    <div class="active-job">
      <slot name="job" />
    </div>
  </aside>
</template>

<style scoped>
.side {
  position: relative;
  grid-column: 1;
  grid-row: 2 / 6;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: #f5f8fc;
  border-right: 1px solid #d6e0ec;
  padding: 0 12px;
  overflow: hidden;
}

.side-close {
  display: none;
  position: absolute;
  top: 5px;
  right: 8px;
  z-index: 2;
  width: 26px;
  height: 26px;
  color: #5c6b80;
}

.section {
  display: flex;
  align-items: center;
  height: 35px;
  margin-top: 9px;
  flex-shrink: 0;
  padding: 0 9px 0 11px;
  font-size: calc(var(--rfm-s) - 2px);
  font-weight: 500;
  letter-spacing: 0.25px;
  color: #758299;
}

.conn-wrap {
  position: relative;
  flex: none;
  margin: 12px 2px 4px;
}

.conn-trigger {
  width: 100%;
  height: 34px;
  min-width: 0;
  justify-content: flex-start;
  gap: 8px;
  padding: 0 10px 0 12px;
  border: 1px solid #d9e2ef;
  border-radius: 17px;
  background: #fff;
  color: #334158;
  font-size: calc(var(--rfm-s) - 1px);
  font-weight: 500;
  text-align: left;
  white-space: nowrap;
}

.conn-trigger:hover {
  border-color: #aac9fd;
  background: #f1f6ff;
  color: #1b4fb8;
}

.conn-trigger.open {
  border-color: #4082ee;
  background: #fff;
}

.conn-trigger:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 1px;
}

.conn-trigger.off {
  border-color: #f0d3d7;
  background: #fffafa;
  color: #9b3340;
}

.conn-trigger.off:hover {
  border-color: #e8b9c0;
  background: #fff4f5;
  color: #a12b3a;
}

.conn-text {
  flex: 1;
  min-width: 0;
  font-weight: 500;
  text-align: left;
}

.conn-chev {
  flex: none;
  color: #7b899d;
  transition: transform 0.15s ease;
}

.conn-trigger.open .conn-chev {
  transform: rotate(180deg);
}

.conn-trigger.off .conn-chev {
  color: #b9848c;
}

.conn-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  flex: none;
  background: #16ac73;
  box-shadow: 0 0 0 1px #159e6814;
}

.conn-dot.off {
  background: #cf3445;
  box-shadow: 0 0 0 1px #cf344514;
}

.conn-menu {
  position: absolute;
  z-index: 30;
  left: 0;
  right: 0;
  top: calc(100% + 6px);
  display: flex;
  flex-direction: column;
  gap: 1px;
  padding: 5px;
  border: 1px solid #dfe5ed;
  border-radius: 10px;
  background: #fff;
  box-shadow: 0 8px 24px #273d6224, 0 2px 6px #243c5c0a;
}

.conn-item {
  width: 100%;
  height: 34px;
  padding: 0 10px;
  gap: 10px;
  justify-content: flex-start;
  text-align: left;
  border-radius: 7px;
  color: #334158;
  font-size: calc(var(--rfm-s) - 1px);
  font-weight: 400;
  white-space: nowrap;
}

.conn-item:hover,
.conn-item:focus-visible {
  background: #eef4fd;
  color: #185de0;
}

.conn-item:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: -2px;
}

.conn-item :deep(svg) {
  flex: none;
  color: #6c7a8f;
}

.conn-item:hover :deep(svg),
.conn-item:focus-visible :deep(svg) {
  color: inherit;
}

.conn-item.danger:hover,
.conn-item.danger:focus-visible {
  background: #fdf0f2;
  color: #b02a3a;
}

.conn-item.reconnect {
  color: var(--blue, #2164eb);
  font-weight: 500;
}

.conn-item.reconnect :deep(svg) {
  color: inherit;
}

.conn-item.reconnect:hover,
.conn-item.reconnect:focus-visible {
  background: #eaf2ff;
  color: #1850c0;
}

.conn-sep {
  flex: none;
  height: 1px;
  margin: 4px 6px;
  background: #e7ecf3;
}

.pin-add {
  margin-left: auto;
  width: 22px;
  height: 22px;
  color: #5c6b80;
}

.pin-add:hover {
  background: #e4e9f1;
}

.item {
  display: flex;
  align-items: center;
  width: 100%;
  height: 36px;
  padding: 0 6px 0 11px;
  gap: 11px;
  margin-bottom: 3px;
  border-radius: 7px;
  min-width: 0;
  flex-shrink: 0;
  justify-content: flex-start;
  color: #344056;
  font-size: calc(var(--rfm-s) - 0.5px);
  text-align: left;
}

.item > :deep(svg) {
  color: #5c6b80;
}

.item:hover {
  background: #ecf0f6;
}

.item.is-on {
  color: #185de0;
  background: #e1edff;
  font-weight: 600;
}

.item.is-on > :deep(svg) {
  color: inherit;
}

.rule {
  height: 1px;
  flex: none;
  background: var(--line, #e4e8ef);
  margin: 12px 8px 0;
}

.pins {
  flex: 1 1 auto;
  min-height: 24px;
  overflow: auto;
  scrollbar-width: thin;
}

.pin-item {
  cursor: pointer;
  justify-content: flex-start;
}

.pin-item.dragging {
  opacity: 0.5;
}

.pin-item.drag-over {
  box-shadow: inset 0 2px 0 var(--blue, #2164eb);
}

.pin-item:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: -2px;
}

.pin-grip {
  margin-left: auto;
  display: flex;
  align-items: center;
  color: #8d98aa;
  opacity: 0;
  transform: rotate(90deg);
  flex: none;
}

.pin-item:hover .pin-grip,
.pin-item:focus-within .pin-grip {
  opacity: 1;
}

.unpin {
  display: none;
  width: 22px;
  height: 22px;
  color: #5c6b80;
  flex: none;
}

.pin-item:hover .unpin,
.pin-item:focus-within .unpin {
  display: flex;
}

.unpin:hover {
  background: #dbe2ee;
}

.active-job {
  margin-top: auto;
  flex: none;
}

@media (max-width: 1080px) {
  .side {
    padding: 0 10px;
  }
}

@media (max-width: 942px) {
  .side {
    padding-inline: 8px;
  }
}

@media (max-width: 818px) {
  .item {
    gap: 8px;
  }
}

@media (max-width: 712px) {
  .side {
    padding-inline: 12px;
  }

  .side-close {
    display: flex;
  }

  .conn-wrap {
    margin-top: 38px;
  }
}
</style>
