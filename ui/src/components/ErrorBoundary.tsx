import { getCurrentWindow } from '@tauri-apps/api/window'
import { Component, type ErrorInfo, type ReactNode } from 'react'

import { Button } from '@/components/ui/button'

/**
 * Catches a crash while drawing. The window is transparent, so without a boundary React
 * removes the whole tree and leaves an empty frame with the desktop showing through.
 *
 * `window` replaces the entire app (nothing else is left to click); the default replaces
 * only the part that failed, so the rest of the app stays usable.
 */
export class ErrorBoundary extends Component<{ children: ReactNode; window?: boolean }, { error: Error | null }> {
  state: { error: Error | null } = { error: null }

  static getDerivedStateFromError(error: unknown) {
    return { error: error instanceof Error ? error : new Error(String(error)) }
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error('a screen crashed', error, info.componentStack)
  }

  render() {
    const { error } = this.state
    if (!error) return this.props.children

    const message = (
      <div role="alert" className="flex w-full max-w-xl flex-col gap-3 rounded-xl border border-destructive/40 bg-destructive/5 p-5 text-sm">
        <h2 className="text-base font-semibold text-destructive">{this.props.window ? 'OLS could not draw its window' : 'This screen could not be shown'}</h2>
        <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-words font-sans" data-selectable="true">{error.message}</pre>
        <p className="text-success">Try again. If it keeps happening, reload the app and report the message above.</p>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" onClick={() => this.setState({ error: null })}>Try again</Button>
          <Button size="sm" variant="secondary" onClick={() => window.location.reload()}>Reload app</Button>
          {this.props.window && (
            <Button size="sm" variant="ghost" onClick={() => void getCurrentWindow().close()}>Close window</Button>
          )}
        </div>
      </div>
    )

    if (!this.props.window) return message
    return (
      <div data-tauri-drag-region className="flex h-screen w-screen items-center justify-center rounded-xl bg-[var(--background)] p-6 text-foreground">
        {message}
      </div>
    )
  }
}
