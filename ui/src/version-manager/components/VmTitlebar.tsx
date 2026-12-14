import { Copy, Minus, Square, X } from 'lucide-react'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'

import { useWindowState } from '@/lib/hooks'
import { cn } from '@/lib/utils'
import vmIcon from '../vm-icon.png'

function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

export function VmTitlebar({ isGradient = false }: { isGradient?: boolean }) {
  const { maximized } = useWindowState()

  const action = (fn: (win: ReturnType<typeof getCurrentWindow>) => void) => () => {
    if (!isTauri()) return
    fn(getCurrentWindow())
  }

  return (
    <header
      className={cn(
        'relative z-[100] flex h-9 shrink-0 select-none items-center gap-2 border-b border-sidebar-border px-3 backdrop-blur-xl transition-colors duration-300',
        isGradient ? 'bg-sidebar/40' : 'bg-sidebar/85',
      )}
    >
      <span
        data-tauri-drag-region
        onDoubleClick={action((win) => void win.toggleMaximize().catch(() => undefined))}
        className="flex h-full items-center gap-2 text-xs font-medium text-sidebar-foreground"
      >
        <img src={vmIcon} alt="" className="pointer-events-none size-4 rounded-full" aria-hidden />
        <span className="pointer-events-none">OLS Version Manager</span>
      </span>

      <div
        data-tauri-drag-region
        onDoubleClick={action((win) => void win.toggleMaximize().catch(() => undefined))}
        className="h-full min-w-0 flex-1"
      />

      {isTauri() && (
        <div
          className="flex items-center gap-1"
          onMouseDown={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            onClick={action((win) => void win.minimize().catch(() => undefined))}
            title="Minimize"
            aria-label="Minimize"
            className="flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
          >
            <Minus className="size-3.5" />
          </button>
          <button
            type="button"
            onClick={action((win) => void win.toggleMaximize().catch(() => undefined))}
            title={maximized ? 'Restore' : 'Maximize'}
            aria-label={maximized ? 'Restore' : 'Maximize'}
            className="flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
          >
            {maximized ? <Copy className={cn('size-3 rotate-180')} /> : <Square className="size-3" />}
          </button>
          <button
            type="button"
            onClick={() => {
              if (!isTauri()) return
              void invoke('vm_close_window').catch(() =>
                void getCurrentWindow().close().catch(() => undefined),
              )
            }}
            title="Close"
            aria-label="Close"
            className="flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-destructive hover:text-destructive-foreground"
          >
            <X className="size-3.5" />
          </button>
        </div>
      )}
    </header>
  )
}
