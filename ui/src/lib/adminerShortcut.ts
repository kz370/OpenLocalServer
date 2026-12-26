import { useEffect, useState } from 'react'

import { runCommand } from '@/core'

/** Core setting (app.db): whether to show the quick-open Adminer button in the window titlebar. */
export const ADMINER_TITLEBAR_KEY = 'adminer.titlebar_button'
const CACHE_KEY = 'ols.adminer_shortcut.v1'

export interface AdminerShortcutState {
  enabled: boolean
  installed: boolean
  running: boolean
  port: number
}

function readCache(): AdminerShortcutState {
  try {
    const raw = window.localStorage.getItem(CACHE_KEY)
    if (!raw) return { enabled: true, installed: false, running: false, port: 18080 }
    const parsed = JSON.parse(raw) as Partial<AdminerShortcutState>
    return {
      enabled: typeof parsed.enabled === 'boolean' ? parsed.enabled : true,
      installed: typeof parsed.installed === 'boolean' ? parsed.installed : false,
      running: false, // Wait for live service check to confirm running state.
      port: normalizePort(parsed.port),
    }
  } catch {
    return { enabled: true, installed: false, running: false, port: 18080 }
  }
}

function writeCache(next: AdminerShortcutState): void {
  try {
    window.localStorage.setItem(
      CACHE_KEY,
      JSON.stringify({ enabled: next.enabled, installed: next.installed, port: next.port }),
    )
  } catch {
    // ignore storage errors
  }
}

let state: AdminerShortcutState =
  typeof window !== 'undefined'
    ? readCache()
    : { enabled: true, installed: false, running: false, port: 18080 }
let pollTimer: number | null = null
const listeners = new Set<(s: AdminerShortcutState) => void>()

function publish(next: AdminerShortcutState) {
  state = next
  writeCache(next)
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

/** Uses allSettled so a missing optional setting never blocks live service status. */
export function refreshAdminerShortcutState(): Promise<void> {
  return Promise.allSettled([
    runCommand({ type: 'get_setting', key: ADMINER_TITLEBAR_KEY }),
    runCommand({ type: 'adminer_status' }),
    runCommand({ type: 'get_setting', key: 'adminer.port' }),
    runCommand({ type: 'list_services' }),
  ]).then(([btnRes, statusRes, portRes, svcRes]) => {
    const enabled =
      btnRes.status === 'fulfilled' && btnRes.value.type === 'setting'
        ? normalizeBool(btnRes.value.value)
        : state.enabled
    const installed =
      statusRes.status === 'fulfilled' && statusRes.value.type === 'adminer_status'
        ? statusRes.value.status.installed
        : state.installed
    const adminerSvc =
      svcRes.status === 'fulfilled' && svcRes.value.type === 'services'
        ? svcRes.value.services.find((s) => s.id === 'adminer')
        : undefined
    const running =
      svcRes.status === 'fulfilled' && svcRes.value.type === 'services'
        ? Boolean(adminerSvc?.running)
        : state.running
    const port =
      adminerSvc?.port && adminerSvc.port >= 1024
        ? adminerSvc.port
        : portRes.status === 'fulfilled' && portRes.value.type === 'setting'
          ? normalizePort(portRes.value.value)
          : state.port

    publish({ enabled, installed, running, port })
  })
}

function refreshRunningOnly(): void {
  void runCommand({ type: 'list_services' })
    .then((svcRes) => {
      if (svcRes.type !== 'services') return
      const adminerSvc = svcRes.services.find((s) => s.id === 'adminer')
      const nextInstalled = adminerSvc ? Boolean(adminerSvc.installed) : state.installed
      const nextRunning = Boolean(adminerSvc?.running)
      const nextPort =
        adminerSvc?.port && adminerSvc.port >= 1024 ? adminerSvc.port : state.port
      if (
        nextInstalled !== state.installed ||
        nextRunning !== state.running ||
        nextPort !== state.port
      ) {
        publish({ ...state, installed: nextInstalled, running: nextRunning, port: nextPort })
      }
    })
    .catch(() => undefined)
}

function ensurePolling(): void {
  if (pollTimer !== null || typeof window === 'undefined') return
  const onFocus = () => refreshRunningOnly()
  window.addEventListener('focus', onFocus)
  pollTimer = window.setInterval(() => {
    if (listeners.size === 0) {
      window.removeEventListener('focus', onFocus)
      if (pollTimer !== null) {
        window.clearInterval(pollTimer)
        pollTimer = null
      }
      return
    }
    refreshRunningOnly()
  }, 2000)
}

/** Live titlebar Adminer shortcut state (cached for instant frame-1 render + live running state). */
export function useAdminerShortcutState(): AdminerShortcutState {
  const [snap, setSnap] = useState<AdminerShortcutState>(state)
  useEffect(() => {
    listeners.add(setSnap)
    void refreshAdminerShortcutState()
    ensurePolling()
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
