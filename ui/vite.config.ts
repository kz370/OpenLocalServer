import path from 'node:path'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// https://vite.dev/config/
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      '@': path.resolve(import.meta.dirname, './src'),
    },
  },
  clearScreen: false,
  build: {
    // Tauri loads assets from local disk, so chunk size only affects parse time,
    // not download. Only split standalone zero-React-dep vendor libs (CodeMirror, xterm);
    // splitting react/icons into separate manual chunks causes circular chunk imports
    // in rolldown and `Cannot access '<id>' before initialization` TDZ errors at runtime.
    chunkSizeWarningLimit: 2400,
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            { name: 'vendor-codemirror', test: /node_modules[\\/](@codemirror|@lezer|codemirror|@marijn|style-mod|w3c-keyname|crelt)[\\/]/ },
            { name: 'vendor-xterm', test: /node_modules[\\/]@xterm[\\/]/ },
          ],
        },
      },
    },
  },
  server: {
    port: 1420,
    strictPort: true,
  },
})
