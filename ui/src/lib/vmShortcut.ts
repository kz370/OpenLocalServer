import { useEffect, useState } from 'react'

import { runCommand } from '@/core'

/** Core setting (app.db): where the main app shows the Version Manager quick-open button. */
export const VM_SHORTCUT_KEY = 'ui.version_manager.shortcut'

export type VmShortcutPlacement = 'runtimes' | 'titlebar' | 'both'

let placement: VmShortcutPlacement = 'runtimes'
let loaded: Promise<void> | null = null
const listeners = new Set<(v: VmShortcutPlacement) => void>()

function normalize(val: unknown): VmShortcutPlacement {
  if (val === 'titlebar' || val === 'both' || val === 'runtimes') return val
  return 'runtimes'
}

function publish(v: VmShortcutPlacement) {
  placement = v
  for (const l of listeners) l(v)
}

function load(): Promise<void> {
  if (!loaded) {
    loaded = runCommand({ type: 'get_setting', key: VM_SHORTCUT_KEY })
      .then((r) => {
        if (r.type === 'setting') publish(normalize(r.value))
      })
      .catch(() => {
        loaded = null
      })
  }
  return loaded
}

/** Current placement of the Version Manager quick-open button. Updates live when Settings changes it. */
export function useVmShortcutPlacement(): VmShortcutPlacement {
  const [state, setState] = useState<VmShortcutPlacement>(placement)
  useEffect(() => {
    listeners.add(setState)
    void load()
    return () => {
      listeners.delete(setState)
    }
  }, [])
  return state
}

/** Saves the shortcut placement. Applies immediately; reverts and rethrows on failure. */
export async function setVmShortcutPlacement(next: VmShortcutPlacement): Promise<void> {
  const before = placement
  publish(next)
  try {
    await runCommand({ type: 'set_setting', key: VM_SHORTCUT_KEY, value: next })
  } catch (err) {
    publish(before)
    throw err
  }
}
