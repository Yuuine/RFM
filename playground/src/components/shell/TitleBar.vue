<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import Icon from '../Icon.vue';

interface TabView {
  key: number;
  kind: 'file' | 'settings' | 'connections';
  server: string;
  cwd: string;
  online: boolean;
}

const props = defineProps<{
  tabs: TabView[];
  activeKey: number;
  maximized: boolean;
}>();

const emit = defineEmits<{
  (e: 'select', key: number): void;
  (e: 'close', key: number): void;
  (e: 'add'): void;
  (e: 'settings'): void;
  (e: 'minimize'): void;
  (e: 'toggleMaximize'): void;
  (e: 'closeWindow'): void;
  (e: 'toggleSide'): void;
  (e: 'reorder', fromKey: number, toKey: number): void;
}>();

const tabsScroll = ref<HTMLElement | null>(null);
const dragKey = ref<number | null>(null);
const overKey = ref<number | null>(null);
let tabsObserver: ResizeObserver | null = null;

const activeKind = computed(
  () => props.tabs.find((tab) => tab.key === props.activeKey)?.kind ?? null,
);
const showSideToggle = computed(() => activeKind.value === 'file');

function activeArc(): number {
  const el = tabsScroll.value;
  if (!el) return 8;
  const raw = parseFloat(getComputedStyle(el).getPropertyValue('--tab-arc'));
  return Number.isFinite(raw) && raw > 0 ? raw : 8;
}

function scrollActiveIntoView(): void {
  const el = tabsScroll.value;
  if (!el) return;
  const active = el.querySelector<HTMLElement>('.tab.active');
  if (!active) return;
  const view = el.getBoundingClientRect();
  const tab = active.getBoundingClientRect();
  if (view.width <= 0 || tab.width <= 0) return;
  const arc = activeArc();
  const rightPad = arc + 2;
  if (tab.width >= view.width || tab.left - arc < view.left) {
    el.scrollLeft = Math.max(0, el.scrollLeft - (view.left - (tab.left - arc)));
  } else if (tab.right + rightPad > view.right) {
    el.scrollLeft += tab.right + rightPad - view.right;
  }
}

watch(
  () => `${props.activeKey}:${props.tabs.map((tab) => tab.key).join(',')}`,
  () => {
    nextTick(scrollActiveIntoView);
  },
);

onMounted(() => {
  nextTick(scrollActiveIntoView);
  window.addEventListener('resize', scrollActiveIntoView);
  const el = tabsScroll.value;
  if (el && typeof ResizeObserver !== 'undefined') {
    tabsObserver = new ResizeObserver(scrollActiveIntoView);
    tabsObserver.observe(el);
  }
});

onBeforeUnmount(() => {
  tabsObserver?.disconnect();
  tabsObserver = null;
  window.removeEventListener('resize', scrollActiveIntoView);
});

function tabLabel(tab: TabView): string {
  if (tab.kind === 'settings') return '设置';
  if (tab.kind === 'connections') return '连接';
  return tab.server;
}

function tabIcon(tab: TabView): string {
  if (tab.kind === 'settings') return 'settings';
  if (tab.kind === 'connections') return 'home';
  return 'server';
}

function tabTitle(tab: TabView): string {
  if (tab.kind === 'settings') return '设置';
  if (tab.kind === 'connections') return '连接';
  return tab.server + ' · ' + tab.cwd + (tab.online ? '' : ' · 已断开');
}

function onWheel(event: WheelEvent): void {
  const el = tabsScroll.value;
  if (!el || el.scrollWidth <= el.clientWidth) return;
  if (Math.abs(event.deltaY) > Math.abs(event.deltaX)) {
    el.scrollLeft += event.deltaY;
    event.preventDefault();
  }
}

function onDragStart(event: DragEvent, key: number): void {
  dragKey.value = key;
  overKey.value = null;
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData('text/plain', String(key));
  }
}

function onDragOver(key: number): void {
  if (dragKey.value === null) return;
  overKey.value = key;
}

function onDragLeave(key: number): void {
  if (overKey.value === key) overKey.value = null;
}

function onDrop(key: number): void {
  const from = dragKey.value;
  dragKey.value = null;
  overKey.value = null;
  if (from !== null && from !== key) emit('reorder', from, key);
}

function onDragEnd(): void {
  dragKey.value = null;
  overKey.value = null;
}

function onHeaderDblClick(event: MouseEvent): void {
  const target = event.target instanceof Element ? event.target : null;
  if (target?.closest('button, .tab, .window-controls')) return;
  emit('toggleMaximize');
}
</script>

<template>
  <header class="titlebar" @dblclick="onHeaderDblClick">
    <div class="brand">
      <span class="logo-wrap"><Icon name="logo" :size="26" /></span>
      <span class="brand-name">RFM</span>
      <span class="brand-gap" aria-hidden="true" />
      <button
        v-if="showSideToggle"
        class="sbtn is-icon side-toggle"
        data-side-toggle
        title="展开侧边栏"
        aria-label="展开侧边栏"
        @click="emit('toggleSide')"
      >
        <Icon name="side" :size="17" />
      </button>
      <button
        class="sbtn is-icon gear-btn"
        title="设置"
        aria-label="设置"
        @click="emit('settings')"
      >
        <Icon name="settings" :size="19" />
      </button>
    </div>

    <div class="head">
      <div ref="tabsScroll" class="tabs-scroll" @wheel="onWheel">
        <div
          v-for="t in tabs"
          :key="t.key"
          class="tab"
          :class="{
            active: t.key === activeKey,
            dragging: dragKey === t.key,
            'drag-over': overKey === t.key && dragKey !== t.key,
          }"
          draggable="true"
          @dragstart="onDragStart($event, t.key)"
          @dragover.prevent="onDragOver(t.key)"
          @dragleave="onDragLeave(t.key)"
          @drop.prevent="onDrop(t.key)"
          @dragend="onDragEnd"
          @mousedown.middle.prevent="emit('close', t.key)"
        >
          <button
            class="sbtn tabbtn"
            :title="tabTitle(t)"
            draggable="false"
            @click="emit('select', t.key)"
          >
            <Icon :name="tabIcon(t)" :size="16" />
            <span class="cut">{{ tabLabel(t) }}</span>
            <i
              v-if="t.kind === 'file'"
              class="dot"
              :class="{ offline: !t.online }"
            />
          </button>
          <button
            v-if="tabs.length > 1"
            class="sbtn is-icon tab-close"
            title="关闭标签页"
            aria-label="关闭标签页"
            draggable="false"
            @mousedown.stop
            @click.stop="emit('close', t.key)"
          >
            <Icon name="close" :size="15" />
          </button>
        </div>
      </div>

      <button
        class="sbtn is-icon addtab"
        title="新建连接"
        aria-label="新建连接"
        @click="emit('add')"
      >
        <Icon name="plus" :size="19" />
      </button>

      <i class="spacer" />

      <div class="window-controls">
        <button
          class="sbtn is-icon wbtn"
          title="最小化"
          aria-label="最小化"
          @click="emit('minimize')"
        >
          <Icon name="minus" :size="16" />
        </button>
        <button
          class="sbtn is-icon wbtn"
          :title="maximized ? '向下还原' : '最大化'"
          :aria-label="maximized ? '向下还原' : '最大化'"
          @click="emit('toggleMaximize')"
        >
          <Icon :name="maximized ? 'restore' : 'square'" :size="maximized ? 17 : 15" />
        </button>
        <button
          class="sbtn is-icon wbtn close-btn"
          title="关闭"
          aria-label="关闭"
          @click="emit('closeWindow')"
        >
          <Icon name="close" :size="17" />
        </button>
      </div>
    </div>
  </header>
</template>

<style scoped>
.titlebar {
  --tab-arc: 10px;
  display: contents;
}

.brand {
  position: relative;
  grid-column: 1;
  grid-row: 1;
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  padding: 0 18px;
  background: linear-gradient(#d9e2ef, #d9e2ef) left bottom / 100% 1px no-repeat #edf2f8;
  font-weight: 700;
  font-size: calc(var(--rfm-s) + 2px);
  letter-spacing: 0.2px;
  color: #15263c;
}

.brand::after {
  content: '';
  position: absolute;
  top: 50%;
  right: -1px;
  width: 2px;
  height: 21px;
  transform: translateY(-50%);
  background:
    linear-gradient(
        to bottom,
        rgba(255, 255, 255, 0) 0,
        rgba(255, 255, 255, 0.72) 2px,
        rgba(255, 255, 255, 0.72) calc(100% - 2px),
        rgba(255, 255, 255, 0) 100%
      )
      right / 1px 100% no-repeat,
    linear-gradient(
        to bottom,
        rgba(175, 190, 209, 0) 0,
        #afbed1 2px,
        #afbed1 calc(100% - 2px),
        rgba(175, 190, 209, 0) 100%
      )
      left / 1px 100% no-repeat;
  pointer-events: none;
}

.logo-wrap {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  flex: none;
}

.logo-wrap :deep(svg),
.logo-wrap :deep(img) {
  width: 26px;
  height: 26px;
}

.brand-name {
  white-space: nowrap;
  line-height: 1;
}

.brand-gap {
  flex: 1 1 auto;
  min-width: 0;
}

.brand .side-toggle {
  display: none;
  flex: none;
  width: 28px;
  height: 28px;
}

.brand .gear-btn {
  flex: none;
  width: 28px;
  height: 28px;
  color: #546783;
}

.head {
  grid-column: 2;
  grid-row: 1;
  display: flex;
  align-items: stretch;
  min-width: 0;
  background: linear-gradient(#d9e2ef, #d9e2ef) left bottom / 100% 1px no-repeat #edf2f8;
}

.titlebar .sbtn:hover {
  background: #dfe5ee;
}

.titlebar .brand .sbtn:hover {
  background: #dfe5ee;
  color: #1a2940;
}

.tabs-scroll {
  position: relative;
  display: flex;
  align-items: stretch;
  flex: 0 1 auto;
  min-width: 0;
  margin-left: calc(18px - var(--tab-arc, 10px));
  padding-left: var(--tab-arc, 10px);
  padding-right: var(--tab-arc, 10px);
  overflow-x: auto;
  overflow-y: hidden;
  scrollbar-width: none;
  -ms-overflow-style: none;
  -webkit-overflow-scrolling: touch;
  touch-action: pan-x;
  overscroll-behavior-x: contain;
}

.tabs-scroll::-webkit-scrollbar {
  display: none;
  width: 0;
  height: 0;
}

.tab {
  position: relative;
  display: flex;
  align-items: center;
  padding: 0 6px 0 12px;
  gap: 6px;
  flex: 0 0 auto;
  width: 168px;
  max-width: 205px;
  color: #546783;
  margin: 5px 2px 0 0;
  border-radius: 10px 10px 0 0;
  border: 1px solid transparent;
  border-bottom: 0;
  user-select: none;
}

.tab:not(.active):hover {
  background: #e3e9f2;
}

.tab.active {
  z-index: 2;
  background: #fff;
  color: #15263c;
  border-color: #d9e2ef;
}

.tab.active::before,
.tab.active::after {
  content: '';
  position: absolute;
  bottom: 0;
  width: var(--tab-arc, 10px);
  height: var(--tab-arc, 10px);
  pointer-events: none;
}

.tab.active::before {
  left: calc(-1 * var(--tab-arc, 10px));
  background: radial-gradient(
    circle at 0 0,
    transparent 0,
    transparent calc(var(--tab-arc, 10px) - 2.6px),
    rgba(126, 150, 182, 0.1) calc(var(--tab-arc, 10px) - 1.8px),
    rgba(126, 150, 182, 0.22) calc(var(--tab-arc, 10px) - 1px),
    #d9e2ef calc(var(--tab-arc, 10px) - 1px),
    #d9e2ef calc(var(--tab-arc, 10px) - 0.15px),
    #fff calc(var(--tab-arc, 10px) + 0.1px),
    #fff 100%
  );
}

.tab.active::after {
  right: calc(-1 * var(--tab-arc, 10px));
  background: radial-gradient(
    circle at 100% 0,
    transparent 0,
    transparent calc(var(--tab-arc, 10px) - 2.6px),
    rgba(126, 150, 182, 0.1) calc(var(--tab-arc, 10px) - 1.8px),
    rgba(126, 150, 182, 0.22) calc(var(--tab-arc, 10px) - 1px),
    #d9e2ef calc(var(--tab-arc, 10px) - 1px),
    #d9e2ef calc(var(--tab-arc, 10px) - 0.15px),
    #fff calc(var(--tab-arc, 10px) + 0.1px),
    #fff 100%
  );
}

.tab.dragging {
  opacity: 0.55;
}

.tab.drag-over {
  box-shadow: inset 3px 0 0 var(--blue, #2164eb);
}

.tabbtn {
  padding: 0;
  justify-content: flex-start;
  font-weight: 500;
  font-size: calc(var(--rfm-s) - 0.5px);
  gap: 9px;
  height: 100%;
  flex: 1;
  min-width: 0;
}

.titlebar .tab .tabbtn:hover {
  background: transparent;
}

.tab.active .tabbtn {
  font-weight: 600;
}

.dot {
  display: block;
  flex: none;
  align-self: center;
  height: 7px;
  width: 7px;
  border-radius: 50%;
  background: #16ac73;
  box-shadow: 0 0 0 1px #159e6814;
}

.dot.offline {
  background: #cf3445;
  box-shadow: 0 0 0 1px #cf344514;
}

.tab-close {
  height: 23px;
  width: 23px;
}

.titlebar .tab .tab-close {
  width: 23px;
  height: 23px;
}

.tab:not(.active):not(:hover) .tab-close {
  opacity: 0.68;
}

.tab.active .tab-close:hover {
  background: #ecf0f6;
}

.titlebar .addtab {
  align-self: center;
  width: 30px;
  height: 30px;
  margin: 0 4px 0 calc(8px - var(--tab-arc, 10px));
  flex: none;
  color: #546783;
}

.window-controls {
  display: flex;
  align-items: center;
  gap: 4px;
  align-self: center;
  margin: 0 8px 0 4px;
  flex: none;
}

.window-controls .wbtn {
  width: 34px;
  height: 30px;
  border-radius: 6px;
  color: #546783;
}

.titlebar .wbtn:hover {
  background: #dfe5ee;
  color: #1a2940;
}

.close-btn:hover {
  background: #e81123 !important;
  color: #fff !important;
}

.close-btn:active {
  background: #c50f1f !important;
  color: #fff !important;
}

@media (max-width: 1080px) {
  .brand {
    padding: 0 12px 0 14px;
  }

  .tabs-scroll {
    margin-left: calc(15px - var(--tab-arc, 10px));
  }
}

@media (max-width: 942px) {
  .brand {
    padding: 0 10px 0 12px;
  }

  .logo-wrap,
  .logo-wrap :deep(svg),
  .logo-wrap :deep(img) {
    width: 24px;
    height: 24px;
  }

  .tab {
    width: 155px;
  }
}

@media (max-width: 712px) {
  .titlebar {
    --tab-arc: 6px;
    display: flex;
    grid-column: 1 / -1;
    grid-row: 1;
    align-items: stretch;
    min-width: 0;
    height: var(--rfm-tab, 42px);
    background: #edf2f8;
  }

  .brand {
    flex: none;
    gap: 2px;
    padding: 0 6px 0 8px;
  }

  .brand::after {
    height: 15px;
  }

  .brand-name {
    display: none;
  }

  .brand .side-toggle {
    display: flex;
  }

  .head {
    flex: 1 1 auto;
    min-width: 0;
  }

  .tabs-scroll {
    margin-left: calc(10px - var(--tab-arc, 6px));
  }

  .titlebar .addtab {
    margin-left: calc(6px - var(--tab-arc, 6px));
  }

  .tab {
    width: 136px;
  }

  .window-controls .wbtn {
    width: 30px;
    height: 28px;
  }
}

@media (max-width: 548px) {
  .tabs-scroll {
    margin-left: calc(7px - var(--tab-arc, 6px));
  }

  .tab {
    width: 114px;
    padding-left: 6px;
    gap: 1px;
  }

  .tab.active {
    width: 126px;
  }

  .tabbtn {
    gap: 5px;
    font-size: calc(var(--rfm-s) - 1px);
  }

  .tabbtn :deep(svg) {
    display: none;
  }

  .titlebar .addtab {
    width: 28px;
    margin: 0 3px 0 calc(4px - var(--tab-arc, 6px));
  }

  .window-controls {
    gap: 0;
    margin: 0 2px 0 0;
  }

  .window-controls .wbtn {
    width: 27px;
    height: 26px;
  }
}

@media (max-width: 475px) {
  .brand {
    gap: 1px;
    padding: 0 5px 0 6px;
  }

  .logo-wrap,
  .logo-wrap :deep(svg),
  .logo-wrap :deep(img) {
    width: 22px;
    height: 22px;
  }

  .brand .side-toggle,
  .brand .gear-btn {
    width: 27px;
    height: 27px;
  }

  .tab:not(.active) :deep(svg) {
    display: none;
  }

  .tab {
    width: 104px;
  }

  .tab.active {
    width: 118px;
  }

  .tabbtn {
    min-width: 0;
  }
}

@media (max-width: 390px) {
  .titlebar {
    --tab-arc: 4px;
  }

  .brand {
    gap: 0;
    padding: 0 4px 0 5px;
  }

  .tab,
  .tab.active {
    width: 100px;
  }

  .tab {
    padding-inline: 4px;
  }

  .titlebar .addtab {
    width: 27px;
    margin: 0 2px 0 calc(2px - var(--tab-arc, 4px));
  }

  .window-controls .wbtn {
    width: 25px;
  }
}

@media (max-width: 360px) {
  .brand {
    padding-left: 4px;
  }

  .logo-wrap,
  .logo-wrap :deep(svg),
  .logo-wrap :deep(img) {
    width: 20px;
    height: 20px;
  }

  .brand .side-toggle,
  .brand .gear-btn {
    width: 26px;
    height: 26px;
  }

  .tabbtn {
    font-size: 12px;
  }

  .tab:not(.active) {
    padding: 0;
  }

  .titlebar .addtab {
    width: 24px;
    margin: 0 0 0 calc(2px - var(--tab-arc, 4px));
  }

  .window-controls .wbtn {
    width: 24px;
  }
}
</style>
