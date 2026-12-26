import { AlertCircle, CheckCircle2 } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

import { ErrorCard } from '@/components/ErrorCard'
import { Spinner } from '@/components/Spinner'
import { Button } from '@/components/ui/button'
import { Dialog } from '@/components/ui/dialog'
import { Field } from '@/components/ui/form'
import { NumberInput } from '@/components/ui/input'
import { type Diagnostic, type ServiceStatus, runCommand } from '@/core'
import { asDiagnostic } from '@/lib/diagnostic'
import { notify } from '@/lib/notify'
import { DEFAULT_SERVICE_PORTS } from '@/lib/serviceStatus'

type PortCheckState =
  | { kind: 'idle' }
  | { kind: 'current'; message: string }
  | { kind: 'checking'; port: number }
  | { kind: 'available'; port: number; message: string }
  | { kind: 'conflict'; port: number; message: string; nextPort?: number | null }

export function ServicePortDialog({
  service,
  onClose,
  onSaved,
}: {
  service: ServiceStatus | null
  onClose: () => void
  onSaved: () => Promise<void> | void
}) {
  const serviceId = service?.id ?? null
  const serviceName = service?.name ?? ''
  const serviceRunning = Boolean(service?.running)
  const servicePort = service?.port ?? null
  const defaultPort = serviceId ? (DEFAULT_SERVICE_PORTS[serviceId] ?? null) : null
  const [port, setPort] = useState<number | null>(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<Diagnostic | null>(null)
  const [otherServices, setOtherServices] = useState<ServiceStatus[]>([])
  const [portCheck, setPortCheck] = useState<PortCheckState>({ kind: 'idle' })
  const latestServiceRef = useRef(service)
  latestServiceRef.current = service

  useEffect(() => {
    setError(null)
    setPortCheck({ kind: 'idle' })
    const current = latestServiceRef.current
    if (!serviceId || !current) {
      setOtherServices([])
      return
    }
    setPort(current.original_port ?? current.port ?? defaultPort)
    let alive = true
    void runCommand({ type: 'list_services' })
      .then((res) => {
        if (alive && res.type === 'services') {
          setOtherServices(res.services.filter((s) => s.id !== serviceId))
        }
      })
      .catch(() => undefined)
    return () => {
      alive = false
    }
  }, [serviceId, defaultPort])

  useEffect(() => {
    if (!serviceId || port === null || port < 1 || port > 65535) {
      setPortCheck({ kind: 'idle' })
      return
    }
    if (serviceRunning && servicePort === port) {
      setPortCheck({ kind: 'current', message: `Currently used by ${serviceName}.` })
      return
    }
    const assigned = otherServices.find(
      (s) => (s.original_port ?? s.port ?? DEFAULT_SERVICE_PORTS[s.id] ?? null) === port,
    )
    if (assigned) {
      setPortCheck({
        kind: 'conflict',
        port,
        message: `Port ${port} is already assigned to ${assigned.name}.`,
      })
      return
    }

    let alive = true
    setPortCheck({ kind: 'checking', port })
    const timer = window.setTimeout(() => {
      void runCommand({ type: 'inspect_port_conflict', port })
        .then((res) => {
          if (!alive || res.type !== 'port_conflict') return
          if (res.info.status.status === 'in_use') {
            setPortCheck({
              kind: 'conflict',
              port,
              message: res.info.message,
              nextPort: res.info.next_available_port,
            })
          } else {
            setPortCheck({
              kind: 'available',
              port,
              message: `Port ${port} is available.`,
            })
          }
        })
        .catch(() => {
          if (alive) setPortCheck({ kind: 'idle' })
        })
    }, 220)

    return () => {
      alive = false
      window.clearTimeout(timer)
    }
  }, [serviceId, serviceName, serviceRunning, servicePort, port, otherServices])

  async function submit(nextPort: number | null) {
    if (!service) return
    if (nextPort !== null && (nextPort < 1 || nextPort > 65535)) {
      setError({
        problem: 'Invalid port number.',
        cause: 'Port numbers must be between 1 and 65535.',
        fix: null,
      })
      return
    }
    const targetPort = nextPort === defaultPort ? null : nextPort
    setSaving(true)
    setError(null)
    try {
      await runCommand({ type: 'set_service_port', id: service.id, port: targetPort })
      await Promise.resolve(onSaved())
      notify.success(
        `${service.name} port updated to ${targetPort ?? defaultPort}${service.running ? ' and restarted' : ''}.`,
      )
      onClose()
    } catch (err) {
      setError(asDiagnostic(err))
    } finally {
      setSaving(false)
    }
  }

  const blockedByConflict = portCheck.kind === 'conflict' || portCheck.kind === 'checking'
  const suggestedFreePort =
    portCheck.kind === 'conflict' &&
    portCheck.nextPort &&
    !otherServices.some((s) => (s.original_port ?? s.port ?? DEFAULT_SERVICE_PORTS[s.id] ?? null) === portCheck.nextPort)
      ? portCheck.nextPort
      : null

  return (
    <Dialog
      open={service !== null}
      size="compact"
      onClose={onClose}
      title={service ? `Change ${service.name} port` : 'Change service port'}
      description={
        service?.running
          ? `${service.name} is running and will restart automatically on the new port.`
          : 'Takes effect the next time this service starts.'
      }
      footer={
        <>
          {defaultPort !== null && port !== defaultPort && (
            <Button
              variant="ghost"
              disabled={saving}
              onClick={() => {
                setError(null)
                setPort(defaultPort)
              }}
            >
              Reset to {defaultPort}
            </Button>
          )}
          <Button variant="ghost" disabled={saving} onClick={onClose}>
            Cancel
          </Button>
          <Button disabled={saving || port === null || blockedByConflict} onClick={() => void submit(port)}>
            {saving ? 'Saving…' : 'Save'}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <ErrorCard error={error} onDismiss={() => setError(null)} />
        <Field
          label="Port (1 to 65535)"
          hint={defaultPort !== null ? `Default port is ${defaultPort}.` : undefined}
        >
          <NumberInput
            label="Port"
            value={port}
            min={1}
            max={65535}
            disabled={saving}
            onChange={(v) => setPort(v)}
            className="h-9 w-full font-mono"
          />
        </Field>
        {portCheck.kind === 'checking' && (
          <div className="flex items-center gap-2 text-xs text-muted-foreground">
            <Spinner className="size-3.5 shrink-0" />
            <span>Checking port {portCheck.port}…</span>
          </div>
        )}
        {portCheck.kind === 'available' && (
          <div className="flex items-center gap-2 text-xs text-success">
            <CheckCircle2 className="size-3.5 shrink-0" />
            <span>{portCheck.message}</span>
          </div>
        )}
        {portCheck.kind === 'current' && (
          <div className="flex items-center gap-2 text-xs text-muted-foreground">
            <CheckCircle2 className="size-3.5 shrink-0" />
            <span>{portCheck.message}</span>
          </div>
        )}
        {portCheck.kind === 'conflict' && (
          <div className="flex items-start justify-between gap-2 rounded-lg border border-destructive/40 bg-destructive/10 px-2.5 py-2 text-xs text-destructive">
            <div className="flex items-start gap-2 min-w-0">
              <AlertCircle className="mt-0.5 size-3.5 shrink-0" />
              <span className="break-words">{portCheck.message}</span>
            </div>
            {suggestedFreePort && (
              <Button
                type="button"
                size="sm"
                variant="outline"
                className="h-6 shrink-0 px-2 text-[11px] text-foreground"
                onClick={() => setPort(suggestedFreePort)}
              >
                Use {suggestedFreePort}
              </Button>
            )}
          </div>
        )}
      </div>
    </Dialog>
  )
}
