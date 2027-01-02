import './theme.css'
import { createApp } from 'vue'
import theme from '../../themes/rfm-light.json'

const light = theme.themes.find((item) => item.name === 'RFM Light') ?? theme.themes[0]

if (light) {
  const colors = light.colors
  const rootStyle = document.documentElement.style
  const cssVars: Record<string, string> = {
    '--blue': colors['primary.background'],
    '--ink': colors['foreground'],
    '--mut': colors['muted.foreground'],
    '--soft': colors['disabled.foreground'],
    '--line': colors['border'],
    '--pale': colors['selection.background'],
    '--hover': colors['secondary.hover.background'],
  }

  for (const [name, value] of Object.entries(cssVars)) {
    rootStyle.setProperty(name, value)
  }
  rootStyle.setProperty('--s', `${light['font.size']}px`)
  rootStyle.setProperty('--radius-sm', `${light.radius}px`)
  rootStyle.setProperty('--radius-lg', `${light['radius.lg']}px`)
}

void import('./App.vue').then(({ default: App }) => {
  createApp(App).mount('#app')
})
