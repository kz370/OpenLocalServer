import { ArrowUpCircle, ChevronDown, ChevronRight, Download, Info, RefreshCw, RotateCcw, Sparkles, Terminal, Trash2, XCircle } from 'lucide-react'
import { useState } from 'react'

import { TechTile } from '@/components/TechIcon'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  branchKey,
  compareVersions,
  filterLatestPatchPerBranch,
  findPatchUpdates,
  findSupersededInstalled,
  pickAutoAliasName,
  TOOL_META,
  type AliasStatus,
  type PathStatus,
  type ToolListResponse,
  type VmTool,
} from './api'
import { AliasDialog } from './components/AliasDialog'
import { InstallProgress, type ActiveInstall } from './components/InstallProgress'
import { PathStatusBanner } from './components/PathStatusBanner'
import { VersionRow } from './components/VersionRow'

export function ToolPage({
  tool,
  status,
  data,
  activeInstalls,
  busy,
  busyRows,
  refreshing,
  onRefresh,
  onRepairPath,
  onClearSystemPhprc,
  onOpenSystemPriority,
  onSetDefault,
  onUpdateVersion,
  onUpdateAll,
  onCleanupOlderPatches,
  onClearDefault,
  onInstall,
  onPauseToggle,
  onCancelInstall,
  onRemoveVersion,
  onSaveAlias,
  onAutoAliasAll,
  onResetAliases,
  onRemoveAlias,
  onInstallPip,
  restartOffer,
  onRestartServices,
  onDismissRestartOffer,
}: {
  tool: VmTool
  status: PathStatus
  data: ToolListResponse | null
  activeInstalls: Record<string, ActiveInstall>
  busy: boolean
  busyRows?: Record<string, boolean>
  refreshing: boolean
  onRefresh: () => void
  onRepairPath: () => void
  onClearSystemPhprc?: () => void
  onOpenSystemPriority: () => void
  onSetDefault: (version: string) => void
  onUpdateVersion: (oldVersion: string, newVersion: string, aliasNames: string[], wasDefault: boolean) => void
  onUpdateAll: (
    updates: { oldVersion: string; newVersion: string; aliasNames: string[]; wasDefault: boolean }[],
  ) => void
  onCleanupOlderPatches: (
    items: {
      oldVersion: string
      targetVersion: string
      aliasNames: string[]
      wasDefault: boolean
    }[],
  ) => void
  onClearDefault: () => void
  onInstall: (version: string) => void
  onPauseToggle: (version: string, paused: boolean) => void
  onCancelInstall: (version: string) => void
  onRemoveVersion: (version: string, aliasNames: string[]) => void
  onSaveAlias: (name: string, version: string, previousName?: string) => Promise<void>
  onAutoAliasAll: (items: { name: string; version: string }[]) => Promise<void>
  onResetAliases: (names: string[]) => void
  onRemoveAlias: (name: string) => void
  onInstallPip: (version: string) => void
  restartOffer?: { version: string; sites: string[] } | null
  onRestartServices?: (version: string) => void
  onDismissRestartOffer?: () => void
}) {
  const meta = TOOL_META[tool]
  const [search, setSearch] = useState('')
  const [showRunHelp, setShowRunHelp] = useState(false)
  const [aliasDialog, setAliasDialog] = useState<{
    version: string
    initialName?: string
    defaultName?: string
    warning?: string | null
  } | null>(null)

  const installed = [...(data?.installed ?? [])].sort((a, b) => compareVersions(b, a))
  const allAvailable = [...(data?.available ?? [])].sort((a, b) => compareVersions(b, a))
  const defaultVersion = data?.default ?? null
  const aliases = data?.aliases ?? []
  const patchUpdates = findPatchUpdates(tool, installed, allAvailable)
  const latestByBranch = new Map<string, string>()
  for (const v of installed) {
    const k = branchKey(tool, v)
    const cur = latestByBranch.get(k)
    if (!cur || compareVersions(v, cur) > 0) latestByBranch.set(k, v)
  }
  const pendingRemovalMap = new Map(
    (status.pending_removals ?? [])
      .filter((p) => p.tool === tool)
      .map((p) => [p.version, p.replaced_by ?? null]),
  )
  const supersededList = findSupersededInstalled(tool, installed).map((item) => ({
    ...item,
    aliasNames: aliases.filter((a) => a.version === item.oldVersion).map((a) => a.name),
    wasDefault: defaultVersion === item.oldVersion,
  }))
  const pendingUpdateList = installed
    .filter((v) => Boolean(patchUpdates[v]) && !activeInstalls[`${tool}@${patchUpdates[v]}`])
    .map((v) => ({
      oldVersion: v,
      newVersion: patchUpdates[v],
      aliasNames: aliases.filter((a) => a.version === v).map((a) => a.name),
      wasDefault: defaultVersion === v,
    }))
  const installedBranches = new Set(installed.map((v) => branchKey(tool, v)))
  const takenAliasNames = new Set(status.aliases.map((a) => a.name.toLowerCase()))
  const autoAliasQueue = installed
    .filter((v) => !aliases.some((a) => a.version === v))
    .map((v) => ({
      version: v,
      name: pickAutoAliasName(tool, v, takenAliasNames),
    }))
  const autoAliasByVersion = new Map(autoAliasQueue.map((item) => [item.version, item.name]))
  const available = search.trim()
    ? allAvailable.filter((v) => v.toLowerCase().includes(search.trim().toLowerCase()))
    : filterLatestPatchPerBranch(tool, allAvailable).filter(
        (v) => !installedBranches.has(branchKey(tool, v)),
      )

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-border/60 px-6 py-4 backdrop-blur-md">
        <div className="flex items-center gap-3">
          <TechTile id={tool} className="size-10" />
          <div>
            <h1 className="text-xl font-semibold tracking-tight text-foreground">{meta.label}</h1>
            <p className="text-sm text-muted-foreground">
              Default version:{' '}
              <span className="font-mono font-medium text-foreground">
                {defaultVersion ?? 'none'}
              </span>
            </p>
          </div>
        </div>
        {defaultVersion && (
          <Button size="sm" variant="outline" onClick={onClearDefault} disabled={busy} className="gap-1.5">
            <XCircle className="size-3.5 text-muted-foreground" />
            Clear default
          </Button>
        )}
      </header>

      <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-6">
      <PathStatusBanner
        tool={tool}
        status={status}
        onTakePriority={onOpenSystemPriority}
        onRepair={onRepairPath}
        onClearSystemPhprc={onClearSystemPhprc}
        busy={busy}
      />

      {tool === 'php' && data?.composer && (
        <div
          className={`flex flex-wrap items-center justify-between gap-2.5 rounded-lg border px-4 py-2.5 text-sm ${
            data.composer_php && !data.composer_php.healthy
              ? 'border-warning/40 bg-warning/10'
              : 'border-border bg-card'
          }`}
        >
          <div className="flex items-center gap-2.5">
            <Terminal className="size-4 shrink-0 text-primary" />
            <span>
              <strong>Composer:</strong>{' '}
              {(() => {
                const ver =
                  data.composer.version &&
                  data.composer.version !== 'latest' &&
                  data.composer.version !== 'lts'
                    ? data.composer.version
                    : null
                if (data.composer.channel === 'lts') {
                  return ver ? (
                    <>
                      <span className="font-mono">{ver}</span>{' '}
                      <span className="text-muted-foreground">(2.2 LTS — PHP &lt; 7.2.5)</span>
                    </>
                  ) : (
                    '2.2 LTS (PHP < 7.2.5)'
                  )
                }
                return ver ? (
                  <>
                    <span className="font-mono">{ver}</span>{' '}
                    <span className="text-muted-foreground">(latest)</span>
                  </>
                ) : (
                  'latest'
                )
              })()}
            </span>
          </div>
          {data.composer_php && (
            <div
              className="flex items-center gap-2 text-xs text-muted-foreground"
              title={
                data.composer_php.phprc_override
                  ? `External PHPRC override: ${data.composer_php.phprc_override}`
                  : data.composer_php.ini_dir
                    ? `Using php.ini from ${data.composer_php.ini_dir}`
                    : 'No php.ini generated yet for this PHP version'
              }
            >
              <span>Using PHP</span>
              <span
                className={`rounded border px-1.5 py-0.5 font-mono font-medium ${
                  data.composer_php.healthy
                    ? 'border-border bg-muted/50 text-foreground'
                    : 'border-warning/50 bg-warning/15 text-warning'
                }`}
              >
                {data.composer_php.version}
              </span>
              {data.composer_php.phprc_override && (
                <span className="text-warning">
                  (PHPRC override)
                </span>
              )}
              {!data.composer_php.phprc_override && !data.composer_php.ini_dir && (
                <span className="text-warning">(missing php.ini)</span>
              )}
            </div>
          )}
        </div>
      )}

      {tool === 'php' && restartOffer && onRestartServices && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-lg border border-primary/40 bg-primary/10 px-4 py-2.5 text-sm">
          <div className="flex items-center gap-2 text-xs text-foreground">
            <RefreshCw className="size-4 shrink-0 text-primary" />
            <span>
              {restartOffer.sites.length > 0
                ? `PHP updated. Restart services for ${restartOffer.sites.join(', ')} so they use the new binary.`
                : `PHP ${restartOffer.version} is ready. Restart running PHP services so they use the new binary.`}
            </span>
          </div>
          <div className="flex items-center gap-2">
            {onDismissRestartOffer && (
              <Button size="sm" variant="ghost" disabled={busy} onClick={onDismissRestartOffer}>
                Later
              </Button>
            )}
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => onRestartServices(restartOffer.version)}
              className="gap-1.5"
            >
              <RefreshCw className="size-3.5" />
              Restart services using it
            </Button>
          </div>
        </div>
      )}

      {tool === 'python' && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-card px-4 py-2.5 text-xs text-muted-foreground">
          <div className="flex items-start gap-2.5">
            <Info className="mt-0.5 size-4 shrink-0 text-primary" />
            <span>
              {data?.pip_installed
                ? 'pip is installed and available on PATH (Scripts folder) for the default Python.'
                : 'OLS installs the Windows embeddable Python package, which omits pip until enabled.'}
            </span>
          </div>
          {defaultVersion && !data?.pip_installed && (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => onInstallPip(defaultVersion)}
            >
              Install pip
            </Button>
          )}
        </div>
      )}

      <section className="space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            Installed ({installed.length})
          </h2>
          <div className="flex flex-wrap items-center gap-2">
            {aliases.length > 0 && (
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                className="h-7 gap-1.5 rounded-lg border-border/80 bg-card/60 text-xs font-medium text-muted-foreground hover:border-destructive/50 hover:bg-destructive/10 hover:text-destructive"
                onClick={() => onResetAliases(aliases.map((a) => a.name))}
                title={`Remove all ${aliases.length} ${meta.label} aliases`}
              >
                <RotateCcw className="size-3.5" />
                Reset aliases ({aliases.length})
              </Button>
            )}
            {autoAliasQueue.length > 0 && (
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                className="h-7 gap-1.5 rounded-lg border-border/80 bg-card/60 text-xs font-medium text-foreground hover:border-primary/60 hover:bg-primary/10 hover:text-primary"
                onClick={() => void onAutoAliasAll(autoAliasQueue)}
                title={`Automatically create aliases (${autoAliasQueue.map((i) => i.name).join(', ')})`}
              >
                <Sparkles className="size-3.5" />
                Auto-alias all ({autoAliasQueue.length})
              </Button>
            )}
            {supersededList.length > 0 && (
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                className="h-7 gap-1.5 rounded-lg border-warning/40 bg-warning/10 text-xs font-medium text-warning hover:bg-warning/20"
                onClick={() => onCleanupOlderPatches(supersededList)}
                title={`Remove older patches superseded by newer installed builds: ${supersededList.map((i) => `${i.oldVersion} → ${i.targetVersion}`).join(', ')}`}
              >
                <Trash2 className="size-3.5" />
                Clean old patches ({supersededList.length})
              </Button>
            )}
            {pendingUpdateList.length > 0 && (
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                className="h-7 gap-1.5 rounded-lg border-primary/40 bg-primary/10 text-xs font-medium text-primary hover:bg-primary hover:text-primary-foreground"
                onClick={() => onUpdateAll(pendingUpdateList)}
              >
                <ArrowUpCircle className="size-3.5" />
                Update all ({pendingUpdateList.length})
              </Button>
            )}
          </div>
        </div>
        {installed.length === 0 ? (
          <div className="rounded-lg border border-dashed border-border bg-card/50 px-4 py-6 text-center text-sm text-muted-foreground">
            No OLS-managed {meta.label} versions installed yet. Install one below.
          </div>
        ) : (
          <div className="divide-y divide-border/60 overflow-hidden rounded-xl border border-border/80 bg-card/60">
            <div className="hidden items-center gap-3 bg-muted/40 px-3 py-1.5 text-[10px] font-semibold uppercase tracking-wider text-muted-foreground sm:flex">
              <span className="w-44 shrink-0">Version</span>
              <span className="min-w-0 flex-1">Command / Alias</span>
              <span className="shrink-0 text-right">Actions</span>
            </div>
            {installed.map((ver) => {
              const rowAliases: AliasStatus[] = aliases.filter((a) => a.version === ver)
              const updateVer = patchUpdates[ver] ?? null
              const isDefaultRow = defaultVersion === ver
              const branchLatest = latestByBranch.get(branchKey(tool, ver)) ?? ver
              const isLatestInBranch = branchLatest === ver
              const pendingRemoval = pendingRemovalMap.has(ver)
              const supersededBy = pendingRemovalMap.get(ver) ?? (isLatestInBranch ? null : branchLatest)
              const updateActive = updateVer ? activeInstalls[`${tool}@${updateVer}`] : undefined
              if (updateActive && updateVer) {
                return (
                  <InstallProgress
                    key={ver}
                    version={ver}
                    targetVersion={updateVer}
                    install={updateActive}
                    onPauseToggle={() =>
                      onPauseToggle(updateVer, updateActive.state !== 'paused')
                    }
                    onCancel={() => onCancelInstall(updateVer)}
                  />
                )
              }
              return (
                <VersionRow
                  key={ver}
                  tool={tool}
                  version={ver}
                  isDefault={isDefaultRow}
                  isLatestInBranch={isLatestInBranch}
                  pendingRemoval={pendingRemoval}
                  supersededBy={supersededBy}
                  aliases={rowAliases}
                  updateVersion={updateVer}
                  autoAliasName={(() => {
                    const existing = autoAliasByVersion.get(ver)
                    if (existing) return existing
                    const taken = new Set(
                      status.aliases
                        .filter((a) => !rowAliases.some((ra) => ra.name.toLowerCase() === a.name.toLowerCase()))
                        .map((a) => a.name.toLowerCase()),
                    )
                    return pickAutoAliasName(tool, ver, taken)
                  })()}
                  busy={busy}
                  rowBusy={Boolean(busyRows?.[`${tool}@${ver}`])}
                  onSetDefault={() => onSetDefault(ver)}
                  onUpdate={
                    updateVer
                      ? () =>
                          onUpdateVersion(
                            ver,
                            updateVer,
                            rowAliases.map((a) => a.name),
                            isDefaultRow,
                          )
                      : undefined
                  }
                  onAutoAlias={() => {
                    const taken = new Set(
                      status.aliases
                        .filter((a) => !rowAliases.some((ra) => ra.name.toLowerCase() === a.name.toLowerCase()))
                        .map((a) => a.name.toLowerCase()),
                    )
                    const name = autoAliasByVersion.get(ver) ?? pickAutoAliasName(tool, ver, taken)
                    void onSaveAlias(name, ver, rowAliases[0]?.name)
                  }}
                  onAddAlias={() =>
                    setAliasDialog({
                      version: ver,
                      defaultName: autoAliasByVersion.get(ver),
                    })
                  }
                  onEditAlias={(a) =>
                    setAliasDialog({
                      version: ver,
                      initialName: a.name,
                      warning: a.warning,
                    })
                  }
                  onRemoveAlias={onRemoveAlias}
                  onRemoveVersion={() =>
                    onRemoveVersion(
                      ver,
                      rowAliases.map((a) => a.name),
                    )
                  }
                />
              )
            })}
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
              aria-label="Filter available versions"
              className="h-8 w-44 text-xs"
            />
            <Button size="sm" variant="outline" onClick={onRefresh} disabled={refreshing || busy}>
              <RefreshCw className={`size-3.5 ${refreshing ? 'animate-spin' : ''}`} />
              Refresh
            </Button>
          </div>
        </div>

        {available.length === 0 ? (
          <div className="rounded-lg border border-dashed border-border bg-card/50 px-4 py-5 text-center text-xs text-muted-foreground">
            {refreshing
              ? `Loading available ${meta.label} versions…`
              : 'No additional versions listed. Click Refresh to load the online catalog.'}
          </div>
        ) : (
          <div className="max-h-72 divide-y divide-border/60 overflow-y-auto rounded-xl border border-border/80 bg-card/60">
            {available.slice(0, 80).map((ver) => {
              const key = `${tool}@${ver}`
              const active = activeInstalls[key]
              if (active) {
                return (
                  <InstallProgress
                    key={ver}
                    version={ver}
                    install={active}
                    onPauseToggle={() => onPauseToggle(ver, active.state !== 'paused')}
                    onCancel={() => onCancelInstall(ver)}
                  />
                )
              }
              return (
                <div
                  key={ver}
                  className="flex items-center justify-between gap-4 px-3 py-2 transition-colors hover:bg-muted/40"
                >
                  <span className="min-w-24 shrink-0 font-mono text-[13px] font-semibold tracking-tight">
                    {ver}
                  </span>
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-7 rounded-md px-2.5 text-[11px]"
                    onClick={() => onInstall(ver)}
                    disabled={busy}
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

      <section className="rounded-lg border border-border bg-card/60">
        <button
          type="button"
          className="flex w-full items-center gap-2 px-4 py-2.5 text-left text-xs font-medium text-foreground"
          onClick={() => setShowRunHelp((v) => !v)}
          aria-expanded={showRunHelp}
        >
          {showRunHelp ? (
            <ChevronDown className="size-3.5 text-muted-foreground" />
          ) : (
            <ChevronRight className="size-3.5 text-muted-foreground" />
          )}
          Run a specific version
        </button>
        {showRunHelp && (
          <div className="space-y-1.5 border-t border-border px-4 py-3 text-xs text-muted-foreground">
            <p>
              Add a custom <strong>Command name</strong> (for example <code>php83</code>) on any
              installed version to call it directly in any new terminal, independent of the default.
            </p>
            <p>
              For a one-off command without creating an alias:{' '}
              <code className="rounded bg-muted px-1.5 py-0.5 text-foreground">
                {meta.runExample}
              </code>
            </p>
          </div>
        )}
      </section>

      </div>
      <AliasDialog
        open={Boolean(aliasDialog)}
        tool={tool}
        version={aliasDialog?.version ?? ''}
        initialName={aliasDialog?.initialName}
        defaultName={aliasDialog?.defaultName}
        warning={aliasDialog?.warning}
        busy={busy || Boolean(aliasDialog && busyRows?.[`${tool}@${aliasDialog.version}`])}
        onCancel={() => setAliasDialog(null)}
        onSave={async (name) => {
          if (!aliasDialog) return
          await onSaveAlias(name, aliasDialog.version, aliasDialog.initialName)
          setAliasDialog(null)
        }}
      />
    </div>
  )
}
