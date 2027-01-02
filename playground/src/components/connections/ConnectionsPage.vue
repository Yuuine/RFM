<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import Icon from '../Icon.vue';
import ConnectionDialog from './ConnectionDialog.vue';
import ConnGlyph from './ConnGlyph.vue';
import DeleteDialog from './DeleteDialog.vue';
import HostKeyDialog from './HostKeyDialog.vue';
import {
  createConnections,
  formatEndpoint,
  phaseLabel,
  recentProfiles,
} from '../../model/connections';
import type { Profile } from '../../model/connections';

const props = defineProps<{
  servers: string[];
}>();

const emit = defineEmits<{
  (event: 'connect', server: string): void;
  (event: 'notify', text: string): void;
  (event: 'cancel'): void;
}>();

const store = createConnections({
  connect: (server) => emit('connect', server),
  notify: (text) => emit('notify', text),
});

watch(
  () => props.servers,
  (list) => store.setServers(Array.isArray(list) ? list : []),
  { immediate: true, deep: true },
);

interface MenuState {
  profileId: string;
  x: number;
  y: number;
}

const MENU_WIDTH = 176;
const MENU_HEIGHT = 132;

const pageEl = ref<HTMLElement | null>(null);
const menu = ref<MenuState | null>(null);
const menuEl = ref<HTMLElement | null>(null);
let lastMenuTrigger: HTMLElement | null = null;
let tickTimer: ReturnType<typeof setInterval> | undefined;

const recent = computed(() => recentProfiles(store.profiles, 2));
const highlightedId = computed(() => recent.value[0]?.id ?? '');
const connecting = computed(() => store.pending !== null);
const pendingId = computed(() => store.pending?.profileId ?? '');
const pendingPhaseText = computed(() => (store.pending ? phaseLabel(store.pending.phase) : ''));
const pendingProgress = computed(() =>
  store.pending ? Math.max(0, Math.min(100, store.pending.progress)) : 0,
);
const homePending = computed(() =>
  store.pending && store.pending.source === 'home' ? store.pending : null,
);
const menuProfile = computed(() => {
  const current = menu.value;
  if (!current) return undefined;
  return store.profiles.find((profile) => profile.id === current.profileId);
});
const deleteDisabled = computed(() => {
  const profile = menuProfile.value;
  if (!profile) return true;
  return connected(profile) || (store.pending !== null && store.pending.profileId === profile.id);
});
const deleteTitle = computed(() => {
  const profile = menuProfile.value;
  if (!profile) return '';
  if (connected(profile)) return '已连接的服务器不能删除，请先关闭对应标签页';
  if (store.pending !== null && store.pending.profileId === profile.id) {
    return '正在连接该主机，请先取消连接';
  }
  return '';
});

function endpoint(profile: Profile): string {
  return formatEndpoint(profile.host, profile.port);
}

function lastUsedText(profile: Profile): string {
  return profile.lastUsedAt ? `上次连接 · ${profile.lastUsedAt}` : '从未连接';
}

function connected(profile: Profile): boolean {
  return store.servers.includes(profile.name);
}

function connectButtonText(profile: Profile): string {
  if (pendingId.value === profile.id) return '连接中…';
  return connected(profile) ? '切换' : '连接';
}

function connectButtonLabel(profile: Profile): string {
  if (pendingId.value === profile.id) return `正在连接 ${profile.name}`;
  return connected(profile) ? `切换到 ${profile.name}` : `连接到 ${profile.name}`;
}

function connectButtonTitle(profile: Profile): string {
  if (connecting.value && pendingId.value !== profile.id) return '正在连接其他主机…';
  return connectButtonLabel(profile);
}

function recentLabel(profile: Profile): string {
  return `${connected(profile) ? '切换到' : '连接到'} ${profile.name}（最近连接）`;
}

function recentTitle(profile: Profile): string {
  return `${connected(profile) ? '切换到' : '连接到'} ${profile.name}`;
}

function connectProfile(profile: Profile): void {
  closeMenu();
  store.connectProfile(profile.id);
}

function openNew(): void {
  closeMenu();
  store.openNew();
}

function onCardDblClick(profile: Profile, event: MouseEvent): void {
  const target = event.target;
  if (target instanceof Element && target.closest('button')) return;
  if (store.pending) return;
  store.connectProfile(profile.id);
}

function clampMenu(x: number, y: number): { x: number; y: number } {
  const width = typeof window !== 'undefined' ? window.innerWidth : 1024;
  const height = typeof window !== 'undefined' ? window.innerHeight : 768;
  return {
    x: Math.max(8, Math.min(x, width - MENU_WIDTH - 8)),
    y: Math.max(8, Math.min(y, height - MENU_HEIGHT - 8)),
  };
}

function focusMenuFirst(): void {
  nextTick(() => {
    const first = menuEl.value?.querySelector<HTMLElement>(
      '[role="menuitem"]:not([disabled])',
    );
    first?.focus({ preventScroll: true });
  });
}

function toggleMenu(profile: Profile, event: MouseEvent): void {
  event.stopPropagation();
  if (menu.value?.profileId === profile.id) {
    closeMenu();
    return;
  }
  const trigger = event.currentTarget instanceof HTMLElement ? event.currentTarget : null;
  lastMenuTrigger = trigger;
  const rect = trigger?.getBoundingClientRect();
  const position = clampMenu(
    rect ? rect.right - MENU_WIDTH : event.clientX,
    rect ? rect.bottom + 4 : event.clientY + 4,
  );
  menu.value = { profileId: profile.id, ...position };
  focusMenuFirst();
}

function openMenuAt(profile: Profile, event: MouseEvent): void {
  event.preventDefault();
  event.stopPropagation();
  lastMenuTrigger = null;
  const position = clampMenu(event.clientX, event.clientY);
  menu.value = { profileId: profile.id, ...position };
  focusMenuFirst();
}

function closeMenu(restoreFocus = false): void {
  const current = menu.value;
  if (!current) return;
  menu.value = null;
  if (!restoreFocus) return;
  const trigger = lastMenuTrigger;
  nextTick(() => {
    if (trigger && trigger.isConnected) {
      trigger.focus({ preventScroll: true });
      return;
    }
    if (typeof document !== 'undefined') {
      document
        .querySelector<HTMLElement>(`[data-conn-menu="${current.profileId}"]`)
        ?.focus({ preventScroll: true });
    }
  });
}

function menuAction(action: 'edit' | 'duplicate' | 'delete'): void {
  const profile = menuProfile.value;
  closeMenu();
  if (!profile) return;
  if (action === 'edit') store.openEdit(profile.id);
  else if (action === 'duplicate') store.duplicate(profile.id);
  else if (action === 'delete') store.requestDelete(profile.id);
}

function onMenuKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.preventDefault();
    event.stopPropagation();
    closeMenu(true);
    return;
  }
  if (event.key === 'Tab') {
    closeMenu();
    return;
  }
  if (
    event.key !== 'ArrowDown' &&
    event.key !== 'ArrowUp' &&
    event.key !== 'Home' &&
    event.key !== 'End'
  ) {
    return;
  }
  event.preventDefault();
  const items = Array.from(
    menuEl.value?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not([disabled])') ?? [],
  );
  if (items.length === 0) return;
  const active = document.activeElement;
  let index = -1;
  for (let i = 0; i < items.length; i += 1) {
    if (items[i] === active) index = i;
  }
  if (event.key === 'Home') index = 0;
  else if (event.key === 'End') index = items.length - 1;
  else if (index < 0) index = event.key === 'ArrowDown' ? 0 : items.length - 1;
  else {
    const step = event.key === 'ArrowDown' ? 1 : -1;
    index = (index + step + items.length) % items.length;
  }
  items[index]?.focus();
}

function onDocumentPointerDown(event: PointerEvent): void {
  if (!menu.value) return;
  const target = event.target;
  if (!(target instanceof Element)) {
    closeMenu();
    return;
  }
  if (target.closest('.conn-menu') || target.closest('[data-conn-menu]')) return;
  closeMenu();
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  const tag = target.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
  return target instanceof HTMLElement && target.isContentEditable;
}

function isPageVisible(): boolean {
  const root = pageEl.value;
  if (!root || root.getClientRects().length === 0) return false;
  if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return false;
  return true;
}

function hasExternalOverlay(root: HTMLElement): boolean {
  if (typeof document === 'undefined') return false;
  const overlays = document.querySelectorAll<HTMLElement>(
    '.drawer-host, .log-filter-menu, .shell-menu, .modal-layer, .overlay, .dialog-layer, .failure-layer, [role="dialog"], [role="menu"]',
  );
  for (const overlay of Array.from(overlays)) {
    if (root.contains(overlay)) continue;
    if (overlay.getClientRects().length === 0) continue;
    return true;
  }
  return false;
}

function onWindowKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return;
  if (event.key !== 'Escape' || !menu.value) return;
  if (!isPageVisible()) return;
  const root = pageEl.value;
  if (root && hasExternalOverlay(root)) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  closeMenu(true);
}

function onPageCancelKeydown(event: KeyboardEvent): void {
  if (
    event.key !== 'Escape' ||
    event.defaultPrevented ||
    event.isComposing ||
    event.keyCode === 229
  ) {
    return;
  }
  const root = pageEl.value;
  if (!root || !isPageVisible()) return;
  if (hasExternalOverlay(root)) return;
  if (store.hostKey) {
    event.preventDefault();
    event.stopImmediatePropagation();
    store.cancelHostKey();
    return;
  }
  if (store.deleteTarget) {
    event.preventDefault();
    event.stopImmediatePropagation();
    store.cancelDelete();
    return;
  }
  if (store.dialog) {
    event.preventDefault();
    event.stopImmediatePropagation();
    store.closeDialog();
    return;
  }
  if (menu.value) return;
  if (isEditableTarget(event.target)) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  emit('cancel');
}

function onWindowResize(): void {
  if (menu.value) closeMenu();
}

onMounted(() => {
  tickTimer = setInterval(() => store.tick(), 320);
  document.addEventListener('pointerdown', onDocumentPointerDown, true);
  window.addEventListener('keydown', onWindowKeydown, true);
  window.addEventListener('keydown', onPageCancelKeydown, true);
  window.addEventListener('resize', onWindowResize);
});

onBeforeUnmount(() => {
  if (tickTimer !== undefined) {
    clearInterval(tickTimer);
    tickTimer = undefined;
  }
  document.removeEventListener('pointerdown', onDocumentPointerDown, true);
  window.removeEventListener('keydown', onWindowKeydown, true);
  window.removeEventListener('keydown', onPageCancelKeydown, true);
  window.removeEventListener('resize', onWindowResize);
});
</script>

<template>
  <div ref="pageEl" class="conn-page">
    <section v-if="store.profiles.length === 0" class="panel empty-panel" aria-label="连接">
      <div class="empty-state">
        <div class="empty-tile">
          <Icon name="server" :size="30" />
        </div>
        <h1>还没有保存的连接</h1>
        <p class="empty-desc">新建一个 SFTP 连接，开始管理远程 Linux 文件。</p>
        <button type="button" class="new-btn primary" @click="openNew">
          <Icon name="plus" :size="16" />
          <span>新建连接</span>
        </button>
        <p class="empty-note">纯内存演示：不联网，不读取真实凭据或文件。</p>
      </div>
    </section>

    <section v-else class="panel" aria-label="连接">
      <header class="panel-head">
        <div class="head-title">
          <h1>连接</h1>
          <span class="sim-badge" title="所有连接与主机指纹均为内存中的虚构示例">
            <ConnGlyph name="lock" :size="12" />
            内存模拟
          </span>
        </div>
        <button type="button" class="new-btn primary" @click="openNew">
          <Icon name="plus" :size="16" />
          <span>新建连接</span>
        </button>
      </header>

      <div class="panel-scroll">
        <div
          v-if="store.error"
          class="banner"
          :class="store.error.kind"
          :role="store.error.kind === 'error' ? 'alert' : 'status'"
        >
          <ConnGlyph
            :name="store.error.kind === 'error' ? 'circle-alert' : 'info'"
            :size="16"
          />
          <span class="banner-text">{{ store.error.name }}：{{ store.error.message }}</span>
          <button
            type="button"
            class="banner-close"
            title="关闭提示"
            aria-label="关闭提示"
            @click="store.dismissError()"
          >
            <Icon name="close" :size="14" />
          </button>
        </div>

        <div v-if="homePending" class="pending-banner" role="status" aria-live="polite">
          <div class="pending-row">
            <span class="spinner" aria-hidden="true" />
            <span class="pending-text">
              正在连接 {{ homePending.name }} · {{ pendingPhaseText }}
            </span>
            <button type="button" class="pending-cancel" @click="store.cancelPending()">
              取消
            </button>
          </div>
          <div
            class="progress-track"
            role="progressbar"
            aria-label="连接进度"
            aria-valuemin="0"
            aria-valuemax="100"
            :aria-valuenow="Math.round(pendingProgress)"
          >
            <i :style="{ width: pendingProgress + '%' }" />
          </div>
        </div>

        <section v-if="recent.length" class="recent-card" aria-label="最近连接">
          <div class="recent-head">
            <Icon name="history" :size="14" />
            <span>最近连接</span>
          </div>
          <div class="recent-list">
            <button
              v-for="profile in recent"
              :key="'recent-' + profile.id"
              type="button"
              class="recent-item"
              :disabled="connecting"
              :title="recentTitle(profile)"
              :aria-label="recentLabel(profile)"
              @click="connectProfile(profile)"
            >
              <span class="recent-tile"><Icon name="server" :size="15" /></span>
              <span class="recent-main">
                <span class="recent-name">{{ profile.name }}</span>
                <span class="recent-sub">{{ profile.username }}@{{ endpoint(profile) }}</span>
              </span>
              <span class="recent-time">{{ profile.lastUsedAt }}</span>
              <Icon name="next" :size="14" class="recent-go" />
            </button>
          </div>
        </section>

        <h2 class="saved-label">已保存的连接</h2>
        <div class="profiles">
          <article
            v-for="profile in store.profiles"
            :key="profile.id"
            class="profile-card"
            :class="{ highlighted: highlightedId === profile.id }"
            @dblclick="onCardDblClick(profile, $event)"
            @contextmenu="openMenuAt(profile, $event)"
          >
            <div class="tile">
              <Icon name="server" :size="21" />
            </div>
            <div class="name-block">
              <div class="profile-name-row">
                <span class="profile-name" :title="profile.name">{{ profile.name }}</span>
                <span v-if="connected(profile)" class="open-chip">已打开</span>
              </div>
              <div class="profile-endpoint" :title="profile.username + '@' + endpoint(profile)">
                {{ profile.username }}@{{ endpoint(profile) }}
              </div>
              <div class="profile-last">{{ lastUsedText(profile) }}</div>
            </div>
            <div class="card-actions">
              <button
                type="button"
                class="connect-btn"
                :class="{ busy: pendingId === profile.id }"
                :disabled="connecting"
                :aria-label="connectButtonLabel(profile)"
                :title="connectButtonTitle(profile)"
                @click.stop="connectProfile(profile)"
              >
                {{ connectButtonText(profile) }}
              </button>
              <button
                type="button"
                class="menu-btn"
                :class="{ active: menu?.profileId === profile.id }"
                :data-conn-menu="profile.id"
                aria-haspopup="menu"
                :aria-expanded="menu?.profileId === profile.id"
                :aria-label="profile.name + ' 的更多操作'"
                title="更多操作"
                @click="toggleMenu(profile, $event)"
              >
                <Icon name="dots" :size="16" />
              </button>
            </div>
          </article>
        </div>
      </div>

      <p class="panel-note">纯内存演示：不联网，不读取真实凭据或文件。</p>
    </section>

    <div
      v-if="menu && menuProfile"
      ref="menuEl"
      class="conn-menu"
      role="menu"
      :aria-label="menuProfile ? menuProfile.name + ' 操作' : '连接操作'"
      :style="{ left: menu.x + 'px', top: menu.y + 'px' }"
      @keydown="onMenuKeydown"
    >
      <button type="button" role="menuitem" class="menu-item" @click="menuAction('edit')">
        <Icon name="rename" :size="16" />
        <span>编辑连接</span>
      </button>
      <button type="button" role="menuitem" class="menu-item" @click="menuAction('duplicate')">
        <Icon name="copy" :size="16" />
        <span>复制配置</span>
      </button>
      <div class="menu-sep" role="separator" />
      <button
        type="button"
        role="menuitem"
        class="menu-item danger"
        :disabled="deleteDisabled"
        :title="deleteTitle || undefined"
        @click="menuAction('delete')"
      >
        <Icon name="trash" :size="16" />
        <span>删除连接</span>
      </button>
    </div>

    <DeleteDialog
      v-if="store.deleteTarget"
      :name="store.deleteTarget.name"
      @cancel="store.cancelDelete()"
      @confirm="store.confirmDelete()"
    />

    <ConnectionDialog
      v-if="store.dialog"
      :store="store"
      :state="store.dialog"
      :profiles="store.profiles"
      :servers="store.servers"
      :pending="store.pending"
      @submit="store.submitDialog()"
      @close="store.closeDialog()"
    />

    <HostKeyDialog
      v-if="store.hostKey"
      :prompt="store.hostKey"
      @primary="store.pressHostKeyPrimary()"
      @cancel="store.cancelHostKey()"
    />
  </div>
</template>

<style scoped>
.conn-page {
  --conn-ink: var(--ink, #1c2430);
  --conn-mut: var(--mut, #647082);
  --conn-line: var(--line, #dce5ef);
  --conn-blue: var(--blue, #1676d2);
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
  padding: 14px 20px;
  overflow: auto;
  background: #f2f6fb;
  color: var(--conn-ink);
  font-family: var(--rfm-font-sans);
  font-size: calc(var(--rfm-s, 14px) - 1px);
}

.conn-page *,
.conn-page *::before,
.conn-page *::after {
  box-sizing: border-box;
}

.conn-page :where(button) {
  font: inherit;
  color: inherit;
  border: 0;
  background: transparent;
  padding: 0;
  cursor: pointer;
}

.conn-page :where(button:disabled) {
  cursor: default;
}

.conn-page :where(h1, h2, p) {
  margin: 0;
}

.panel {
  display: flex;
  flex-direction: column;
  width: min(100%, clamp(640px, 72vw, 1040px));
  height: min(668px, 100%);
  min-height: 0;
  padding: 20px 28px 18px;
  overflow: hidden;
  background: #fff;
  border: 1px solid var(--conn-line);
  border-radius: 20px;
  box-shadow: 0 2px 8px rgba(24, 45, 72, 0.06);
}

.empty-panel {
  align-items: center;
  justify-content: center;
  text-align: center;
}

.empty-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  max-width: 440px;
}

.empty-tile {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 64px;
  height: 64px;
  border-radius: 16px;
  background: #e3f0fd;
  color: var(--conn-blue);
}

.empty-state h1 {
  margin-top: 18px;
  font-size: 18px;
  font-weight: 600;
  line-height: 26px;
  color: var(--conn-ink);
}

.empty-desc {
  margin-top: 8px;
  font-size: 13px;
  line-height: 20px;
  color: var(--conn-mut);
}

.empty-state .new-btn {
  margin-top: 24px;
}

.empty-note {
  margin-top: 18px;
  color: #6f7a88;
  font-size: 11.5px;
  line-height: 17px;
  overflow-wrap: anywhere;
}

.panel-head {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.head-title {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.panel-head h1 {
  font-size: calc(var(--rfm-s, 14px) + 14px);
  font-weight: 700;
  line-height: 1.3;
  color: var(--conn-ink);
}

.sim-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex: none;
  padding: 2px 8px;
  border-radius: 999px;
  background: #eaf2fb;
  color: #5f7c9c;
  font-size: 11.5px;
  line-height: 17px;
  white-space: nowrap;
}

.new-btn {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-width: 96px;
  height: 36px;
  padding: 0 14px;
  border: 1px solid var(--conn-line);
  border-radius: 10px;
  background: #fff;
  color: var(--conn-ink);
  font-size: calc(var(--rfm-s, 14px) - 1px);
  font-weight: 500;
  white-space: nowrap;
  transition: background-color 0.12s ease, border-color 0.12s ease, color 0.12s ease;
}

.new-btn :deep(svg) {
  flex: none;
}

.new-btn:hover {
  background: #f2f7fc;
}

.new-btn:active {
  background: #e7f0f9;
}

.new-btn.primary {
  border-color: var(--conn-blue);
  background: var(--conn-blue);
  color: #fff;
  box-shadow: 0 1px 2px rgba(36, 84, 170, 0.16);
}

.new-btn.primary :deep(svg) {
  color: #fff;
}

.new-btn.primary:hover {
  border-color: #1266b8;
  background: #1266b8;
  color: #fff;
}

.new-btn.primary:active {
  border-color: #0f57a0;
  background: #0f57a0;
}

.new-btn:focus-visible,
.connect-btn:focus-visible,
.menu-btn:focus-visible,
.recent-item:focus-visible,
.banner-close:focus-visible,
.pending-cancel:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 2px;
}

.panel-scroll {
  flex: 1 1 auto;
  min-height: 0;
  margin-top: 16px;
  overflow-y: auto;
  overscroll-behavior: contain;
  scrollbar-width: thin;
  padding-right: 2px;
}

.banner {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 14px;
  padding: 9px 12px;
  border: 1px solid #f1b8b4;
  border-radius: 10px;
  background: #fdecec;
  color: #c0392b;
  font-size: 13px;
  line-height: 18px;
  overflow-wrap: anywhere;
}

.banner.cancelled {
  border-color: #e6d6a8;
  background: #fff6e8;
  color: #8a5a12;
}

.banner :deep(.conn-glyph) {
  flex: none;
}

.banner-text {
  flex: 1 1 auto;
  min-width: 0;
}

.banner-close {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border-radius: 6px;
  color: inherit;
}

.banner-close:hover {
  background: rgba(192, 57, 43, 0.1);
}

.banner.cancelled .banner-close:hover {
  background: rgba(138, 90, 18, 0.1);
}

.pending-banner {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-bottom: 14px;
  padding: 11px 14px;
  border: 1px solid #b8d7f5;
  border-radius: 12px;
  background: #f7fafd;
}

.pending-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.pending-text {
  flex: 1 1 140px;
  min-width: 0;
  color: var(--conn-mut);
  font-size: 13px;
  line-height: 18px;
  overflow-wrap: anywhere;
}

.pending-cancel {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 30px;
  min-width: 60px;
  padding: 0 12px;
  border: 1px solid #dce2eb;
  border-radius: 8px;
  background: #fff;
  color: var(--conn-ink);
  font-size: 12.5px;
  font-weight: 500;
  white-space: nowrap;
}

.pending-cancel:hover {
  background: #f2f7fc;
}

.spinner {
  width: 14px;
  height: 14px;
  flex: none;
  border: 2px solid #cfe1f8;
  border-top-color: var(--conn-blue);
  border-radius: 50%;
  animation: conn-spin 0.8s linear infinite;
}

@keyframes conn-spin {
  to {
    transform: rotate(360deg);
  }
}

.progress-track {
  height: 4px;
  overflow: hidden;
  border-radius: 4px;
  background: #e0e7f1;
}

.progress-track i {
  display: block;
  height: 100%;
  border-radius: 4px;
  background: var(--conn-blue);
  transition: width 0.25s ease;
}

.recent-card {
  margin-bottom: 14px;
  padding: 12px 16px;
  border: 1px solid var(--conn-line);
  border-radius: 12px;
  background: #f7fafd;
}

.recent-head {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--conn-mut);
  font-size: 12px;
  font-weight: 600;
  line-height: 16px;
}

.recent-list {
  margin-top: 10px;
}

.recent-item {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-width: 0;
  padding: 8px 4px;
  border-radius: 8px;
  text-align: left;
  color: var(--conn-ink);
}

.recent-item + .recent-item {
  border-top: 1px solid #e9eff5;
}

.recent-item:hover:not(:disabled) {
  background: #eaf2fb;
}

.recent-item:disabled {
  opacity: 0.55;
}

.recent-tile {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  background: #eaf2fb;
  color: #5f7c9c;
}

.recent-main {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.recent-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: calc(var(--rfm-s, 14px) - 1px);
  font-weight: 600;
  line-height: 1.4;
  color: var(--conn-ink);
}

.recent-sub {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
  line-height: 16px;
  color: var(--conn-mut);
}

.recent-time {
  flex: none;
  color: #77859a;
  font-size: 11.5px;
  line-height: 16px;
  white-space: nowrap;
}

.recent-go {
  flex: none;
  color: #8a97a8;
}

.saved-label {
  margin-bottom: 10px;
  color: var(--conn-mut);
  font-size: 12px;
  font-weight: 600;
  line-height: 16px;
}

.profiles {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-bottom: 4px;
}

.profile-card {
  display: flex;
  align-items: center;
  width: 100%;
  min-height: 84px;
  flex: none;
  padding: 0 24px;
  border: 1px solid var(--conn-line);
  border-radius: 12px;
  background: #fff;
  transition: border-color 0.12s ease, box-shadow 0.12s ease;
}

.profile-card.highlighted {
  border-color: var(--conn-blue);
}

.profile-card:hover {
  border-color: #b8d3ee;
  box-shadow: 0 2px 8px rgba(24, 45, 72, 0.06);
}

.profile-card.highlighted:hover {
  border-color: var(--conn-blue);
}

.tile {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  border-radius: 12px;
  background: #eaf2fb;
  color: #5f7c9c;
  transition: background-color 0.12s ease, color 0.12s ease;
}

.profile-card:hover .tile {
  background: #dcebfa;
  color: var(--conn-blue);
}

.name-block {
  flex: 1 1 auto;
  min-width: 0;
  margin-left: 18px;
}

.profile-name-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.profile-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
  font-size: calc(var(--rfm-s, 14px) + 1px);
  font-weight: 600;
  line-height: 1.4;
  color: var(--conn-ink);
}

.open-chip {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 18px;
  padding: 0 7px;
  border-radius: 999px;
  background: #e8f7ef;
  color: #15803d;
  font-size: 11px;
  line-height: 18px;
  white-space: nowrap;
}

.open-chip::before {
  content: '';
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: #1cb377;
}

.profile-endpoint {
  margin-top: 2px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--conn-mut);
  font-size: 12px;
  line-height: 16px;
}

.profile-last {
  margin-top: 4px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: #6f7a88;
  font-size: 11.5px;
  line-height: 16px;
}

.card-actions {
  flex: none;
  display: flex;
  align-items: center;
  gap: 6px;
  margin-left: 12px;
}

.connect-btn {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 86px;
  height: 36px;
  padding: 0 14px;
  border: 1px solid #bfd5ec;
  border-radius: 10px;
  background: #fff;
  color: var(--conn-blue);
  font-size: calc(var(--rfm-s, 14px) - 1px);
  font-weight: 500;
  white-space: nowrap;
  transition: background-color 0.12s ease, border-color 0.12s ease, color 0.12s ease;
}

.connect-btn:hover:not(:disabled) {
  border-color: var(--conn-blue);
  background: #eaf2fb;
  color: var(--conn-blue);
}

.connect-btn:active:not(:disabled) {
  border-color: #0f57a0;
  background: #dcebfa;
  color: #0f57a0;
}

.connect-btn:disabled {
  border-color: var(--conn-line);
  background: #f5f8fb;
  color: #a3aebb;
}

.menu-btn {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 32px;
  height: 32px;
  border-radius: 9px;
  color: #647082;
}

.menu-btn:hover,
.menu-btn.active {
  background: #e8f1fa;
  color: var(--conn-ink);
}

.panel-note {
  flex: none;
  margin-top: 8px;
  padding-top: 8px;
  border-top: 1px solid #e9eff5;
  color: #77859a;
  font-size: 11.5px;
  line-height: 16px;
  overflow-wrap: anywhere;
}

.conn-menu {
  position: fixed;
  z-index: 20;
  display: flex;
  flex-direction: column;
  gap: 2px;
  width: 176px;
  padding: 6px;
  border: 1px solid var(--conn-line);
  border-radius: 12px;
  background: #fff;
  box-shadow: 0 10px 30px rgba(23, 41, 67, 0.16);
}

.menu-item {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 34px;
  padding: 0 10px;
  border-radius: 8px;
  color: var(--conn-ink);
  font-size: calc(var(--rfm-s, 14px) - 1px);
  text-align: left;
  white-space: nowrap;
}

.menu-item :deep(svg) {
  color: #647082;
}

.menu-item:hover:not(:disabled) {
  background: #f2f7fc;
}

.menu-item:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: -2px;
  background: #f2f7fc;
}

.menu-item.danger {
  color: #c0392b;
}

.menu-item.danger :deep(svg) {
  color: #c0392b;
}

.menu-item.danger:hover:not(:disabled) {
  background: #fdecec;
}

.menu-item:disabled {
  color: #a3aebb;
}

.menu-item:disabled :deep(svg) {
  color: #b6c0cd;
}

.menu-sep {
  height: 1px;
  margin: 4px 6px;
  background: #e9eff5;
}

@media (max-width: 720px) {
  .conn-page {
    padding: 10px;
  }

  .panel {
    width: 100%;
    height: min(620px, 100%);
    padding: 18px 14px 14px;
    border-radius: 16px;
  }

  .panel-head h1 {
    font-size: calc(var(--rfm-s, 14px) + 10px);
    line-height: 1.3;
  }

  .new-btn {
    height: 34px;
    min-width: 88px;
    padding: 0 12px;
  }

  .profile-card {
    min-height: 78px;
    padding: 10px 10px 10px 12px;
  }

  .tile {
    width: 36px;
    height: 36px;
    border-radius: 10px;
  }

  .tile :deep(svg) {
    width: 18px;
    height: 18px;
  }

  .name-block {
    margin-left: 10px;
  }

  .profile-name {
    font-size: calc(var(--rfm-s, 14px));
  }

  .card-actions {
    gap: 2px;
    margin-left: 8px;
  }

  .connect-btn {
    min-width: 68px;
    height: 34px;
    padding: 0 10px;
    font-size: calc(var(--rfm-s, 14px) - 1px);
  }

  .menu-btn {
    width: 28px;
    height: 28px;
  }

  .recent-card {
    padding: 10px;
  }

  .recent-time {
    display: none;
  }

  .profiles {
    gap: 10px;
  }
}

@media (max-width: 360px) {
  .conn-page {
    padding: 6px;
  }

  .panel {
    padding: 14px 10px 10px;
  }

  .profile-card {
    padding: 9px 8px 9px 10px;
  }

  .connect-btn {
    min-width: 62px;
    padding: 0 8px;
  }

  .panel-note {
    font-size: 11px;
    line-height: 16px;
  }
}
</style>
