import { useEffect, useState } from 'react'

import { ErrorCard } from '@/components/ErrorCard'
import { Button } from '@/components/ui/button'
import { Dialog } from '@/components/ui/dialog'
import { Field } from '@/components/ui/form'
import { NumberInput } from '@/components/ui/input'
import { type Diagnostic, type ServiceStatus, runCommand } from '@/core'
import { asDiagnostic } from '@/lib/diagnostic'
import { notify } from '@/lib/notify'
import { DEFAULT_SERVICE_PORTS } from '@/lib/serviceStatus'

export function ServicePortDialog({
  service,
  onClose,
  onSaved,
}: {
  service: ServiceStatus | null
  onClose: () => void
  onSaved: () => Promise<void> | void
}) {
  const defaultPort = service ? (DEFAULT_SERVICE_PORTS[service.id] ?? null) : null
  const [port, setPort] = useState<number | null>(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<Diagnostic | null>(null)

  useEffect(() => {
    setError(null)
    if (!service) return
    setPort(service.original_port ?? service.port ?? defaultPort)
  }, [service, defaultPort])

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
              onClick={() => void submit(null)}
            >
              Reset to {defaultPort}
            </Button>
          )}
          <Button variant="ghost" disabled={saving} onClick={onClose}>
            Cancel
          </Button>
          <Button disabled={saving || port === null} onClick={() => void submit(port)}>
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
      </div>
    </Dialog>
  )
}
