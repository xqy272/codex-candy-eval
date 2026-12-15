import { createApp, h } from 'vue'
import { ZConfigProvider } from '@codex-proxy/ui'
import { zhHans } from '@codex-proxy/ui/locale'
import { applyTheme, createTheme } from '@codex-proxy/ui/theme'
import '@codex-proxy/ui/styles.css'
import App from './App.vue'
import './style.css'
if (!getComputedStyle(document.documentElement).getPropertyValue('--z-color-border').trim()) {
  const scheme = matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'
  applyTheme(document.documentElement, createTheme({ scheme }))
}
createApp({render: () => h(ZConfigProvider, {locale:zhHans}, () => h(App))}).mount('#app')
