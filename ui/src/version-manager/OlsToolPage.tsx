import { Check, Download, RefreshCw } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { TechTile } from '@/components/TechIcon'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  filterLatestPatchPerBranch,
  parseDiagnostic,
  vmApi,
  type Diagnostic,
  type ToolListResponse,
  type VmRuntimeEntry,
  type VmTool,
} from './api'
import { InstallProgress, type ActiveInstall } from './components/InstallProgress'

export function OlsToolPage({
  entry,
  activeInstalls,
  busy,
  onError,
  onToast,
  onPauseToggle,
  onCancelInstall,
}: {
  entry: VmRuntimeEntry
  activeInstalls: Record<string, ActiveInstall>
  busy: boolean
  onError: (d: Diagnostic) => void
  onToast: (msg: string) => void
  onPauseToggle: (id: string, version: string, paused: boolean) => void
  onCancelInstall: (id: string, version: string) => void
}) {
  const [data, setData] = useState<ToolListResponse | null>(null)
  const [refreshing, setRefreshing] = useState(false)
  const [search, setSearch] = useState('')

  const load = useCallback(async () => {
    try {
      const res = await vmApi.list(entry.id as VmTool)
      setData(res)
    } catch (err) {
      onError(parseDiagnostic(err))
    }
  }, [entry.id, onError])

  const refresh = useCallback(async () => {
    setRefreshing(true)
    try {
      await vmApi.refresh(entry.id as VmTool)
      await load()
    } catch (err) {
      onError(parseDiagnostic(err))
    } finally {
      setRefreshing(false)
    }
  }, [entry.id, load, onError])

  useEffect(() => {
    void load().then(() => void refresh())
  }, [entry.id]) // eslint-disable-line react-hooks/exhaustive-deps

  const installed = data?.installed ?? entry.installed
  const allAvail = data?.available ?? []
  const available = search.trim()
    ? allAvail.filter((v) => v.toLowerCase().includes(search.trim().toLowerCase()))
    : filterLatestPatchPerBranch('php', allAvail)

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-border/60 bg-background/95 px-6 py-4 backdrop-blur-md">
        <div className="flex items-center gap-3">
          <TechTile id={entry.id} className="size-10" />
          <div>
            <div className="flex items-center gap-2">
              <h1 className="text-xl font-semibold tracking-tight text-foreground">{entry.name}</h1>
              <Badge variant="outline" className="text-[10px]">
                OLS-managed
              </Badge>
            </div>
            <p className="text-sm text-muted-foreground">{entry.description}</p>
          </div>
        </div>
      </header>

      <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-6">
      <section className="space-y-2.5">
        <h2 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
          Installed ({installed.length})
        </h2>
        {installed.length === 0 ? (
          <div className="rounded-xl border border-dashed border-border bg-card/50 px-4 py-5 text-center text-xs text-muted-foreground">
            No {entry.name} versions installed yet.
          </div>
        ) : (
          <div className="space-y-2">
            {installed.map((ver) => (
              <div
                key={ver}
                className="flex items-center justify-between gap-3 rounded-xl border border-primary/30 bg-primary/5 px-4 py-3"
              >
                <div className="flex items-center gap-2.5">
                  <span className="min-w-24 font-mono text-sm font-semibold">{ver}</span>
                  <Badge variant="success" className="gap-1 px-2 py-0.5 text-[11px]">
                    <Check className="size-3" />
                    Installed
                  </Badge>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            Available ({available.length})
          </h2>
          <div className="flex items-center gap-2">
            <Input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Filter versions…"
              className="h-8 w-44 text-xs"
            />
            <Button size="sm" variant="outline" onClick={() => void refresh()} disabled={refreshing || busy}>
              <RefreshCw className={`size-3.5 ${refreshing ? 'animate-spin' : ''}`} />
              Refresh
            </Button>
          </div>
        </div>

        {available.length === 0 ? (
          <div className="rounded-xl border border-dashed border-border bg-card/50 px-4 py-5 text-center text-xs text-muted-foreground">
            {refreshing ? `Loading ${entry.name} versions…` : 'No additional versions found.'}
          </div>
        ) : (
          <div className="space-y-2">
            {available.slice(0, 60).map((ver) => {
              const active = activeInstalls[`${entry.id}@${ver}`]
              if (active) {
                return (
                  <InstallProgress
                    key={ver}
                    version={ver}
                    install={active}
                    onPauseToggle={() =>
                      onPauseToggle(entry.id, ver, active.state !== 'paused')
                    }
                    onCancel={() => onCancelInstall(entry.id, ver)}
                  />
                )
              }
              return (
                <div
                  key={ver}
                  className="flex items-center justify-between gap-4 rounded-xl border border-border/80 bg-card/80 px-4 py-3 hover:border-border hover:bg-card"
                >
                  <span className="min-w-24 font-mono text-sm font-semibold">{ver}</span>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={busy}
                    className="h-8 rounded-lg text-xs"
                    onClick={() => {
                      void vmApi
                        .install(entry.id as VmTool, ver)
                        .then(() => onToast(`Started installing ${entry.name} ${ver}.`))
                        .catch((e) => onError(parseDiagnostic(e)))
                    }}
                  >
                    <Download className="size-3.5" />
                    Install
                  </Button>
                </div>
              )
            })}
          </div>
        )}
      </section>
      </div>
    </div>
  )
}
