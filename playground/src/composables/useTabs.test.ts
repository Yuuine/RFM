import { describe, expect, it } from 'vitest';
import { createActivity } from '../model/activity';
import { useTabs } from './useTabs';

function setup() {
  const activity = createActivity();
  const tabs = useTabs(() => activity);
  return { activity, ...tabs };
}

describe('useTabs', () => {
  it('starts with serve1 home (projects selected) and dev-box projects', () => {
    const { activeTab, activeSession, tabs, summaries } = setup();
    expect(tabs.value.map((t) => [t.kind, t.server])).toEqual([
      ['file', 'serve1'],
      ['file', 'dev-box'],
    ]);
    expect(activeTab.value.server).toBe('serve1');
    expect(activeSession.value?.cwd).toBe('/home/demo');
    expect(activeSession.value?.selected).toEqual(['projects']);
    expect(tabs.value[1]?.session?.cwd).toBe('/home/demo/projects');
    expect(tabs.value[1]?.session?.selected).toEqual([]);
    expect(summaries.value.map((s) => s.online)).toEqual([true, true]);
  });

  it('keeps sessions isolated and reports whether the active tab changed', () => {
    const { activeSession, select, tabs } = setup();
    const devKey = tabs.value[1]?.key ?? 0;
    expect(select(devKey)).toBe(true);
    expect(activeSession.value?.server).toBe('dev-box');
    expect(select(devKey)).toBe(false);
    expect(select(999)).toBe(false);

    activeSession.value?.create('dev-only', true);
    const serve = tabs.value[0]?.session;
    expect(serve?.exists('dev-only')).toBe(false);
  });

  it('closes tabs, activates a neighbour and refuses to close the last one', () => {
    const { activeTab, close, tabs } = setup();
    const [serve] = tabs.value;
    expect(serve).toBeTruthy();
    expect(close(serve!.key)).toBe(true);
    expect(tabs.value.map((t) => t.server)).toEqual(['dev-box']);
    expect(activeTab.value.server).toBe('dev-box');
    expect(close(activeTab.value.key)).toBe(false);
    expect(tabs.value.length).toBe(1);
  });

  it('switches to an open server and reuses its session on reconnect', () => {
    const { connect, close, tabs, activeTab, activeSession } = setup();
    expect(connect('lab')).toBe(true);
    const labKey = activeTab.value.key;
    expect(tabs.value.map((t) => t.server)).toEqual(['serve1', 'dev-box', 'lab']);
    expect(activeTab.value.server).toBe('lab');
    activeSession.value?.create('lab-note.txt', false, 10);
    expect(connect('lab')).toBe(false);

    close(labKey);
    expect(tabs.value.map((t) => t.server)).toEqual(['serve1', 'dev-box']);
    expect(connect('lab')).toBe(true);
    expect(tabs.value.map((t) => t.server)).toEqual(['serve1', 'dev-box', 'lab']);
    expect(activeSession.value?.exists('lab-note.txt')).toBe(true);

    const serveKey = tabs.value[0]!.key;
    expect(connect('serve1')).toBe(true);
    expect(activeTab.value.key).toBe(serveKey);
  });

  it('opens a single settings tab and a single connections tab', () => {
    const { openSettings, openConnections, tabs, activeTab, activeSession, select } = setup();
    expect(openSettings()).toBe(true);
    expect(activeTab.value.kind).toBe('settings');
    expect(activeSession.value).toBeNull();
    expect(tabs.value.map((t) => t.kind)).toEqual(['file', 'file', 'settings']);

    expect(openSettings()).toBe(false);
    expect(tabs.value.filter((t) => t.kind === 'settings')).toHaveLength(1);

    expect(openConnections()).toBe(true);
    expect(activeTab.value.kind).toBe('connections');
    expect(tabs.value.map((t) => t.kind)).toEqual(['file', 'file', 'settings', 'connections']);
    expect(openConnections()).toBe(false);

    const settingsKey = tabs.value.find((t) => t.kind === 'settings')!.key;
    expect(select(settingsKey)).toBe(true);
    expect(activeTab.value.kind).toBe('settings');
    expect(openSettings()).toBe(false);

    openConnections();
    expect(tabs.value.filter((t) => t.kind === 'connections')).toHaveLength(1);
  });

  it('reorders tabs and resets away from temporary pages', () => {
    const { move, openSettings, openConnections, reset, tabs, activeTab, activeSession } = setup();
    const [serve, dev] = tabs.value;
    move(dev!.key, serve!.key);
    expect(tabs.value.map((t) => t.server)).toEqual(['dev-box', 'serve1']);
    move(serve!.key, dev!.key);
    expect(tabs.value.map((t) => t.server)).toEqual(['serve1', 'dev-box']);
    move(999, serve!.key);
    expect(tabs.value.map((t) => t.server)).toEqual(['serve1', 'dev-box']);

    openSettings();
    openConnections();
    reset();
    expect(tabs.value.map((t) => t.kind)).toEqual(['file', 'file']);
    expect(tabs.value.map((t) => t.server)).toEqual(['serve1', 'dev-box']);
    expect(activeTab.value.server).toBe('serve1');
    expect(activeSession.value?.selected).toEqual(['projects']);
  });

  it('opens only a single connections tab without rebuilding sample file sessions', () => {
    const { openConnectionsOnly, tabs, activeTab, activeSession, connect, openSettings } = setup();
    activeSession.value?.create('before-close.txt', false, 4);
    connect('lab');
    openSettings();
    expect(tabs.value.map((t) => t.kind)).toEqual(['file', 'file', 'file', 'settings']);

    openConnectionsOnly();
    expect(tabs.value.map((t) => [t.kind, t.server])).toEqual([['connections', '连接']]);
    expect(activeTab.value.kind).toBe('connections');
    expect(activeSession.value).toBeNull();

    // 会话缓存被丢弃：重新连接同一服务器得到全新会话，而不是旧会话的残留状态。
    expect(connect('serve1')).toBe(true);
    expect(tabs.value.map((t) => t.kind)).toEqual(['connections', 'file']);
    expect(activeTab.value.server).toBe('serve1');
    expect(activeSession.value?.exists('before-close.txt')).toBe(false);
  });

  it('reuses the existing connections tab when collapsing to connections only', () => {
    const { openConnections, openConnectionsOnly, tabs, activeTab } = setup();
    openConnections();
    const connKey = activeTab.value.key;
    openConnectionsOnly();
    expect(tabs.value).toHaveLength(1);
    expect(tabs.value[0]?.kind).toBe('connections');
    expect(tabs.value[0]?.key).toBe(connKey);
    expect(activeTab.value.key).toBe(connKey);
  });

  it('allows closing tabs down to one but refuses closing the last tab', () => {
    const { openConnections, close, tabs, activeTab } = setup();
    openConnections();
    const first = tabs.value[0]!.key;
    expect(close(first)).toBe(true);
    expect(tabs.value.map((t) => t.kind)).toEqual(['file', 'connections']);
    const fileKey = tabs.value.find((t) => t.kind === 'file')!.key;
    expect(close(fileKey)).toBe(true);
    expect(tabs.value.map((t) => t.kind)).toEqual(['connections']);
    expect(close(activeTab.value.key)).toBe(false);
    expect(tabs.value).toHaveLength(1);
  });

  it('reflects connection state in tab summaries and resets to the initial tabs', () => {
    const { activity, summaries, reset, activeTab, tabs, connect } = setup();
    activity.disconnect('serve1');
    expect(summaries.value.find((s) => s.server === 'serve1')?.online).toBe(false);
    expect(summaries.value.find((s) => s.server === 'dev-box')?.online).toBe(true);
    activity.reconnect('serve1');
    expect(summaries.value.find((s) => s.server === 'serve1')?.online).toBe(true);

    connect('lab');
    activeTab.value.session?.create('temp.txt', false, 1);
    reset();
    expect(tabs.value.map((t) => t.server)).toEqual(['serve1', 'dev-box']);
    expect(activeTab.value.server).toBe('serve1');
    expect(activeTab.value.session?.selected).toEqual(['projects']);
  });
});
