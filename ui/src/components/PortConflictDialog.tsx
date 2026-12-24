import { AlertTriangle, ShieldAlert } from 'lucide-react'
import { useEffect, useState } from 'react'

import { Spinner } from '@/components/Spinner'
import { Button } from '@/components/ui/button'
import { Dialog } from '@/components/ui/dialog'
import { type Diagnostic, type PortConflictInfo, runCommand } from '@/core'
import { notify } from '@/lib/notify'

const TEMP_PORT_START_TIMEOUT_MS = 20_000
const WEB_SERVER_IDS = new Set(['nginx', 'apache', 'caddy'])

interface CompanionPortMove {
  primaryLabel: string
  secondaryLabel: string
  port: number
  nextPort: number
  alsoInUse: boolean
}

export function PortConflictDialog({
  info,
  serviceId,
  serviceName,
  onClose,
  onFreed,
  onUseTempPort,
}: {
  info: PortConflictInfo | null
  serviceId?: string
  serviceName: string
  serviceKind?: string
  onClose: () => void
  onFreed: (port: number) => Promise<void> | void
  onUseTempPort: (port: number) => Promise<void> | void
}) {
  const [busy, setBusy] = useState<'free' | null>(null)
  const [elapsed, setElapsed] = useState(0)
  const [error, setError] = useState<string | null>(null)
  const [companion, setCompanion] = useState<CompanionPortMove | null>(null)

  useEffect(() => {
    setError(null)
    setElapsed(0)
    setCompanion(null)
    if (!info || !serviceId) return
    let alive = true
    const primaryNext = info.next_available_port
    const loadCompanion = async () => {
      if (WEB_SERVER_IDS.has(serviceId)) {
        const dash = await runCommand({ type: 'get_dashboard' }).catch(() => null)
        if (!alive || dash?.type !== 'dashboard') return
        const srv = dash.data.web.servers.find((s) => s.id === serviceId)
        const httpsPort = srv?.https_port ?? dash.data.web.https_port
        if (!httpsPort || httpsPort === info.port) return
        const res = await runCommand({ type: 'inspect_port_conflict', port: httpsPort }).catch(() => null)
        if (!alive || res?.type !== 'port_conflict') return
        const alsoInUse = res.info.status.status === 'in_use'
        if (alsoInUse || httpsPort === primaryNext) {
          const nextPort = res.info.next_available_port ?? httpsPort + 1
          setCompanion({
            primaryLabel: 'HTTP',
            secondaryLabel: 'HTTPS',
            port: httpsPort,
            nextPort,
            alsoInUse,
          })
        }
      } else if (serviceId === 'mailpit') {
        const smtpPort = 1025
        const res = await runCommand({ type: 'inspect_port_conflict', port: smtpPort }).catch(() => null)
        if (!alive || res?.type !== 'port_conflict') return
        const alsoInUse = res.info.status.status === 'in_use'
        const nextPort = res.info.next_available_port ?? smtpPort + 1
        setCompanion({
          primaryLabel: 'UI',
          secondaryLabel: 'SMTP',
          port: smtpPort,
          nextPort,
          alsoInUse,
        })
      }
    }
    void loadCompanion()
    return () => {
      alive = false
    }
  }, [info, serviceId])

  useEffect(() => {
    if (!busy) {
      setElapsed(0)
      return
    }
    const id = window.setInterval(() => setElapsed((s) => s + 1), 1000)
    return () => window.clearInterval(id)
  }, [busy])

  if (!info) return null

  const isOtherOls = info.held_by_other_ols_user
  const isOtherUser = Boolean(info.held_by_other_user) || isOtherOls
  const canFree = !isOtherUser && info.can_free_port
  const canUseTemp = info.next_available_port !== null
  const tempPort = info.next_available_port
  const portSummary =
    companion && tempPort !== null
      ? `${info.port} → ${tempPort} / ${companion.port} → ${companion.nextPort} (temp)`
      : tempPort !== null
        ? `${info.port} → ${tempPort} (temp)`
        : `${info.port}`

  function handleClose() {
    setError(null)
    setBusy(null)
    onClose()
  }

  async function handleFreePort() {
    if (!info || !canFree) return
    const port = info.port
    const name = serviceName
    setBusy('free')
    setError(null)
    const handle = notify.progress(`Freeing port ${port}`, 'Waiting for Windows administrator approval (UAC)…')
    try {
      await runCommand({ type: 'free_port', port })
      handle.update({ statusText: `Restarting ${name} on port ${port}…` })
      await onFreed(port)
      handle.success(`${name} started on port ${port}.`)
      onClose()
    } catch (err) {
      const diag = err as Partial<Diagnostic>
      const msg = diag?.cause || diag?.problem || (err instanceof Error ? err.message : String(err))
      handle.error(`Could not free port ${port}.`, { details: msg })
      setError(msg)
    } finally {
      setBusy(null)
    }
  }

  function handleTempPort() {
    if (!info || tempPort === null) return
    const originalPort = info.port
    const nextPort = tempPort
    const name = serviceName
    const summary = portSummary
    const timeoutSec = Math.round(TEMP_PORT_START_TIMEOUT_MS / 1000)

    // Close immediately so the dialog never blocks the app; track progress in notifications.
    handleClose()

    const handle = notify.progress(
      `Starting ${name} on ${companion ? `ports ${nextPort} / ${companion.nextPort}` : `temporary port ${nextPort}`}`,
      `Original port ${originalPort} is in use. Starting in the background (timeout ${timeoutSec}s)…`,
    )
    let seconds = 0
    const tick = window.setInterval(() => {
      seconds += 1
      handle.update({
        statusText: `Waiting for ${name} on ${companion ? `${nextPort} / ${companion.nextPort}` : `port ${nextPort}`}… (${seconds}s / ${timeoutSec}s)`,
      })
    }, 1000)

    let timeoutId: number | undefined
    const timeoutPromise = new Promise<never>((_, reject) => {
      timeoutId = window.setTimeout(() => {
        reject(
          new Error(
            `${name} did not finish starting on port ${nextPort} within ${timeoutSec}s. Check the service logs or stop the conflicting process in the other Windows account.`,
          ),
        )
      }, TEMP_PORT_START_TIMEOUT_MS)
    })

    void Promise.race([Promise.resolve(onUseTempPort(nextPort)), timeoutPromise])
      .then(() => {
        handle.success(`${name} started on ${summary}.`)
      })
      .catch((err) => {
        const diag = err as Partial<Diagnostic>
        const msg = diag?.cause || diag?.problem || (err instanceof Error ? err.message : String(err))
        handle.error(`${name} failed to start on temporary port ${nextPort}.`, {
          details: msg,
        })
      })
      .finally(() => {
        window.clearInterval(tick)
        if (timeoutId !== undefined) window.clearTimeout(timeoutId)
      })
  }

  return (
    <Dialog
      open
      onClose={handleClose}
      title={companion?.alsoInUse ? `Ports ${info.port} / ${companion.port} are in use` : `Port ${info.port} is in use`}
    >
      <div className="space-y-4">
        <div className="flex items-start gap-3 rounded-xl border border-amber-500/30 bg-amber-500/10 p-3 text-sm">
          <AlertTriangle className="mt-0.5 size-4 shrink-0 text-amber-500" />
          <div className="space-y-1">
            <p className="font-medium text-foreground">{info.message}</p>
            {info.owner_user && (
              <p className="text-xs text-muted-foreground">Account: {info.owner_user}</p>
            )}
            {companion && tempPort !== null && (
              <p className="font-mono text-xs text-amber-700 dark:text-amber-300">
                {`Temporary ports: ${companion.primaryLabel} ${info.port} → ${tempPort} · ${companion.secondaryLabel} ${companion.port} → ${companion.nextPort}`}
              </p>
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

        {busy === 'free' && (
          <div className="flex items-center gap-2.5 rounded-lg border border-border bg-muted/50 px-3 py-2 text-xs text-muted-foreground">
            <Spinner className="size-3.5 shrink-0" />
            <span>
              {`Waiting for Windows administrator approval (UAC) to close port ${info.port}…${elapsed > 0 ? ` (${elapsed}s)` : ''}`}
            </span>
          </div>
        )}

        {error && (
          <div className="rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive">
            {error}
          </div>
        )}

        <div className="flex flex-wrap items-center justify-end gap-2">
          <Button variant="ghost" size="sm" onClick={handleClose}>
            Cancel
          </Button>
          {canUseTemp && tempPort !== null && (
            <Button
              variant={!canFree ? 'default' : 'outline'}
              size="sm"
              disabled={busy !== null}
              onClick={handleTempPort}
            >
              {companion
                ? `Use next available ports (${tempPort} / ${companion.nextPort})`
                : `Use next available port (${tempPort})`}
            </Button>
          )}
          {canFree && (
            <Button size="sm" variant="destructive" disabled={busy !== null} onClick={handleFreePort}>
              {busy === 'free' ? <Spinner className="size-3.5" /> : <ShieldAlert className="size-3.5" />}
              {busy === 'free' ? 'Waiting for UAC…' : 'Free port'}
            </Button>
          )}
        </div>
      </div>
    </Dialog>
  )
}
