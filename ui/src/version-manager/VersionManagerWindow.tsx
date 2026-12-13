import { Code2, FolderOpen, Layers, Terminal } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'

import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import {
  parseDiagnostic,
  TOOL_META,
  vmApi,
  type Diagnostic,
  type PathStatus,
  type RuntimeEvent,
  type ToolListResponse,
  type VmTool,
} from './api'
import { SystemPriorityDialog } from './components/SystemPriorityDialog'
import { VmTitlebar } from './components/VmTitlebar'
import type { ActiveInstall } from './components/InstallProgress'
import { ToolPage } from './ToolPage'
import { useVmTheme } from './useVmTheme'

const TOOLS: { id: VmTool; label: string; icon: typeof Code2 }[] = [
  { id: 'python', label: 'Python', icon: Terminal },
  { id: 'node', label: 'Node.js', icon: Layers },
  { id: 'php', label: 'PHP', icon: Code2 },
]

export function VersionManagerWindow() {
  useVmTheme()

  const [activeTool, setActiveTool] = useState<VmTool>('php')
  const [status, setStatus] = useState<PathStatus | null>(null)
  const [lists, setLists] = useState<Partial<Record<VmTool, ToolListResponse>>>({})
  const [activeInstalls, setActiveInstalls] = useState<Record<string, ActiveInstall>>({})
  const [mcpWrite, setMcpWrite] = useState(true)
  const [busy, setBusy] = useState(false)
  const [refreshing, setRefreshing] = useState(false)
  const [error, setError] = useState<Diagnostic | null>(null)
  const [toast, setToast] = useState<string | null>(null)
  const [showSysDialog, setShowSysDialog] = useState(false)
  const [confirmRemove, setConfirmRemove] = useState<{
    tool: VmTool
    version: string
    aliases: string[]
  } | null>(null)

  const showToast = useCallback((msg: string) => {
    setToast(msg)
    setTimeout(() => setToast((prev) => (prev === msg ? null : prev)), 3500)
  }, [])

  const loadAll = useCallback(async (tool: VmTool) => {
    try {
      const [st, list, mcp] = await Promise.all([
        vmApi.status(),
        vmApi.list(tool),
        vmApi.getMcpWrite(),
      ])
      setStatus(st)
      setLists((prev) => ({ ...prev, [tool]: list }))
      setMcpWrite(mcp)
    } catch (err) {
      setError(parseDiagnostic(err))
    }
  }, [])

  useEffect(() => {
    void loadAll(activeTool)
  }, [activeTool, loadAll])

  // Live sync on window focus and external state.json changes (MCP / CLI).
  useEffect(() => {
    const onFocus = () => {
      void loadAll(activeTool)
    }
    window.addEventListener('focus', onFocus)

    let unlistenState: (() => void) | undefined
    void listen('ols:vm-state-changed', () => {
      void loadAll(activeTool)
    })
      .then((fn) => {
        unlistenState = fn
      })
      .catch(() => undefined)

    return () => {
      window.removeEventListener('focus', onFocus)
      unlistenState?.()
    }
  }, [activeTool, loadAll])

  // Live install progress events from RuntimeManager.
  useEffect(() => {
    let unlisten: (() => void) | undefined
    void listen<RuntimeEvent>('ols:vm-runtime-event', (event) => {
      const evt = event.payload
      const key = `${evt.id}@${evt.version}`
      if (evt.kind === 'progress') {
        setActiveInstalls((prev) => ({
          ...prev,
          [key]: {
            state: evt.state,
            downloaded: evt.downloaded,
            total: evt.total,
          },
        }))
      } else if (evt.kind === 'installed') {
        setActiveInstalls((prev) => {
          const next = { ...prev }
          delete next[key]
          return next
        })
        showToast(`${evt.id} ${evt.version} installed.`)
        void loadAll(activeTool)
      } else if (evt.kind === 'failed') {
        setActiveInstalls((prev) => {
          const next = { ...prev }
          delete next[key]
          return next
        })
        setError({
          problem: `Failed to install ${evt.id} ${evt.version}.`,
          cause: evt.message,
          fix: 'Check your connection and retry.',
        })
      } else if (evt.kind === 'cancelled') {
        setActiveInstalls((prev) => {
          const next = { ...prev }
          delete next[key]
          return next
        })
        showToast(`Cancelled ${evt.id} ${evt.version}.`)
      }
    })
      .then((fn) => {
        unlisten = fn
      })
      .catch(() => undefined)

    return () => unlisten?.()
  }, [activeTool, loadAll, showToast])

  const runAction = async (fn: () => Promise<void>) => {
    setBusy(true)
    setError(null)
    try {
      await fn()
    } catch (err) {
      setError(parseDiagnostic(err))
    } finally {
      setBusy(false)
    }
  }

  const handleRemoveConfirmed = async (tool: VmTool, version: string, removeAliases: boolean) => {
    await runAction(async () => {
      const st = await vmApi.remove(tool, version, removeAliases)
      setStatus(st)
      await loadAll(tool)
      showToast(`Removed ${TOOL_META[tool].label} ${version}.`)
    })
    setConfirmRemove(null)
  }

  return (
    <div className="flex h-screen flex-col overflow-hidden bg-background text-foreground">
      <VmTitlebar />
      <div className="flex min-h-0 flex-1">
        <aside className="flex w-48 shrink-0 flex-col border-r border-sidebar-border bg-sidebar p-3 text-sidebar-foreground">
          <div className="mb-4 px-2 pt-1">
            <p className="text-sm font-semibold tracking-tight">Version Manager</p>
            <p className="text-xs text-muted-foreground">Windows PATH</p>
          </div>
          <nav className="flex flex-col gap-1" aria-label="Runtimes">
            {TOOLS.map(({ id, label, icon: Icon }) => {
              const active = activeTool === id
              return (
                <button
                  key={id}
                  type="button"
                  aria-current={active ? 'page' : undefined}
                  onClick={() => setActiveTool(id)}
                  className={`flex items-center gap-2.5 rounded-md px-3 py-2 text-left text-sm font-medium transition-colors ${
                    active
                      ? 'bg-sidebar-accent text-sidebar-accent-foreground'
                      : 'text-sidebar-foreground/80 hover:bg-sidebar-accent/50'
                  }`}
                >
                  <Icon className="size-4 shrink-0" />
                  {label}
                </button>
              )
            })}
          </nav>
          <div className="mt-auto pt-3">
            <Button
              size="sm"
              variant="outline"
              className="w-full justify-start"
              onClick={() => void vmApi.openFolder().catch((e) => setError(parseDiagnostic(e)))}
            >
              <FolderOpen className="size-3.5" />
              Open folder
            </Button>
          </div>
        </aside>

        <main className="min-w-0 flex-1 overflow-y-auto">
          {error && (
            <div
              role="alert"
              className="mx-6 mt-4 flex items-start justify-between gap-3 rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-3 text-sm"
            >
              <div>
                <p className="font-medium text-foreground">{error.problem}</p>
                <p className="text-xs text-muted-foreground">{error.cause}</p>
                {error.fix && <p className="mt-1 text-xs text-foreground/80">Fix: {error.fix}</p>}
              </div>
              <Button size="sm" variant="ghost" onClick={() => setError(null)}>
                Dismiss
              </Button>
            </div>
          )}

          {toast && (
            <div className="mx-6 mt-4 rounded-lg border border-primary/30 bg-primary/10 px-4 py-2 text-sm text-foreground">
              {toast}
            </div>
          )}

          {status && (
            <ToolPage
              tool={activeTool}
              status={status}
              data={lists[activeTool] ?? null}
              activeInstalls={activeInstalls}
              busy={busy}
              refreshing={refreshing}
              onRefresh={() => {
                setRefreshing(true)
                void vmApi
                  .refresh(activeTool)
                  .then(() => loadAll(activeTool))
                  .catch((err) => setError(parseDiagnostic(err)))
                  .finally(() => setRefreshing(false))
              }}
              onRepairPath={() =>
                void runAction(async () => {
                  const st = await vmApi.repairPath()
                  setStatus(st)
                  showToast('PATH entries repaired. Open a new terminal to pick up the change.')
                })
              }
              onOpenSystemPriority={() => setShowSysDialog(true)}
              onSetDefault={(version) =>
                void runAction(async () => {
                  const st = await vmApi.setDefault(activeTool, version)
                  setStatus(st)
                  await loadAll(activeTool)
                  showToast('Open a new terminal to pick up the change.')
                })
              }
              onClearDefault={() =>
                void runAction(async () => {
                  const st = await vmApi.clearDefault(activeTool)
                  setStatus(st)
                  await loadAll(activeTool)
                  showToast(`Cleared default ${TOOL_META[activeTool].label} version.`)
                })
              }
              onInstall={(version) =>
                void runAction(async () => {
                  await vmApi.install(activeTool, version)
                })
              }
              onPauseToggle={(version, paused) =>
                void vmApi
                  .pause(activeTool, version, paused)
                  .catch((e) => setError(parseDiagnostic(e)))
              }
              onCancelInstall={(version) =>
                void vmApi.cancel(activeTool, version).catch((e) => setError(parseDiagnostic(e)))
              }
              onRemoveVersion={(version, aliasNames) => {
                if (aliasNames.length > 0) {
                  setConfirmRemove({ tool: activeTool, version, aliases: aliasNames })
                } else {
                  void handleRemoveConfirmed(activeTool, version, false)
                }
              }}
              onSaveAlias={async (name, version) => {
                await runAction(async () => {
                  const st = await vmApi.aliasSet(name, activeTool, version)
                  setStatus(st)
                  await loadAll(activeTool)
                  showToast(`Saved command name "${name}". Open a new terminal to use it.`)
                })
              }}
              onRemoveAlias={(name) =>
                void runAction(async () => {
                  const st = await vmApi.aliasRemove(name)
                  setStatus(st)
                  await loadAll(activeTool)
                  showToast(`Removed command name "${name}".`)
                })
              }
              onInstallPip={(version) =>
                void runAction(async () => {
                  await vmApi.installPip(version)
                  await loadAll('python')
                  showToast(`pip installed for Python ${version}. Open a new terminal to use it.`)
                })
              }
            />
          )}
        </main>
      </div>

      <footer className="flex items-center justify-between gap-4 border-t border-border bg-card/80 px-5 py-2.5 text-xs">
        <div className="flex items-center gap-2.5">
          <Switch
            size="sm"
            checked={mcpWrite}
            label="Allow AI tools (MCP) to change versions"
            onChange={(next) => {
              setMcpWrite(next)
              void vmApi.setMcpWrite(next).catch((e) => {
                setMcpWrite(!next)
                setError(parseDiagnostic(e))
              })
            }}
          />
          <span className="text-foreground">Allow AI tools (MCP) to change versions</span>
          <span className="text-muted-foreground">
            (when off, MCP can still read versions and aliases)
          </span>
        </div>
        {status?.system_priority && (
          <Button size="sm" variant="ghost" onClick={() => setShowSysDialog(true)}>
            System priority on
          </Button>
        )}
      </footer>

      <SystemPriorityDialog
        open={showSysDialog}
        systemPriority={status?.system_priority ?? false}
        shadowed={status?.shadowed ?? []}
        busy={busy}
        onCancel={() => setShowSysDialog(false)}
        onConfirm={() => {
          const apply = !(status?.system_priority ?? false)
          void runAction(async () => {
            const st = await vmApi.systemPriority(apply)
            setStatus(st)
            setShowSysDialog(false)
            showToast(
              apply
                ? 'System PATH priority enabled. Open a new terminal to pick up the change.'
                : 'System PATH priority removed.',
            )
          })
        }}
      />

      {confirmRemove && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
          <div
            role="dialog"
            aria-modal="true"
            className="w-full max-w-md rounded-xl border border-border bg-card p-5 text-card-foreground shadow-xl"
          >
            <h2 className="mb-2 text-base font-semibold">
              Remove {TOOL_META[confirmRemove.tool].label} {confirmRemove.version}?
            </h2>
            <p className="mb-4 text-sm text-muted-foreground">
              This also removes the commands:{' '}
              <span className="font-mono text-foreground">
                {confirmRemove.aliases.join(', ')}
              </span>
            </p>
            <div className="flex justify-end gap-2">
              <Button variant="outline" size="sm" onClick={() => setConfirmRemove(null)}>
                Cancel
              </Button>
              <Button
                variant="destructive"
                size="sm"
                disabled={busy}
                onClick={() =>
                  void handleRemoveConfirmed(confirmRemove.tool, confirmRemove.version, true)
                }
              >
                Remove version & commands
              </Button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
