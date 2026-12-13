import { FileCode2, Loader2, Upload } from 'lucide-react'
import { useState } from 'react'
import { open as openFileDialog } from '@tauri-apps/plugin-dialog'
import { readTextFile } from '@tauri-apps/plugin-fs'

import { Button } from '@/components/ui/button'

const PLUGIN_TEMPLATE = `id: my-tool
name: My Tool
version: 1.0.0
description: Custom runtime or CLI managed via YAML.
author: You
permissions: [download]
contributes:
  runtimes:
    - id: my-tool
      name: My Tool
      version: "1.0.0"
      url: https://example.com/my-tool-1.0.0-win-x64.zip
      sha256: "0000000000000000000000000000000000000000000000000000000000000000"
      archive_root: ""
      binary: my-tool.exe
`

export function AddPluginDialog({
  open,
  busy,
  onSave,
  onCancel,
}: {
  open: boolean
  busy: boolean
  onSave: (yaml: string) => Promise<void>
  onCancel: () => void
}) {
  const [yaml, setYaml] = useState('')
  const [localError, setLocalError] = useState<string | null>(null)

  if (!open) return null

  const handlePickFile = async () => {
    setLocalError(null)
    try {
      const picked = await openFileDialog({
        multiple: false,
        filters: [{ name: 'YAML plugin', extensions: ['yaml', 'yml'] }],
      })
      if (typeof picked === 'string') {
        const text = await readTextFile(picked)
        setYaml(text)
      }
    } catch (e) {
      setLocalError(e instanceof Error ? e.message : String(e))
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="add-plugin-title"
        style={{ backgroundColor: 'var(--dialog-surface, var(--card))' }}
        className="flex max-h-[85vh] w-full max-w-2xl flex-col rounded-xl border border-border p-6 text-card-foreground shadow-2xl"
      >
        <div className="mb-1 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <FileCode2 className="size-4 text-primary" />
            <h2 id="add-plugin-title" className="text-base font-semibold">
              Add runtime plugin (YAML)
            </h2>
          </div>
          <div className="flex items-center gap-2">
            <Button size="sm" variant="outline" onClick={() => setYaml(PLUGIN_TEMPLATE)}>
              Load template
            </Button>
            <Button size="sm" variant="outline" onClick={() => void handlePickFile()}>
              <Upload className="size-3.5" />
              Import .yaml
            </Button>
          </div>
        </div>
        <p className="mb-3 text-xs text-muted-foreground">
          Paste or import a declarative OLS plugin YAML manifest. Every download URL must use HTTPS
          and include a valid 64-character SHA-256 checksum. Duplicate IDs are rejected.
        </p>

        <textarea
          value={yaml}
          onChange={(e) => {
            setYaml(e.target.value)
            setLocalError(null)
          }}
          placeholder={PLUGIN_TEMPLATE}
          spellCheck={false}
          aria-label="Plugin YAML"
          style={{ backgroundColor: 'var(--dialog-card, var(--background))' }}
          className="min-h-64 flex-1 resize-y rounded-lg border border-border p-3 font-mono text-xs text-foreground focus:border-primary focus:outline-none"
        />

        {localError && <p className="mt-2 text-xs text-destructive">{localError}</p>}

        <div className="mt-4 flex justify-end gap-2">
          <Button variant="outline" size="sm" disabled={busy} onClick={onCancel}>
            Cancel
          </Button>
          <Button
            size="sm"
            disabled={busy || !yaml.trim()}
            onClick={() => void onSave(yaml).then(() => setYaml(''))}
          >
            {busy && <Loader2 className="size-3.5 animate-spin" />}
            {busy ? 'Validating…' : 'Add plugin'}
          </Button>
        </div>
      </div>
    </div>
  )
}
