import type { ReactElement } from 'react';
import { createRoot } from 'react-dom/client';

/** Svelte owns the mount point. React owns the original Liquid Glass control inside. */
export function reactHost(node: HTMLElement, element: ReactElement) {
  const root = createRoot(node);
  root.render(element);
  return {
    update(next: ReactElement) { root.render(next); },
    destroy() { root.unmount(); },
  };
}
