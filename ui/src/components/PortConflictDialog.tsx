import { AlertTriangle, ShieldAlert } from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Dialog } from '@/components/ui/dialog'
import { type Diagnostic, type PortConflictInfo, runCommand } from '@/core'

export function PortConflictDialog({
  info,
  serviceName,
  serviceKind,
  onClose,
  onFreed,
  onUseTempPort,
}: {
  info: PortConflictInfo | null
  serviceName: string
  serviceKind: string
  onClose: () => void
  onFreed: (port: number) => Promise<void> | void
  onUseTempPort: (port: number) => Promise<void> | void
}) {
  const [busy, setBusy] = useState<'free' | 'temp' | null>(null)
  const [error, setError] = useState<string | null>(null)

  if (!info) return null

  const isOtherOls = info.held_by_other_ols_user
  const isOtherUser = Boolean(info.held_by_other_user) || isOtherOls
  const canFree = !isOtherUser && info.can_free_port
  const canUseTemp = serviceKind !== 'web' && info.next_available_port !== null
  const tempPort = info.next_available_port

  async function handleFreePort() {
    if (!info || !canFree) return
    setBusy('free')
    setError(null)
    try {
      await runCommand({ type: 'free_port', port: info.port })
      await onFreed(info.port)
      onClose()
    } catch (err) {
      const diag = err as Partial<Diagnostic>
      setError(diag?.problem || (err instanceof Error ? err.message : String(err)))
    } finally {
      setBusy(null)
    }
  }

  async function handleTempPort() {
    if (!info || tempPort === null) return
    setBusy('temp')
    setError(null)
    try {
      await onUseTempPort(tempPort)
      onClose()
    } catch (err) {
      const diag = err as Partial<Diagnostic>
      setError(diag?.problem || (err instanceof Error ? err.message : String(err)))
    } finally {
      setBusy(null)
    }
  }

  return (
    <Dialog
      open
      onClose={() => {
        if (!busy) {
          setError(null)
          onClose()
        }
      }}
      title={`Port ${info.port} is in use`}
    >
      <div className="space-y-4">
        <div className="flex items-start gap-3 rounded-xl border border-amber-500/30 bg-amber-500/10 p-3 text-sm">
          <AlertTriangle className="mt-0.5 size-4 shrink-0 text-amber-500" />
          <div className="space-y-1">
            <p className="font-medium text-foreground">{info.message}</p>
            {info.owner_user && (
              <p className="text-xs text-muted-foreground">Account: {info.owner_user}</p>
            )}
            <p className="text-xs text-muted-foreground">
              {isOtherUser
                ? `${serviceName} cannot close a process belonging to another Windows account.`
                : canFree
                  ? `Freeing the port requests Windows administrator approval (UAC). If cancelled, the process stays running.`
                  : `This process owner could not be confirmed as your account, so OLS will not close it.`}
            </p>
          </div>
        </div>

        {error && (
          <div className="rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive">
            {error}
          </div>
        )}

        <div className="flex flex-wrap items-center justify-end gap-2">
          <Button variant="ghost" size="sm" disabled={busy !== null} onClick={onClose}>
            Cancel
          </Button>
          {canUseTemp && tempPort !== null && (
            <Button
              variant={!canFree ? 'default' : 'outline'}
              size="sm"
              disabled={busy !== null}
              onClick={handleTempPort}
            >
              {busy === 'temp' ? 'Starting…' : `Use next available port (${tempPort})`}
            </Button>
          )}
          {canFree && (
            <Button size="sm" variant="destructive" disabled={busy !== null} onClick={handleFreePort}>
              <ShieldAlert className="size-3.5" />
              {busy === 'free' ? 'Waiting for UAC…' : 'Free port'}
            </Button>
          )}
        </div>
      </div>
    </Dialog>
  )
}
