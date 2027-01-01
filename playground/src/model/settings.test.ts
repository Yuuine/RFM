import { describe, expect, it } from 'vitest'
import { isReactive } from 'vue'
import { createSettings, fontSize } from './settings'

describe('settings model', () => {
  it('creates a reactive settings object with the prototype defaults', () => {
    const settings = createSettings()
    expect(isReactive(settings)).toBe(true)
    expect(settings).toEqual({
      hidden: false,
      rememberWindow: true,
      rememberTabs: true,
      showPermission: true,
      permissionFormat: 'numeric',
      fontLevel: 2,
      uiFont: '',
      monoFont: '',
      showWhatsNew: true,
    })
    settings.hidden = true
    expect(settings.hidden).toBe(true)
    expect(createSettings().hidden).toBe(false)
  })

  it('maps the five font levels to 13..17px with level 2 as the 14px baseline', () => {
    expect([1, 2, 3, 4, 5].map(fontSize)).toEqual([13, 14, 15, 16, 17])
    expect(fontSize(2)).toBe(14)
  })

  it('clamps out-of-range levels and falls back to the baseline for non-finite input', () => {
    expect(fontSize(0)).toBe(13)
    expect(fontSize(-3)).toBe(13)
    expect(fontSize(6)).toBe(17)
    expect(fontSize(99)).toBe(17)
    expect(fontSize(2.9)).toBe(14)
    expect(fontSize(Number.NaN)).toBe(14)
    expect(fontSize(Number.POSITIVE_INFINITY)).toBe(14)
  })
})
