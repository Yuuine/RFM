import { describe, expect, it } from 'vitest';
import { mapShellShortcut } from './shortcuts';

describe('shell shortcuts', () => {
  it('maps plain keys', () => {
    expect(mapShellShortcut({ key: 'Backspace' })).toBe('back');
    expect(mapShellShortcut({ key: 'F5' })).toBe('refresh');
    expect(mapShellShortcut({ key: 'F2' })).toBe('rename');
    expect(mapShellShortcut({ key: 'Delete' })).toBe('delete');
    expect(mapShellShortcut({ key: 'ArrowUp' })).toBe('prev');
    expect(mapShellShortcut({ key: 'ArrowDown' })).toBe('next');
    expect(mapShellShortcut({ key: 'Enter' })).toBe('open');
  });

  it('maps ctrl, ctrl+shift and alt combinations', () => {
    expect(mapShellShortcut({ key: 'f', ctrlKey: true })).toBe('search');
    expect(mapShellShortcut({ key: 'L', ctrlKey: true })).toBe('address');
    expect(mapShellShortcut({ key: 'a', ctrlKey: true })).toBe('all');
    expect(mapShellShortcut({ key: 'd', ctrlKey: true })).toBe('download');
    expect(mapShellShortcut({ key: 'j', ctrlKey: true })).toBe('jobs');
    expect(mapShellShortcut({ key: 'u', ctrlKey: true })).toBe('upload');
    expect(mapShellShortcut({ key: 'v', ctrlKey: true })).toBe('paste');
    expect(mapShellShortcut({ key: 'n', ctrlKey: true, shiftKey: true })).toBe('mkdir');
    expect(mapShellShortcut({ key: 'C', ctrlKey: true, shiftKey: true })).toBe('copy');
    expect(mapShellShortcut({ key: 'U', ctrlKey: true, shiftKey: true })).toBe('uploadFolder');
    expect(mapShellShortcut({ key: 'd', altKey: true })).toBe('address');
    expect(mapShellShortcut({ key: 'ArrowLeft', altKey: true })).toBe('back');
    expect(mapShellShortcut({ key: 'ArrowRight', altKey: true })).toBe('forward');
    expect(mapShellShortcut({ key: 'ArrowUp', altKey: true })).toBe('up');
  });

  it('requires exact modifiers so unrelated combinations pass through', () => {
    const cases: { key: string; ctrlKey?: boolean; altKey?: boolean; shiftKey?: boolean; metaKey?: boolean }[] = [
      { key: 'a' },
      { key: 'ArrowLeft' },
      { key: 'Tab' },
      { key: 'f', ctrlKey: true, shiftKey: true },
      { key: 'a', ctrlKey: true, shiftKey: true },
      { key: 'f', ctrlKey: true, altKey: true },
      { key: 'f', metaKey: true },
      { key: 'b', ctrlKey: true },
      { key: 'n', ctrlKey: true },
      { key: 'c', ctrlKey: true },
      { key: 'd', altKey: true, shiftKey: true },
      { key: 'ArrowDown', altKey: true },
      { key: 'Backspace', shiftKey: true },
      { key: 'Backspace', ctrlKey: true },
      { key: 'Enter', ctrlKey: true },
      { key: 'Enter', shiftKey: true },
      { key: 'F5', ctrlKey: true },
      { key: 'F2', shiftKey: true },
      { key: 'Delete', altKey: true },
      { key: 'Escape' },
    ];
    for (const input of cases) {
      expect(mapShellShortcut(input), JSON.stringify(input)).toBeNull();
    }
  });
});
