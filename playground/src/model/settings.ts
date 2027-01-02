import { reactive } from 'vue'
import visual from '../../../themes/rfm-visual.json'

export interface Settings {
  hidden: boolean
  rememberWindow: boolean
  rememberTabs: boolean
  showPermission: boolean
  permissionFormat: 'numeric' | 'rwx'
  fontLevel: 1 | 2 | 3 | 4 | 5
  uiFont: string
  monoFont: string
  showWhatsNew: boolean
}

// Levels 1..5: the shared meta size (13), body size (14), then 15/16/17.
const FONT_SIZES: readonly [number, number, number, number, number] = [
  visual.meta_size,
  visual.body_size,
  visual.body_size + 1,
  visual.body_size + 2,
  visual.body_size + 3,
]

/** Maps the five UI font levels to pixel sizes; level 2 is the 14px baseline. */
export function fontSize(level: number): number {
  const safe = Number.isFinite(level) ? Math.trunc(level) : 2
  const clamped = Math.min(5, Math.max(1, safe))
  return FONT_SIZES[clamped - 1] ?? visual.body_size
}

export function createSettings(): Settings {
  return reactive<Settings>({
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
}
