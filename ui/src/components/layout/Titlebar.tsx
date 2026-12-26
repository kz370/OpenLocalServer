import { ArrowUpRight, Copy, Loader2, Minus, Square, X } from 'lucide-react'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { useState } from 'react'

import { NotificationsPopover } from '@/components/NotificationsPopover'
import { TechIcon } from '@/components/TechIcon'
import { runCommand } from '@/core'
import { useAdminerShortcutState } from '@/lib/adminerShortcut'
import { useAppMarkPath, useWindowState } from '@/lib/hooks'
import { backgroundSuitsMode, useThemeSafe } from '@/lib/theme'
import { cn } from '@/lib/utils'
import { useVmShortcutPlacement } from '@/lib/vmShortcut'
import vmIcon from '@/version-manager/vm-icon.png'

function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

export function Titlebar({ onNavigateLogs }: { onNavigateLogs?: (source?: string | null) => void }) {
  const { maximized } = useWindowState()
  const theme = useThemeSafe()
  const vmPlacement = useVmShortcutPlacement()
  const showVmInTitlebar = vmPlacement === 'titlebar' || vmPlacement === 'both'
  const adminerShortcut = useAdminerShortcutState()
  const [openingAdminer, setOpeningAdminer] = useState(false)
  const showAdminerInTitlebar = adminerShortcut.installed && adminerShortcut.enabled

  async function openAdminerQuick() {
    if (openingAdminer || !adminerShortcut.running) return
    setOpeningAdminer(true)
    try {
      await runCommand({ type: 'open_url', url: `http://127.0.0.1:${adminerShortcut.port}/` })
    } catch {
      // ignore — Services/Dashboard displays detailed diagnostics if opening fails
    } finally {
      setOpeningAdminer(false)
    }
  }
  // Translucent acrylic only over a gradient that suits the mode; a mismatched one keeps the solid surface.
  const isGradient =
    theme?.options?.background?.type === 'gradient' &&
    backgroundSuitsMode(theme.options.background, theme.resolvedTheme)
  // Same four colourways (light/dark × running/stopped) the tray and taskbar use.
  const mark = useAppMarkPath()

  const action = (fn: (win: ReturnType<typeof getCurrentWindow>) => void) => () => {
    if (!isTauri()) return
    fn(getCurrentWindow())
  }

  return (
    <header
      data-tauri-drag-region
      onDoubleClick={action((win) => void win.toggleMaximize().catch(() => undefined))}
      className={cn(
        'relative z-[100] flex h-9 shrink-0 select-none items-center gap-2 border-b border-sidebar-border backdrop-blur-xl px-3 transition-colors duration-300',
        isGradient ? 'bg-sidebar/40' : 'bg-sidebar/85',
      )}
    >
      <span className="flex items-center gap-2 text-xs font-medium text-sidebar-foreground">
        {/* Same four colourways (light/dark × running/stopped) the tray and the
            taskbar use. */}
        <img
          src={mark}
          alt=""
          className="size-4 rounded-full"
          aria-hidden
        />
        {/* The window is the one surface that is always on screen, so it carries the
            full name and not just the short mark — "OLS" alone means nothing the first
            time someone sees it. The expansion is muted, and the same treatment the
            About card already uses, so the two read as one brand. */}
         <span className="text-sidebar-foreground">Open Local Server</span>
      </span>
      <div data-tauri-drag-region className="min-w-0 flex-1" />
      <div className="flex items-center gap-1.5">
        {(showAdminerInTitlebar || (showVmInTitlebar && isTauri())) && (
          <div
            role="group"
            aria-label="Quick tools"
            className="flex h-6 items-center divide-x divide-sidebar-border/70 overflow-hidden rounded-md border border-sidebar-border/70 bg-sidebar-accent/35"
          >
            {showAdminerInTitlebar && (
              <button
                type="button"
                disabled={openingAdminer || !adminerShortcut.running}
                onClick={() => void openAdminerQuick()}
                title={
                  adminerShortcut.running
                    ? `Open Adminer (http://127.0.0.1:${adminerShortcut.port}/)`
                    : 'Adminer is stopped — start it from Services or Dashboard'
                }
                aria-label="Open Adminer"
                className="flex h-full cursor-pointer items-center gap-1.5 px-2 text-[11px] font-medium whitespace-nowrap text-sidebar-foreground/85 transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground disabled:cursor-not-allowed disabled:opacity-45 disabled:hover:bg-transparent"
              >
                <TechIcon id="adminer" className="size-3.5 shrink-0" />
                <span className="hidden sm:inline">Adminer</span>
                {openingAdminer ? (
                  <Loader2 className="size-3 shrink-0 animate-spin text-muted-foreground" aria-hidden />
                ) : (
                  <ArrowUpRight className="size-3 shrink-0 text-muted-foreground" aria-hidden />
                )}
              </button>
            )}
            {showVmInTitlebar && isTauri() && (
              <button
                type="button"
                onClick={() => void invoke('open_version_manager').catch(() => undefined)}
                title="Open Version Manager in a separate window"
                aria-label="Open Version Manager"
                className="flex h-full cursor-pointer items-center gap-1.5 px-2 text-[11px] font-medium whitespace-nowrap text-sidebar-foreground/85 transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
              >
                <img src={vmIcon} alt="" className="size-3.5 shrink-0 rounded-full" aria-hidden />
                <span className="hidden sm:inline">Version Manager</span>
                <ArrowUpRight className="size-3 shrink-0 text-muted-foreground" aria-hidden />
              </button>
            )}
          </div>
        )}
        <NotificationsPopover onNavigateLogs={onNavigateLogs} />
        {isTauri() && (
          <div className="flex items-center gap-1 ml-1 border-l border-sidebar-border/60 pl-1.5">
            <button
              onClick={action((win) => void win.minimize().catch(() => undefined))}
              title="Minimize"
              aria-label="Minimize"
              className="flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
            >
              <Minus className="size-3.5" />
            </button>
            <button
              onClick={action((win) => void win.toggleMaximize().catch(() => undefined))}
              title={maximized ? 'Restore' : 'Maximize'}
              aria-label={maximized ? 'Restore' : 'Maximize'}
              className="flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
            >
              {maximized ? <Copy className={cn('size-3 rotate-180')} /> : <Square className="size-3" />}
            </button>
            <button
              onClick={action((win) => void win.close().catch(() => undefined))}
              title="Close"
              aria-label="Close"
              className="flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-destructive hover:text-destructive-foreground"
            >
              <X className="size-3.5" />
            </button>
          </div>
        )}
      </div>
    </header>
  )
}
