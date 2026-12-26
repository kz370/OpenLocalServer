import { useEffect, useState } from 'react'

import { runCommand } from '@/core'

/** Core setting (app.db): whether to show the quick-open Adminer button in the window titlebar. */
export const ADMINER_TITLEBAR_KEY = 'adminer.titlebar_button'

export interface AdminerShortcutState {
  enabled: boolean
  installed: boolean
  port: number
}

let state: AdminerShortcutState = {
  enabled: true,
  installed: false,
  port: 18080,
}
let loaded: Promise<void> | null = null
const listeners = new Set<(s: AdminerShortcutState) => void>()

function publish(next: AdminerShortcutState) {
  state = next
  for (const l of listeners) l(next)
}

function normalizeBool(val: unknown): boolean {
  if (typeof val === 'boolean') return val
  if (val === 'false' || val === 0) return false
  return true
}

function normalizePort(val: unknown): number {
  const n = typeof val === 'number' ? val : Number(val)
  if (Number.isInteger(n) && n >= 1024 && n <= 65535) return n
  return 18080
}

export function refreshAdminerShortcutState(): Promise<void> {
  return Promise.all([
    runCommand({ type: 'get_setting', key: ADMINER_TITLEBAR_KEY }),
    runCommand({ type: 'adminer_status' }),
    runCommand({ type: 'get_setting', key: 'adminer.port' }),
  ])
    .then(([btnRes, statusRes, portRes]) => {
      publish({
        enabled: btnRes.type === 'setting' ? normalizeBool(btnRes.value) : true,
        installed: statusRes.type === 'adminer_status' ? statusRes.status.installed : false,
        port: portRes.type === 'setting' ? normalizePort(portRes.value) : 18080,
      })
    })
    .catch(() => {
      loaded = null
    })
}

function ensureLoaded(): Promise<void> {
  if (!loaded) loaded = refreshAdminerShortcutState()
  return loaded
}

/** Live titlebar Adminer shortcut state (visibility + installed check + port). */
export function useAdminerShortcutState(): AdminerShortcutState {
  const [snap, setSnap] = useState<AdminerShortcutState>(state)
  useEffect(() => {
    listeners.add(setSnap)
    void ensureLoaded()
    return () => {
      listeners.delete(setSnap)
    }
  }, [])
  return snap
}

/** Updates the titlebar button setting immediately and persists it to app.db. */
export async function setAdminerTitlebarEnabled(next: boolean): Promise<void> {
  const before = state
  publish({ ...state, enabled: next })
  try {
    await runCommand({ type: 'set_setting', key: ADMINER_TITLEBAR_KEY, value: next })
  } catch (err) {
    publish(before)
    throw err
  }
}

/** Keeps cached port in sync when the user changes Adminer's port in Customize Adminer. */
export function setAdminerShortcutPort(port: number): void {
  if (Number.isInteger(port) && port >= 1024 && port <= 65535) {
    publish({ ...state, port })
  }
}
