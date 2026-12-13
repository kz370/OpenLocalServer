import { useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'

import { applyThemeToDom, computeEffectiveOptions, computeEffectiveTokens } from '@/lib/theme/apply'
import { BUILTIN_PRESETS, DEFAULT_THEME_ID } from '@/lib/theme/presets'
import type { ThemeSettings } from '@/lib/theme/types'
import { DEFAULT_THEME_SETTINGS, validateThemeSettings } from '@/lib/theme/validation'
import { vmApi } from './api'

function getSystemMode(): 'light' | 'dark' {
  if (typeof window === 'undefined') return 'dark'
  return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'
}

/**
 * Syncs the standalone Version Manager window with the main app's saved theme
 * (`settings['appearance']` in SQLite) and live `ols:vm-theme-changed` events.
 */
export function useVmTheme(): 'light' | 'dark' {
  const [settings, setSettings] = useState<ThemeSettings>(DEFAULT_THEME_SETTINGS)
  const [systemMode, setSystemMode] = useState<'light' | 'dark'>(getSystemMode)

  const resolvedMode: 'light' | 'dark' =
    settings.mode === 'system' ? systemMode : settings.mode

  useEffect(() => {
    const preset =
      BUILTIN_PRESETS.find((p) => p.id === settings.presetId) ??
      BUILTIN_PRESETS.find((p) => p.id === DEFAULT_THEME_ID)!
    const tokens = computeEffectiveTokens(preset, resolvedMode, settings.overrides)
    const options = computeEffectiveOptions(preset, settings.overrides, resolvedMode)
    applyThemeToDom(tokens, options, resolvedMode)
  }, [settings, resolvedMode])

  useEffect(() => {
    let alive = true
    void vmApi
      .getTheme()
      .then((raw) => {
        if (!alive || !raw) return
        setSettings(validateThemeSettings(raw))
      })
      .catch(() => undefined)

    let unlisten: (() => void) | undefined
    void listen<unknown>('ols:vm-theme-changed', (event) => {
      if (!event.payload) return
      setSettings(validateThemeSettings(event.payload))
    })
      .then((fn) => {
        unlisten = fn
      })
      .catch(() => undefined)

    return () => {
      alive = false
      unlisten?.()
    }
  }, [])

  useEffect(() => {
    const mql = window.matchMedia('(prefers-color-scheme: dark)')
    const onChange = (e: MediaQueryListEvent) => setSystemMode(e.matches ? 'dark' : 'light')
    mql.addEventListener('change', onChange)
    return () => mql.removeEventListener('change', onChange)
  }, [])

  return resolvedMode
}
