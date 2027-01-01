import { describe, expect, it } from 'vitest';
import { createSimulation } from './useSimulation';

describe('useSimulation', () => {
  it('scopes permission failure to a tab and derives canUp from the directory', () => {
    const sim = createSimulation();
    sim.triggerPermission(3, 'serve1', '/home/demo/projects');
    expect(sim.state.permission).toEqual({
      tabKey: 3,
      server: 'serve1',
      cwd: '/home/demo/projects',
      canUp: true,
    });
    sim.clearPermissionForTab(2);
    expect(sim.state.permission).not.toBeNull();
    sim.clearPermissionForTab(3);
    expect(sim.state.permission).toBeNull();

    sim.triggerPermission(1, 'serve1', '/');
    expect(sim.state.permission?.canUp).toBe(false);
    sim.clearPermissionForServer('dev-box');
    expect(sim.state.permission).not.toBeNull();
    sim.clearPermissionForServer('serve1');
    expect(sim.state.permission).toBeNull();
  });

  it('tracks reconnect per server and clears only the matching server', () => {
    const sim = createSimulation();
    sim.startReconnect('serve1');
    expect(sim.state.reconnect).toEqual({ server: 'serve1' });
    sim.clearReconnect('dev-box');
    expect(sim.state.reconnect).toEqual({ server: 'serve1' });
    sim.clearReconnect('serve1');
    expect(sim.state.reconnect).toBeNull();
  });

  it('opens and closes whole-window failure modals', () => {
    const sim = createSimulation();
    expect(sim.state.modal).toBeNull();
    sim.openModal('recovery');
    expect(sim.state.modal).toBe('recovery');
    sim.openModal('crash');
    expect(sim.state.modal).toBe('crash');
    sim.closeModal();
    expect(sim.state.modal).toBeNull();
  });

  it('counts simulated terminals per server and ends them selectively or all', () => {
    const sim = createSimulation();
    sim.addTerminal('serve1');
    sim.addTerminal('serve1');
    sim.addTerminal('dev-box', 3);
    sim.addTerminal('', 2);
    sim.addTerminal('lab', 0);
    expect(sim.terminalCount('serve1')).toBe(2);
    expect(sim.terminalCount('dev-box')).toBe(3);
    expect(sim.totalTerminals()).toBe(5);

    expect(sim.endTerminals('serve1')).toBe(2);
    expect(sim.terminalCount('serve1')).toBe(0);
    expect(sim.totalTerminals()).toBe(3);

    expect(sim.endTerminals()).toBe(3);
    expect(sim.totalTerminals()).toBe(0);
    expect(sim.endTerminals()).toBe(0);
  });

  it('resets all failure states and terminals', () => {
    const sim = createSimulation();
    sim.triggerPermission(1, 'serve1', '/home/demo');
    sim.startReconnect('dev-box');
    sim.openModal('crash');
    sim.addTerminal('serve1', 2);
    sim.reset();
    expect(sim.state.permission).toBeNull();
    expect(sim.state.reconnect).toBeNull();
    expect(sim.state.modal).toBeNull();
    expect(sim.totalTerminals()).toBe(0);
  });
});
