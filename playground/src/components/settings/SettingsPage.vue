<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import Icon from '../Icon.vue'
import type { Activity } from '../../model/activity'
import type { Settings } from '../../model/settings'
import FontPickerDialog from './FontPickerDialog.vue'
import ReleaseNotes from './ReleaseNotes.vue'
import SegmentedControl from './SegmentedControl.vue'
import SettingsModal from './SettingsModal.vue'
import {
  APP_META,
  EXAMPLE_CONFIG_DIR,
  EXAMPLE_LOG_DIR,
  FONT_LEVEL_OPTIONS,
  PERMISSION_OPTIONS,
  SETTINGS_SECTIONS,
} from './settingsData'
import type { SettingsSectionId } from './settingsData'
import { stackForMono, stackForUi, useSettingsPage } from './useSettingsPage'

const props = defineProps<{
  settings: Settings
  activity: Activity
  initialSection?: SettingsSectionId
}>()

const emit = defineEmits<{
  (event: 'notify', text: string): void
  (event: 'logs'): void
  (event: 'reset'): void
}>()

const {
  activeSection,
  fontPicker,
  fontPickerCurrent,
  previewId,
  previewContent,
  uiFontLabel,
  monoFontLabel,
  uiPreviewStyle,
  monoPreviewStyle,
  phase,
  progressPercent,
  updateHeadline,
  updateDetail,
  updateStatusLabel,
  selectSection,
  toggleSetting,
  setPermissionFormat,
  setFontLevel,
  openFontPicker,
  closeFontPicker,
  selectFont,
  openPreview,
  closePreview,
  closeOverlays,
  disableWhatsNewAuto,
  openLogs,
  resetDemo,
  checkUpdate,
  simulateCheckFailure,
  downloadUpdate,
  cancelDownload,
  installUpdate,
  dispose,
} = useSettingsPage(props, emit)

const rootRef = ref<HTMLElement | null>(null)
let hiddenObserver: MutationObserver | undefined

function handleVisibilityChange(): void {
  const root = rootRef.value
  if (root && root.style.display === 'none') closeOverlays()
}

onMounted(() => {
  if (typeof MutationObserver === 'undefined') return
  const root = rootRef.value
  if (!root) return
  hiddenObserver = new MutationObserver(handleVisibilityChange)
  hiddenObserver.observe(root, { attributes: true, attributeFilter: ['style', 'class'] })
  handleVisibilityChange()
})

onBeforeUnmount(() => {
  hiddenObserver?.disconnect()
  dispose()
})
</script>

<template>
  <div ref="rootRef" class="settings-page" data-page="settings">
    <nav class="settings-nav" role="tablist" aria-label="设置分类" aria-orientation="vertical">
      <template v-for="section in SETTINGS_SECTIONS" :key="section.id">
        <div v-if="section.id === 'about'" class="nav-divider" aria-hidden="true"></div>
        <button
          :id="`settings-nav-${section.id}`"
          type="button"
          class="nav-item"
          :class="{ active: activeSection === section.id }"
          role="tab"
          :aria-selected="activeSection === section.id"
          :aria-controls="`settings-panel-${section.id}`"
          :data-section="section.id"
          @click="selectSection(section.id)"
        >
          <Icon :name="section.icon" :size="17" />
          <span>{{ section.label }}</span>
        </button>
      </template>
    </nav>

    <section
      :id="`settings-panel-${activeSection}`"
      class="settings-content"
      role="tabpanel"
      :aria-labelledby="`settings-nav-${activeSection}`"
      tabindex="0"
    >
      <div class="settings-inner">
        <div :key="activeSection" class="settings-view" :data-active-section="activeSection">
          <template v-if="activeSection === 'general'">
            <h2 class="settings-title">常规</h2>
            <div class="settings-card" data-card="general">
              <button
                type="button"
                class="setting-row is-clickable"
                role="switch"
                :aria-checked="settings.hidden"
                data-setting="hidden"
                @click="toggleSetting('hidden')"
              >
                <span class="icon-tile"><Icon name="eye" :size="17" /></span>
                <span class="row-body"><span class="row-title">显示隐藏文件</span></span>
                <span class="row-control">
                  <span class="switch" :class="{ on: settings.hidden }" aria-hidden="true"></span>
                </span>
              </button>
              <div class="row-divider"></div>
              <button
                type="button"
                class="setting-row is-clickable"
                role="switch"
                :aria-checked="settings.rememberWindow"
                data-setting="rememberWindow"
                @click="toggleSetting('rememberWindow')"
              >
                <span class="icon-tile"><Icon name="square" :size="17" /></span>
                <span class="row-body"><span class="row-title">记住窗口位置与大小</span></span>
                <span class="row-control">
                  <span class="switch" :class="{ on: settings.rememberWindow }" aria-hidden="true"></span>
                </span>
              </button>
              <div class="row-divider"></div>
              <button
                type="button"
                class="setting-row is-clickable"
                role="switch"
                :aria-checked="settings.rememberTabs"
                data-setting="rememberTabs"
                @click="toggleSetting('rememberTabs')"
              >
                <span class="icon-tile"><Icon name="detail" :size="17" /></span>
                <span class="row-body"><span class="row-title">记住打开的标签页</span></span>
                <span class="row-control">
                  <span class="switch" :class="{ on: settings.rememberTabs }" aria-hidden="true"></span>
                </span>
              </button>
              <div class="row-divider"></div>
              <button
                type="button"
                class="setting-row is-clickable"
                role="switch"
                :aria-checked="settings.showPermission"
                data-setting="showPermission"
                @click="toggleSetting('showPermission')"
              >
                <span class="icon-tile"><Icon name="shield" :size="17" /></span>
                <span class="row-body"><span class="row-title">显示权限列</span></span>
                <span class="row-control">
                  <span class="switch" :class="{ on: settings.showPermission }" aria-hidden="true"></span>
                </span>
              </button>
              <div class="row-divider"></div>
              <div class="setting-row" data-setting="permissionFormat">
                <span class="icon-tile"><Icon name="code" :size="17" /></span>
                <span class="row-body">
                  <span class="row-title" :class="{ dim: !settings.showPermission }">权限格式</span>
                </span>
                <span class="row-control">
                  <SegmentedControl
                    :model-value="settings.permissionFormat"
                    :options="PERMISSION_OPTIONS"
                    :disabled="!settings.showPermission"
                    wide
                    aria-label="权限格式"
                    @update:model-value="setPermissionFormat"
                  />
                </span>
              </div>
            </div>
          </template>

          <template v-else-if="activeSection === 'appearance'">
            <h2 class="settings-title">外观</h2>
            <div class="settings-card" data-card="appearance">
              <div class="setting-row" data-setting="theme">
                <span class="icon-tile"><Icon name="photo" :size="17" /></span>
                <span class="row-body"><span class="row-title">主题</span></span>
                <span class="row-control">
                  <span class="theme-pill">
                    <span class="theme-swatch" aria-hidden="true"></span>
                    <span>浅色</span>
                    <Icon name="check" :size="13" />
                  </span>
                </span>
              </div>
              <div class="row-divider"></div>
              <div class="setting-row" data-setting="fontLevel">
                <span class="icon-tile"><Icon name="list" :size="17" /></span>
                <span class="row-body"><span class="row-title">字体大小</span></span>
                <span class="row-control">
                  <SegmentedControl
                    :model-value="settings.fontLevel"
                    :options="FONT_LEVEL_OPTIONS"
                    aria-label="字体大小"
                    @update:model-value="setFontLevel"
                  />
                </span>
              </div>
              <div class="row-divider"></div>
              <div class="setting-row" data-setting="uiFont">
                <span class="icon-tile"><Icon name="file" :size="17" /></span>
                <span class="row-body">
                  <span class="row-title">界面字体</span>
                  <span class="row-desc">用于菜单、按钮和文件列表</span>
                </span>
                <span class="row-control">
                  <button
                    type="button"
                    class="select-trigger"
                    data-font-trigger="ui"
                    :aria-label="`界面字体：${uiFontLabel}`"
                    @click="openFontPicker('ui')"
                  >
                    <span class="select-value" :style="{ fontFamily: stackForUi(settings.uiFont) }">
                      {{ uiFontLabel }}
                    </span>
                    <span class="select-chevron"><Icon name="chev" :size="14" /></span>
                  </button>
                </span>
              </div>
              <div class="row-divider"></div>
              <div class="setting-row" data-setting="monoFont">
                <span class="icon-tile"><Icon name="code" :size="17" /></span>
                <span class="row-body">
                  <span class="row-title">等宽字体</span>
                  <span class="row-desc">用于日志、路径和代码块</span>
                </span>
                <span class="row-control">
                  <button
                    type="button"
                    class="select-trigger"
                    data-font-trigger="mono"
                    :aria-label="`等宽字体：${monoFontLabel}`"
                    @click="openFontPicker('mono')"
                  >
                    <span class="select-value" :style="{ fontFamily: stackForMono(settings.monoFont) }">
                      {{ monoFontLabel }}
                    </span>
                    <span class="select-chevron"><Icon name="chev" :size="14" /></span>
                  </button>
                </span>
              </div>
              <div class="row-divider"></div>
              <div class="appearance-preview" data-preview="fonts">
                <div class="preview-label">预览</div>
                <div class="preview-ui" :style="uiPreviewStyle">RFM 文件管理器 Aa 123</div>
                <div class="preview-mono" :style="monoPreviewStyle">
                  10:26:15 app.log /home/demo/report.txt
                </div>
              </div>
            </div>
          </template>

          <template v-else-if="activeSection === 'data'">
            <h2 class="settings-title">数据与日志</h2>
            <div class="settings-card" data-card="data">
              <div class="setting-row" data-setting="config">
                <span class="icon-tile"><Icon name="folder" :size="17" /></span>
                <span class="row-body">
                  <span class="row-title">配置文件夹</span>
                  <span class="row-desc mono">{{ EXAMPLE_CONFIG_DIR }}</span>
                </span>
                <span class="row-control">
                  <button
                    type="button"
                    class="btn btn-secondary"
                    data-action="preview-config"
                    @click="openPreview('config')"
                  >
                    预览示例
                  </button>
                </span>
              </div>
              <div class="row-divider"></div>
              <div class="setting-row" data-setting="logs">
                <span class="icon-tile"><Icon name="log" :size="17" /></span>
                <span class="row-body">
                  <span class="row-title">日志文件夹</span>
                  <span class="row-desc mono">{{ EXAMPLE_LOG_DIR }}</span>
                </span>
                <span class="row-control">
                  <button
                    type="button"
                    class="btn btn-secondary"
                    data-action="view-logs"
                    @click="openLogs"
                  >
                    查看日志
                  </button>
                </span>
              </div>
              <div class="row-divider"></div>
              <div class="setting-row" data-setting="reset">
                <span class="icon-tile"><Icon name="refresh" :size="17" /></span>
                <span class="row-body">
                  <span class="row-title">重置演示</span>
                  <span class="row-desc">还原全部模拟状态</span>
                </span>
                <span class="row-control">
                  <button
                    type="button"
                    class="btn btn-secondary"
                    data-action="reset-demo"
                    @click="resetDemo"
                  >
                    重置
                  </button>
                </span>
              </div>
            </div>
          </template>

          <template v-else>
            <h2 class="settings-title">关于与更新</h2>
            <div class="about-info" data-about="info">
              <span class="about-logo"><Icon name="logo" :size="52" /></span>
              <div class="about-text">
                <div class="about-name">{{ APP_META.chineseName }}</div>
                <div class="about-sub">{{ APP_META.name }} · {{ APP_META.subtitle }}</div>
                <div class="about-meta">版本 {{ APP_META.version }}</div>
                <div class="about-meta">协议许可证：{{ APP_META.license }}</div>
                <div class="about-links">
                  <button
                    type="button"
                    class="link-btn"
                    data-action="preview-repo"
                    @click="openPreview('repo')"
                  >
                    GitHub 仓库
                  </button>
                  <button
                    type="button"
                    class="link-btn"
                    data-action="preview-license"
                    @click="openPreview('license')"
                  >
                    许可证
                  </button>
                  <button
                    type="button"
                    class="link-btn"
                    data-action="preview-whats-new"
                    @click="openPreview('whatsNewCurrent')"
                  >
                    此版本新功能
                  </button>
                </div>
              </div>
            </div>

            <div class="settings-card update-card" data-card="update">
              <div class="update-main">
                <span class="icon-tile"><Icon name="download" :size="17" /></span>
                <span class="row-body update-copy">
                  <span class="row-title">
                    {{ updateHeadline }}
                    <span class="sim-chip">模拟</span>
                  </span>
                  <span class="update-detail">
                    {{ updateDetail }}
                    <button
                      v-if="phase === 'idle' || phase === 'upToDate'"
                      type="button"
                      class="inline-link"
                      data-action="simulate-check-failure"
                      title="模拟检查失败"
                      @click="simulateCheckFailure"
                    >
                      模拟失败
                    </button>
                  </span>
                </span>
                <span class="row-control update-action">
                  <span
                    v-if="phase === 'checking' || phase === 'verifying' || phase === 'installing'"
                    class="update-status"
                  >
                    <span class="spinner" aria-hidden="true"></span>
                    <span>{{ updateStatusLabel }}</span>
                  </span>
                  <template v-else-if="phase === 'done'">
                    <button
                      v-if="settings.showWhatsNew"
                      type="button"
                      class="btn btn-primary"
                      data-action="preview-latest-notes"
                      @click="openPreview('whatsNewLatest')"
                    >
                      查看新功能
                    </button>
                    <button
                      type="button"
                      class="btn btn-secondary"
                      data-action="check-update"
                      @click="checkUpdate"
                    >
                      再次检查
                    </button>
                  </template>
                  <button
                    v-else-if="phase === 'idle' || phase === 'upToDate'"
                    type="button"
                    class="btn btn-secondary"
                    data-action="check-update"
                    @click="checkUpdate"
                  >
                    {{ phase === 'upToDate' ? '再次检查' : '检查更新' }}
                  </button>
                  <button
                    v-else-if="phase === 'error'"
                    type="button"
                    class="btn btn-primary"
                    data-action="retry-check"
                    @click="checkUpdate"
                  >
                    重试
                  </button>
                  <button
                    v-else-if="phase === 'available'"
                    type="button"
                    class="btn btn-primary"
                    data-action="download-update"
                    @click="downloadUpdate"
                  >
                    下载更新
                  </button>
                  <button
                    v-else-if="phase === 'downloading'"
                    type="button"
                    class="btn btn-secondary"
                    data-action="cancel-download"
                    @click="cancelDownload"
                  >
                    取消
                  </button>
                  <button
                    v-else-if="phase === 'ready'"
                    type="button"
                    class="btn btn-primary"
                    data-action="install-update"
                    @click="installUpdate"
                  >
                    安装并重启
                  </button>
                </span>
              </div>

              <template v-if="phase === 'downloading' || phase === 'ready'">
                <div class="row-divider"></div>
                <div class="update-body">
                  <div
                    v-if="phase === 'downloading'"
                    class="progress"
                    role="progressbar"
                    aria-label="更新下载进度"
                    aria-valuemin="0"
                    aria-valuemax="100"
                    :aria-valuenow="progressPercent"
                  >
                    <span class="progress-inner" :style="{ width: `${progressPercent}%` }"></span>
                  </div>
                  <p v-else class="update-hint">
                    点击「安装并重启」后将模拟更新并重新启动 {{ APP_META.chineseName }}；当前页面不会退出。
                  </p>
                </div>
              </template>

              <div class="row-divider"></div>
              <button
                type="button"
                class="setting-row is-clickable whats-new-toggle"
                role="switch"
                :aria-checked="settings.showWhatsNew"
                data-setting="showWhatsNew"
                @click="toggleSetting('showWhatsNew')"
              >
                <span class="row-body"><span class="row-title">更新后显示新功能</span></span>
                <span class="row-control">
                  <span class="switch" :class="{ on: settings.showWhatsNew }" aria-hidden="true"></span>
                </span>
              </button>
            </div>
          </template>
        </div>
      </div>
    </section>

    <FontPickerDialog
      v-if="fontPicker"
      :kind="fontPicker"
      :current="fontPickerCurrent"
      @select="selectFont"
      @close="closeFontPicker"
    />

    <SettingsModal
      v-if="previewId && previewContent"
      :title="previewContent.title"
      :subtitle="previewContent.subtitle"
      @close="closePreview"
    >
      <div class="preview-content" :data-preview="previewId">
        <p v-for="paragraph in previewContent.paragraphs ?? []" :key="paragraph" class="preview-p">
          {{ paragraph }}
        </p>
        <ul v-if="previewContent.bullets" class="preview-bullets">
          <li v-for="item in previewContent.bullets" :key="item">{{ item }}</li>
        </ul>
        <ReleaseNotes
          v-if="previewContent.groups"
          :groups="previewContent.groups"
          :version="previewContent.version"
        />
        <button
          v-if="previewId === 'whatsNewLatest' && settings.showWhatsNew"
          type="button"
          class="quiet-link"
          data-action="disable-whats-new"
          @click="disableWhatsNewAuto"
        >
          不再自动显示
        </button>
        <pre v-if="previewContent.code" class="preview-code">{{ previewContent.code }}</pre>
        <p v-if="previewContent.note" class="preview-note">{{ previewContent.note }}</p>
      </div>
    </SettingsModal>
  </div>
</template>

<style scoped>
.settings-page {
  --sp-bg: var(--hover, #f7fafd);
  --sp-border: var(--line, #dce5ef);
  --sp-text: var(--ink, #1c2430);
  --sp-muted: var(--mut, #647082);
  --sp-soft: var(--soft, #a3aebb);
  --sp-blue: var(--blue, #1676d2);
  --sp-pale: var(--pale, #e3f0fd);
  --sp-row-hover: #f2f7fc;
  --sp-divider: #e9eff5;
  position: relative;
  display: flex;
  flex: 1 1 auto;
  gap: 10px;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
  padding: 10px;
  overflow: hidden;
  background: #f2f6fb;
  color: var(--sp-text);
  font-family: var(--rfm-font-sans, "Segoe UI", "Microsoft YaHei UI", sans-serif);
  font-size: var(--rfm-s, var(--s, 14px));
  line-height: 1.45;
  box-sizing: border-box;
}

.settings-page *,
.settings-page *::before,
.settings-page *::after {
  box-sizing: border-box;
}

.settings-nav {
  display: flex;
  flex-direction: column;
  gap: 4px;
  flex: none;
  width: 208px;
  height: 100%;
  padding: 12px 0;
  overflow: hidden;
  background: var(--sp-bg);
  border: 1px solid var(--sp-border);
  border-radius: 14px;
}

.nav-item {
  display: flex;
  align-items: center;
  gap: 10px;
  flex: none;
  height: 38px;
  margin: 0 10px;
  padding: 0 12px;
  border-radius: 10px;
  background: transparent;
  color: var(--sp-text);
  font-size: 0.964em;
  font-weight: 400;
  text-align: left;
  white-space: nowrap;
  cursor: pointer;
  transition: background 0.15s ease, color 0.15s ease;
}

.nav-item:hover {
  background: #eaf2fb;
}

.nav-item.active {
  background: var(--sp-pale);
  color: var(--sp-blue);
  font-weight: 500;
}

.nav-item:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: -2px;
}

.nav-divider {
  flex: none;
  height: 1px;
  margin: 8px 16px;
  background: var(--sp-divider);
}

.settings-content {
  flex: 1;
  min-width: 0;
  min-height: 0;
  height: 100%;
  overflow-x: hidden;
  overflow-y: auto;
  background: #ffffff;
  border: 1px solid var(--sp-border);
  border-radius: 14px;
  outline: none;
  scrollbar-width: thin;
}

.settings-content:focus-visible {
  box-shadow: 0 0 0 2px rgba(22, 118, 210, 0.22) inset;
}

.settings-inner {
  width: 100%;
  max-width: 860px;
  padding: 48px 44px 36px;
}

.settings-view {
  animation: settings-view-in 0.16s ease;
}

@keyframes settings-view-in {
  from {
    opacity: 0;
    transform: translateY(4px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

.settings-title {
  margin: 0;
  font-size: 2em;
  font-weight: 700;
  line-height: 1.35;
  color: var(--sp-text);
}

.settings-card {
  margin-top: 22px;
  overflow: hidden;
  background: #ffffff;
  border: 1px solid var(--sp-border);
  border-radius: 14px;
  box-shadow: 0 1px 2px rgba(24, 45, 72, 0.04);
}

.setting-row {
  display: flex;
  align-items: center;
  gap: 14px;
  width: 100%;
  min-height: 64px;
  padding: 12px 20px;
  background: transparent;
  color: var(--sp-text);
  text-align: left;
}

.setting-row.is-clickable {
  cursor: pointer;
  transition: background 0.15s ease;
}

.setting-row.is-clickable:hover {
  background: var(--sp-row-hover);
}

.setting-row.is-clickable:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: -2px;
}

.setting-row.is-clickable:focus-visible .switch {
  box-shadow: 0 0 0 3px rgba(22, 118, 210, 0.22);
}

.icon-tile {
  display: grid;
  place-items: center;
  flex: none;
  width: 34px;
  height: 34px;
  border-radius: 9px;
  background: #f1f6fc;
  color: #536177;
}

.row-body {
  display: flex;
  flex-direction: column;
  gap: 3px;
  flex: 1;
  min-width: 0;
}

.row-title {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: var(--sp-text);
  font-size: 1em;
  font-weight: 500;
  line-height: 1.42;
}

.row-title.dim {
  opacity: 0.45;
}

.row-desc {
  color: var(--sp-muted);
  font-size: 0.893em;
  line-height: 1.36;
  overflow-wrap: anywhere;
}

.row-desc.mono {
  font-family: var(--rfm-mono, "Cascadia Mono", Consolas, monospace);
  font-size: 0.893em;
}

.row-control {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  flex: none;
}

.row-divider {
  height: 1px;
  margin: 0 20px;
  background: var(--sp-divider);
}

.switch {
  position: relative;
  display: block;
  flex: none;
  width: 40px;
  height: 22px;
  border-radius: 999px;
  background: #c9d5e3;
  transition: background 0.18s ease;
}

.switch::after {
  content: "";
  position: absolute;
  top: 2px;
  left: 2px;
  width: 18px;
  height: 18px;
  border-radius: 50%;
  background: #ffffff;
  box-shadow: 0 1px 2px rgba(15, 23, 42, 0.2);
  transition: transform 0.18s ease;
}

.switch.on {
  background: var(--sp-blue);
}

.switch.on::after {
  transform: translateX(18px);
}

.theme-pill {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--sp-border);
  border-radius: 8px;
  background: #ffffff;
  color: var(--sp-muted);
  font-size: 0.929em;
  white-space: nowrap;
}

.theme-swatch {
  width: 12px;
  height: 12px;
  flex: none;
  border: 1px solid #c5d2e2;
  border-radius: 50%;
  background: linear-gradient(135deg, #ffffff 48%, var(--sp-blue) 48% 58%, #ffffff 58%);
}

.theme-pill :deep(.rfm-icon) {
  color: var(--sp-blue);
}

.select-trigger {
  display: inline-flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  width: 200px;
  max-width: 100%;
  height: 32px;
  padding: 0 10px;
  border: 1px solid var(--sp-border);
  border-radius: 8px;
  background: #ffffff;
  color: var(--sp-text);
  font-size: 0.929em;
  cursor: pointer;
  transition: background 0.15s ease, border-color 0.15s ease;
}

.select-trigger:hover {
  background: #f2f7fc;
  border-color: #cbd8e6;
}

.select-trigger:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 1px;
}

.select-value {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-align: left;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.select-chevron {
  display: inline-flex;
  flex: none;
  color: var(--sp-muted);
}

.appearance-preview {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 16px 20px 18px;
  background: #fbfcfe;
}

.preview-label {
  color: var(--sp-muted);
  font-size: 0.786em;
  font-weight: 500;
  letter-spacing: 0.02em;
}

.preview-ui {
  color: var(--sp-text);
  line-height: 1.45;
  overflow-wrap: anywhere;
}

.preview-mono {
  color: var(--sp-muted);
  line-height: 1.45;
  overflow-wrap: anywhere;
}

.btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 30px;
  padding: 0 12px;
  border: 1px solid transparent;
  border-radius: 8px;
  font-size: 0.929em;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: background 0.15s ease, border-color 0.15s ease, color 0.15s ease;
}

.btn:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 1px;
}

.btn-secondary {
  background: #ffffff;
  border-color: var(--sp-border);
  color: var(--sp-text);
}

.btn-secondary:hover {
  background: #f2f7fc;
}

.btn-secondary:active {
  background: #e7f0f9;
}

.btn-primary {
  background: var(--sp-blue);
  color: #ffffff;
  box-shadow: 0 1px 2px rgba(36, 84, 170, 0.16);
}

.btn-primary:hover {
  background: #1266b8;
}

.btn-primary:active {
  background: #0f57a0;
}

.btn:disabled {
  opacity: 0.5;
  cursor: default;
}

.link-btn {
  display: inline-flex;
  align-items: center;
  height: 24px;
  padding: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--sp-blue);
  font-size: 0.929em;
  white-space: nowrap;
  cursor: pointer;
}

.link-btn:hover {
  color: #1266b8;
  text-decoration: underline;
}

.link-btn:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 1px;
}

.about-info {
  display: flex;
  align-items: center;
  gap: 20px;
  margin-top: 24px;
}

.about-logo {
  display: grid;
  place-items: center;
  flex: none;
  width: 76px;
  height: 76px;
  border: 1px solid #cfe0f5;
  border-radius: 20px;
  background: #ffffff;
  box-shadow: 0 2px 6px rgba(24, 45, 72, 0.08);
}

.about-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex: 1;
  min-width: 0;
}

.about-name {
  color: var(--sp-text);
  font-size: 1.72em;
  font-weight: 700;
  line-height: 1.3;
}

.about-sub {
  color: var(--sp-muted);
  font-size: 0.964em;
}

.about-meta {
  margin-top: 5px;
  color: var(--sp-muted);
  font-size: 1em;
  line-height: 1.45;
}

.about-meta + .about-meta {
  margin-top: 2px;
}

.about-links {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  column-gap: 16px;
  row-gap: 4px;
  margin-top: 8px;
}

.update-card {
  margin-top: 22px;
}

.update-main {
  display: flex;
  align-items: center;
  gap: 14px;
  min-height: 72px;
  padding: 14px 20px;
}

.update-copy {
  gap: 4px;
}

.update-detail {
  color: var(--sp-muted);
  font-size: 0.929em;
  line-height: 1.4;
  overflow-wrap: anywhere;
}

.sim-chip {
  display: inline-flex;
  align-items: center;
  height: 17px;
  padding: 0 6px;
  border-radius: 5px;
  background: var(--sp-pale);
  color: var(--sp-blue);
  font-size: 0.714em;
  font-weight: 600;
  line-height: 1;
}

.update-status {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: var(--sp-muted);
  font-size: 0.929em;
  white-space: nowrap;
}

.spinner {
  flex: none;
  width: 16px;
  height: 16px;
  border: 2px solid var(--sp-border);
  border-top-color: var(--sp-blue);
  border-radius: 50%;
  animation: settings-spin 0.8s linear infinite;
}

@keyframes settings-spin {
  to {
    transform: rotate(360deg);
  }
}

.update-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 14px 20px 16px;
}

.progress {
  width: 100%;
  height: 6px;
  overflow: hidden;
  border-radius: 3px;
  background: var(--sp-pale);
}

.progress-inner {
  display: block;
  height: 100%;
  border-radius: 3px;
  background: var(--sp-blue);
  transition: width 0.15s linear;
}

.update-hint {
  margin: 0;
  color: var(--sp-muted);
  font-size: 0.893em;
  line-height: 1.45;
}

.whats-new-toggle {
  min-height: 60px;
}

.update-action {
  flex-wrap: wrap;
  gap: 8px;
}

.inline-link {
  margin-left: 6px;
  padding: 0;
  border-radius: 3px;
  background: transparent;
  color: var(--sp-muted);
  font-size: inherit;
  line-height: inherit;
  text-decoration: underline;
  text-underline-offset: 2px;
  white-space: nowrap;
  cursor: pointer;
  transition: color 0.15s ease;
}

.inline-link:hover {
  color: var(--sp-blue);
}

.inline-link:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 1px;
}

.quiet-link {
  align-self: flex-start;
  height: auto;
  padding: 0;
  border-radius: 3px;
  background: transparent;
  color: var(--sp-muted);
  font-size: 0.893em;
  line-height: 1.4;
  text-decoration: underline;
  text-underline-offset: 2px;
  cursor: pointer;
  transition: color 0.15s ease;
}

.quiet-link:hover {
  color: var(--sp-text);
}

.quiet-link:focus-visible {
  outline: 2px solid #6ba1fd;
  outline-offset: 1px;
}

.preview-content {
  display: flex;
  flex-direction: column;
  gap: 10px;
  color: var(--sp-text);
  font-size: 0.964em;
  line-height: 1.6;
}

.preview-p {
  margin: 0;
  color: var(--sp-muted);
}

.preview-bullets {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin: 0;
  padding-left: 1.3em;
  color: var(--sp-muted);
}

.preview-code {
  margin: 0;
  padding: 14px 16px;
  overflow-x: auto;
  border: 1px solid var(--sp-border);
  border-radius: 10px;
  background: #f6f8fb;
  color: var(--sp-text);
  font-family: var(--rfm-mono, "Cascadia Mono", Consolas, monospace);
  font-size: 0.893em;
  line-height: 1.55;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.preview-note {
  margin: 0;
  padding-top: 2px;
  color: var(--sp-muted);
  font-size: 0.857em;
}

@media (max-width: 712px) {
  .settings-page {
    flex-direction: column;
    gap: 8px;
    padding: 8px;
  }

  .settings-nav {
    flex-direction: row;
    align-items: center;
    gap: 4px;
    width: 100%;
    height: auto;
    padding: 6px;
    overflow-x: auto;
    overflow-y: hidden;
    border-radius: 12px;
  }

  .nav-item {
    flex: 1 0 auto;
    justify-content: center;
    gap: 6px;
    height: 34px;
    margin: 0;
    padding: 0 8px;
    font-size: 0.929em;
    border-radius: 8px;
  }

  .nav-divider {
    display: none;
  }

  .settings-content {
    height: auto;
    flex: 1;
    min-height: 0;
    border-radius: 12px;
  }

  .settings-inner {
    max-width: none;
    padding: 20px 16px 24px;
  }

  .settings-title {
    font-size: 1.7em;
  }

  .about-info {
    gap: 14px;
    margin-top: 16px;
  }

  .about-logo {
    width: 60px;
    height: 60px;
    border-radius: 16px;
  }

  .about-name {
    font-size: 1.45em;
  }
}

@media (max-width: 548px) {
  .settings-inner {
    padding: 16px 12px 20px;
  }

  .setting-row {
    flex-wrap: wrap;
    row-gap: 10px;
    padding: 12px 14px;
  }

  .row-control {
    width: 100%;
    margin-left: 0;
    justify-content: flex-start;
  }

  .setting-row.is-clickable .row-control {
    width: auto;
    margin-left: auto;
  }

  .row-divider {
    margin: 0 14px;
  }

  .select-trigger,
  .row-control .select-trigger {
    width: 100%;
  }

  .update-main {
    flex-wrap: wrap;
    row-gap: 10px;
    padding: 12px 14px;
  }

  .update-main .row-control {
    width: auto;
    margin-left: auto;
  }

  .update-body {
    padding: 12px 14px 14px;
  }

  .whats-new-toggle .row-control {
    width: auto;
    margin-left: auto;
  }

  .about-info {
    align-items: flex-start;
  }

  .about-links {
    column-gap: 12px;
  }

  .setting-row .row-body {
    flex-basis: calc(100% - 48px);
  }

  .setting-row.is-clickable .row-body {
    flex-basis: 0;
  }
}

@media (max-width: 480px) {
  .settings-nav {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    align-items: stretch;
    gap: 4px;
    padding: 5px;
    overflow: visible;
  }

  .nav-item {
    width: 100%;
    min-width: 0;
    height: 34px;
    justify-content: flex-start;
    gap: 6px;
    padding: 0 8px;
    font-size: 0.929em;
  }
}

@media (prefers-reduced-motion: reduce) {
  .settings-view {
    animation: none;
  }

  .nav-item,
  .switch,
  .switch::after,
  .select-trigger,
  .btn,
  .progress-inner {
    transition: none;
  }
}
</style>
