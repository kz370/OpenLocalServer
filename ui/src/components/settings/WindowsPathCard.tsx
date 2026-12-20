import { invoke } from '@tauri-apps/api/core'
import { Loader2, Plus, Terminal, Trash2 } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { confirmAction } from '@/lib/confirm'
import { notify } from '@/lib/notify'
import type { PathStatus } from '@/version-manager/api'

/**
 * Main app control (Settings → Resources) to completely remove OLS from both
 * User and System Windows PATH (always via elevated UAC prompt) or add it back.
 */
export function WindowsPathCard() {
  const [status, setStatus] = useState<PathStatus | null>(null)
  const [busy, setBusy] = useState(false)

  const refresh = useCallback(async () => {
    try {
      const next = await invoke<PathStatus>('pathmgr_status')
      setStatus(next)
    } catch {
      // Leave null if unavailable (e.g. non-Windows).
    }
  }, [])

  useEffect(() => {
    void refresh()
  }, [refresh])

  const inPath = status?.path_ok ?? false

  const handleRemove = async () => {
    const ok = await confirmAction(
      'This removes OLS from both your User and System Windows PATH.\n\nWindows will ask for administrator permission (UAC). Your installed runtimes, sites, and databases will NOT be deleted.',
      'Remove OLS from Windows PATH?',
      'Remove from PATH (Admin)',
    )
    if (!ok) return
    setBusy(true)
    try {
      const next = await invoke<PathStatus>('pathmgr_revert_all')
      setStatus(next)
      notify.success('Removed OLS from Windows PATH. Open a new terminal to apply.')
    } catch (err) {
      const d = err as { problem?: string; cause?: string }
      notify.error(d?.problem || 'Could not remove OLS from Windows PATH.', {
        details: d?.cause || String(err),
      })
    } finally {
      setBusy(false)
    }
  }

  const handleAdd = async () => {
    setBusy(true)
    try {
      const next = await invoke<PathStatus>('pathmgr_repair')
      setStatus(next)
      notify.success('Added OLS back to your Windows PATH. Open a new terminal to apply.')
    } catch (err) {
      const d = err as { problem?: string; cause?: string }
      notify.error(d?.problem || 'Could not add OLS to Windows PATH.', {
        details: d?.cause || String(err),
      })
    } finally {
      setBusy(false)
    }
  }

  return (
    <Card>
      <CardHeader className="pb-2">
        <CardTitle className="flex items-center gap-2 text-sm">
          <Terminal className="size-4 text-primary" />
          Windows PATH
        </CardTitle>
        <CardDescription>
          {status === null
            ? 'Checking whether OLS is registered on your Windows PATH…'
            : inPath
              ? status.system_priority
                ? 'OLS is registered on both User and System Windows PATH. Removing requires administrator approval (UAC).'
                : 'OLS is registered on your Windows PATH. Removing clears both User and System entries with administrator approval (UAC).'
              : 'OLS is not currently on your Windows PATH. Installed runtimes are still on disk.'}
        </CardDescription>
      </CardHeader>
      <CardContent className="flex items-center justify-end gap-2">
        {inPath ? (
          <Button
            size="sm"
            variant="outline"
            disabled={busy || status === null}
            onClick={() => void handleRemove()}
            className="gap-1.5 border-destructive/40 text-destructive hover:bg-destructive/10 hover:text-destructive"
          >
            {busy ? <Loader2 className="size-3.5 animate-spin" /> : <Trash2 className="size-3.5" />}
            {busy ? 'Removing from PATH…' : 'Remove from PATH…'}
          </Button>
        ) : (
          <Button
            size="sm"
            variant="outline"
            disabled={busy || status === null}
            onClick={() => void handleAdd()}
            className="gap-1.5"
          >
            {busy ? <Loader2 className="size-3.5 animate-spin" /> : <Plus className="size-3.5" />}
            {busy ? 'Adding to PATH…' : 'Add to PATH'}
          </Button>
        )}
      </CardContent>
    </Card>
  )
}
