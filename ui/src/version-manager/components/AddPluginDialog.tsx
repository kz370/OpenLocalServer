import { FileCode2, FolderOpen, Loader2, Sliders, Upload } from 'lucide-react'
import { useState } from 'react'
import { open as openFileDialog } from '@tauri-apps/plugin-dialog'
import { readTextFile } from '@tauri-apps/plugin-fs'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { usePresence } from '@/lib/hooks'

type Tab = 'form' | 'local' | 'yaml'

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

function slugify(text: string): string {
  return text
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40)
}

export function AddPluginDialog({
  open,
  busy,
  onSaveYaml,
  onSaveLocal,
  onCancel,
}: {
  open: boolean
  busy: boolean
  onSaveYaml: (yaml: string) => Promise<void>
  onSaveLocal: (params: {
    id: string
    name: string
    version: string
    binDir: string
    binary: string
  }) => Promise<void>
  onCancel: () => void
}) {
  const [tab, setTab] = useState<Tab>('form')
  const [localError, setLocalError] = useState<string | null>(null)

  // Form tab (generates YAML automatically)
  const [fName, setFName] = useState('')
  const [fId, setFId] = useState('')
  const [fVersion, setFVersion] = useState('')
  const [fUrl, setFUrl] = useState('')
  const [fSha, setFSha] = useState('')
  const [fRoot, setFRoot] = useState('')
  const [fBinary, setFBinary] = useState('')

  // Local folder tab
  const [lName, setLName] = useState('')
  const [lId, setLId] = useState('')
  const [lVersion, setLVersion] = useState('1.0.0')
  const [lDir, setLDir] = useState('')
  const [lBinary, setLBinary] = useState('')

  // Raw YAML tab
  const [yaml, setYaml] = useState('')

  const { mounted, state } = usePresence(open)
  if (!mounted) return null

  const handlePickYaml = async () => {
    setLocalError(null)
    try {
      const picked = await openFileDialog({
        multiple: false,
        filters: [{ name: 'YAML plugin', extensions: ['yaml', 'yml'] }],
      })
      if (typeof picked === 'string') {
        setYaml(await readTextFile(picked))
      }
    } catch (e) {
      setLocalError(e instanceof Error ? e.message : String(e))
    }
  }

  const handlePickFolder = async () => {
    setLocalError(null)
    try {
      const picked = await openFileDialog({ directory: true, multiple: false })
      if (typeof picked === 'string') {
        setLDir(picked)
      }
    } catch (e) {
      setLocalError(e instanceof Error ? e.message : String(e))
    }
  }

  const handleSubmit = async () => {
    setLocalError(null)
    if (tab === 'form') {
      const id = (fId.trim() || slugify(fName)).toLowerCase()
      if (!fName.trim() || !id || !fVersion.trim() || !fUrl.trim() || !fSha.trim() || !fBinary.trim()) {
        setLocalError('Fill in Name, Version, HTTPS URL, SHA-256, and Executable.')
        return
      }
      const generated = `id: ${id}
name: ${fName.trim()}
version: ${fVersion.trim()}
description: Custom runtime added via form.
author: User
permissions: [download]
contributes:
  runtimes:
    - id: ${id}
      name: ${fName.trim()}
      version: "${fVersion.trim()}"
      url: ${fUrl.trim()}
      sha256: "${fSha.trim().toLowerCase()}"
      archive_root: "${fRoot.trim()}"
      binary: "${fBinary.trim()}"
`
      await onSaveYaml(generated)
      setFName(''); setFId(''); setFVersion(''); setFUrl(''); setFSha(''); setFRoot(''); setFBinary('')
    } else if (tab === 'local') {
      const id = (lId.trim() || slugify(lName)).toLowerCase()
      if (!lName.trim() || !id || !lVersion.trim() || !lDir.trim() || !lBinary.trim()) {
        setLocalError('Fill in Name, Version, Folder, and Executable filename.')
        return
      }
      await onSaveLocal({
        id,
        name: lName.trim(),
        version: lVersion.trim(),
        binDir: lDir.trim(),
        binary: lBinary.trim(),
      })
      setLName(''); setLId(''); setLVersion('1.0.0'); setLDir(''); setLBinary('')
    } else {
      await onSaveYaml(yaml)
      setYaml('')
    }
  }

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
        aria-labelledby="add-plugin-title"
        style={{ backgroundColor: 'var(--dialog-surface, var(--card))' }}
        className="modal-panel relative flex max-h-[88vh] w-full max-w-2xl flex-col rounded-xl border border-border p-6 text-card-foreground shadow-2xl"
      >
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 id="add-plugin-title" className="text-base font-semibold">
              Add custom runtime
            </h2>
            <p className="text-xs text-muted-foreground">
              Add a downloadable tool via form, point to a local folder, or import YAML.
            </p>
          </div>
          <div className="flex items-center gap-1 rounded-lg border border-border bg-muted/40 p-0.5 text-xs">
            {(
              [
                ['form', 'Form', Sliders],
                ['local', 'Local folder', FolderOpen],
                ['yaml', 'YAML', FileCode2],
              ] as const
            ).map(([id, label, Icon]) => (
              <button
                key={id}
                type="button"
                onClick={() => {
                  setTab(id)
                  setLocalError(null)
                }}
                className={`inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 font-medium transition-colors ${
                  tab === id
                    ? 'bg-primary text-primary-foreground'
                    : 'text-muted-foreground hover:text-foreground'
                }`}
              >
                <Icon className="size-3.5" />
                {label}
              </button>
            ))}
          </div>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto pr-1">
          {tab === 'form' && (
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div className="space-y-1">
                <label className="text-xs font-medium text-foreground">Name *</label>
                <Input
                  value={fName}
                  onChange={(e) => {
                    setFName(e.target.value)
                    if (!fId) setFId(slugify(e.target.value))
                  }}
                  placeholder="Flutter SDK"
                />
              </div>
              <div className="space-y-1">
                <label className="text-xs font-medium text-foreground">ID *</label>
                <Input
                  value={fId}
                  onChange={(e) => setFId(slugify(e.target.value))}
                  placeholder="flutter"
                  className="font-mono"
                />
              </div>
              <div className="space-y-1">
                <label className="text-xs font-medium text-foreground">Version *</label>
                <Input
                  value={fVersion}
                  onChange={(e) => setFVersion(e.target.value)}
                  placeholder="3.27.1"
                  className="font-mono"
                />
              </div>
              <div className="space-y-1">
                <label className="text-xs font-medium text-foreground">Executable path *</label>
                <Input
                  value={fBinary}
                  onChange={(e) => setFBinary(e.target.value)}
                  placeholder="bin/flutter.bat"
                  className="font-mono"
                />
              </div>
              <div className="space-y-1 sm:col-span-2">
                <label className="text-xs font-medium text-foreground">HTTPS .zip URL *</label>
                <Input
                  value={fUrl}
                  onChange={(e) => setFUrl(e.target.value)}
                  placeholder="https://example.com/tool-1.0.0-win-x64.zip"
                  className="font-mono text-xs"
                />
              </div>
              <div className="space-y-1 sm:col-span-2">
                <label className="text-xs font-medium text-foreground">SHA-256 checksum (64 hex chars) *</label>
                <Input
                  value={fSha}
                  onChange={(e) => setFSha(e.target.value)}
                  placeholder="e3b0c44298fc1c149afbf4c8996fb924..."
                  className="font-mono text-xs"
                />
              </div>
              <div className="space-y-1 sm:col-span-2">
                <label className="text-xs font-medium text-foreground">Archive root folder (optional)</label>
                <Input
                  value={fRoot}
                  onChange={(e) => setFRoot(e.target.value)}
                  placeholder="e.g. go or flutter"
                  className="font-mono text-xs"
                />
              </div>
            </div>
          )}

          {tab === 'local' && (
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div className="space-y-1">
                <label className="text-xs font-medium text-foreground">Name *</label>
                <Input
                  value={lName}
                  onChange={(e) => {
                    setLName(e.target.value)
                    if (!lId) setLId(slugify(e.target.value))
                  }}
                  placeholder="PostgreSQL CLI"
                />
              </div>
              <div className="space-y-1">
                <label className="text-xs font-medium text-foreground">ID *</label>
                <Input
                  value={lId}
                  onChange={(e) => setLId(slugify(e.target.value))}
                  placeholder="psql-local"
                  className="font-mono"
                />
              </div>
              <div className="space-y-1">
                <label className="text-xs font-medium text-foreground">Version label *</label>
                <Input
                  value={lVersion}
                  onChange={(e) => setLVersion(e.target.value)}
                  placeholder="16.4"
                  className="font-mono"
                />
              </div>
              <div className="space-y-1">
                <label className="text-xs font-medium text-foreground">Executable filename *</label>
                <Input
                  value={lBinary}
                  onChange={(e) => setLBinary(e.target.value)}
                  placeholder="psql.exe"
                  className="font-mono"
                />
              </div>
              <div className="space-y-1 sm:col-span-2">
                <label className="text-xs font-medium text-foreground">Bin folder *</label>
                <div className="flex gap-2">
                  <Input
                    value={lDir}
                    onChange={(e) => setLDir(e.target.value)}
                    placeholder="C:\Program Files\PostgreSQL\16\bin"
                    className="flex-1 font-mono text-xs"
                  />
                  <Button type="button" variant="outline" size="sm" onClick={() => void handlePickFolder()}>
                    <FolderOpen className="size-3.5" />
                    Browse…
                  </Button>
                </div>
              </div>
            </div>
          )}

          {tab === 'yaml' && (
            <div className="flex flex-col gap-2">
              <div className="flex justify-end gap-2">
                <Button size="sm" variant="outline" onClick={() => setYaml(PLUGIN_TEMPLATE)}>
                  Load template
                </Button>
                <Button size="sm" variant="outline" onClick={() => void handlePickYaml()}>
                  <Upload className="size-3.5" />
                  Import .yaml
                </Button>
              </div>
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
                className="min-h-60 w-full resize-y rounded-lg border border-border p-3 font-mono text-xs text-foreground focus:border-primary focus:outline-none"
              />
            </div>
          )}
        </div>

        {localError && <p className="mt-3 text-xs text-destructive">{localError}</p>}

        <div className="mt-4 flex justify-end gap-2 border-t border-border/60 pt-3">
          <Button variant="outline" size="sm" disabled={busy} onClick={onCancel}>
            Cancel
          </Button>
          <Button
            size="sm"
            disabled={busy || (tab === 'yaml' && !yaml.trim())}
            onClick={() => void handleSubmit()}
          >
            {busy && <Loader2 className="size-3.5 animate-spin" />}
            {busy ? 'Saving…' : 'Add runtime'}
          </Button>
        </div>
      </div>
    </div>
  )
}
