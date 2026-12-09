import { Component, type ReactNode } from "react";
import { trackRenderError } from ".";

/** Records a React render error as a RUM custom event, then shows a plain message instead of a blank page. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  componentDidCatch(error: unknown) {
    trackRenderError(error);
  }
  render() {
    return this.state.failed ? (
      <p role="alert" className="empty">Something went wrong. <a href="/">Reload Adventure Sketch</a></p>
    ) : (
      this.props.children
    );
  }
}
