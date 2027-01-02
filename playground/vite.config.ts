import path from 'node:path'
import { fileURLToPath } from 'node:url'
import vue from '@vitejs/plugin-vue'
import { defineConfig } from 'vitest/config'

const rootDir = path.dirname(fileURLToPath(import.meta.url))
const repoRoot = path.resolve(rootDir, '..')

export default defineConfig({
  base: './',
  plugins: [vue()],
  server: {
    host: '127.0.0.1',
    port: 5173,
    fs: {
      strict: true,
      allow: [
        rootDir,
        path.join(repoRoot, 'themes', 'rfm-light.json'),
        path.join(repoRoot, 'themes', 'rfm-visual.json'),
        path.join(repoRoot, 'assets', 'app-icon.svg'),
      ],
    },
  },
  preview: {
    host: '127.0.0.1',
    port: 4173,
  },
  test: {
    include: ['src/**/*.test.ts'],
  },
})
