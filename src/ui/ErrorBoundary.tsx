/** Keeps one render error from blanking the window. */
import { Component, ReactNode } from "react";
import { TitleBar } from "./Shell";

/** What is shown when a screen fails to draw. The title bar keeps the window's
 * own buttons, which the operating system does not supply here. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { error: string | null }> {
  state = { error: null as string | null };

  static getDerivedStateFromError(error: unknown) {
    return { error: error instanceof Error ? error.message : String(error) };
  }

  render() {
    if (this.state.error === null) return this.props.children;
    return (
      <div className="crash">
        <TitleBar />
        <main role="alert">
          <h1>Something went wrong</h1>
          <p>
            Your projects and library are untouched. Running services keep going while the window reloads.
          </p>
          <code>{this.state.error}</code>
          <button type="button" className="button primary" onClick={() => window.location.reload()}>
            Reload
          </button>
        </main>
      </div>
    );
  }
}
