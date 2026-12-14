import { Loader2 } from 'lucide-react'
import { useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { usePresence } from '@/lib/hooks'
import { suggestAliasName, TOOL_META, validateAliasName, type VmTool } from '../api'

export function AliasDialog({
  open,
  tool,
  version,
  initialName,
  defaultName,
  warning,
  busy,
  onSave,
  onCancel,
}: {
  open: boolean
  tool: VmTool
  version: string
  initialName?: string
  defaultName?: string
  warning?: string | null
  busy: boolean
  onSave: (name: string) => void
  onCancel: () => void
}) {
  const [name, setName] = useState('')

  useEffect(() => {
    if (open) {
      setName(initialName ?? defaultName ?? suggestAliasName(tool, version))
    }
  }, [open, initialName, defaultName, tool, version])

  const { mounted, state } = usePresence(open)
  if (!mounted) return null

  const validationError = validateAliasName(name)
  const previewName = name.trim() || suggestAliasName(tool, version)
  const example = `${previewName} ${TOOL_META[tool].exampleCmd}`

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div
        data-state={state}
        className="modal-backdrop absolute inset-0 bg-black/65 backdrop-blur-sm"
        onClick={() => !busy && onCancel()}
      />
      <div
        data-state={state}
        role="dialog"
        aria-modal="true"
        aria-labelledby="alias-dialog-title"
        className="modal-panel relative w-full max-w-md rounded-xl border border-border bg-card p-5 text-card-foreground shadow-2xl"
      >
        <h2 id="alias-dialog-title" className="mb-1 text-base font-semibold">
          {initialName ? 'Edit command name' : 'Add command name'}
        </h2>
        <p className="mb-3 text-xs text-muted-foreground">
          Pin a custom command to {TOOL_META[tool].label} {version} so you can run it regardless of
          the default version. Letters, numbers, <code>-</code> and <code>_</code> only.
        </p>

        <Input
          autoFocus
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder={defaultName ?? suggestAliasName(tool, version)}
          aria-label="Command name"
          className="h-10 font-mono text-base"
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !validationError && !busy) {
              onSave(name.trim())
            } else if (e.key === 'Escape') {
              onCancel()
            }
          }}
        />

        {validationError ? (
          <p className="mt-1.5 text-xs text-destructive">{validationError}</p>
        ) : (
          <div className="mt-1.5 space-y-1 text-xs text-muted-foreground">
            <p>
              Run it in any new terminal:{' '}
              <code className="rounded bg-muted px-1.5 py-0.5">{example}</code>
            </p>
            {tool === 'node' && (() => {
              const suffix = previewName.toLowerCase().startsWith('node') && previewName.length > 4
                ? previewName.slice(4)
                : `-${previewName}`
              return (
                <p>
                  Also creates:{' '}
                  <code className="rounded bg-muted px-1.5 py-0.5">npm{suffix}</code> and{' '}
                  <code className="rounded bg-muted px-1.5 py-0.5">npx{suffix}</code>
                </p>
              )
            })()}
          </div>
        )}

        {warning && (
          <p className="mt-2 rounded border border-warning/40 bg-warning/10 px-2.5 py-1.5 text-xs text-warning">
            {warning}
          </p>
        )}

        <div className="mt-4 flex justify-end gap-2">
          <Button variant="outline" size="sm" onClick={onCancel} disabled={busy}>
            Cancel
          </Button>
          <Button
            size="sm"
            onClick={() => onSave(name.trim())}
            disabled={busy || Boolean(validationError)}
          >
            {busy && <Loader2 className="size-3.5 animate-spin" />}
            {busy ? 'Saving…' : 'Save'}
          </Button>
        </div>
      </div>
    </div>
  )
}
