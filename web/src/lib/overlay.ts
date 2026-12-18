import { quintOut } from 'svelte/easing';
import { prefersReducedMotion } from 'svelte/motion';
import { fade, fly } from 'svelte/transition';

export function focusPanel(node: HTMLElement) {
  const trigger = document.activeElement;
  node.focus({ preventScroll: true });
  return {
    destroy() {
      const focused = document.activeElement;
      if ((focused === document.body || node.contains(focused)) && trigger instanceof HTMLElement) {
        trigger.focus({ preventScroll: true });
      }
    },
  };
}

export function scrim(node: Element) {
  return fade(node, { duration: prefersReducedMotion.current ? 0 : 160 });
}

export function drawer(node: Element) {
  return fly(node, { duration: prefersReducedMotion.current ? 0 : 220, x: '5%' });
}

export function hostDialog(node: Element, origin?: DOMRect) {
  const rect = node.getBoundingClientRect();
  const x = origin ? origin.left + origin.width / 2 - (rect.left + rect.width / 2) : 0;
  const y = origin ? origin.top + origin.height / 2 - (rect.top + rect.height / 2) : 8;
  const startScale = origin ? Math.max(0.18, origin.width / rect.width) : 0.94;

  return {
    duration: prefersReducedMotion.current ? 0 : 280,
    easing: quintOut,
    css: (t: number, remaining: number) =>
      `transform: translate(${x * remaining}px, ${y * remaining}px) scale(${startScale + (1 - startScale) * t}); opacity: ${Math.min(1, t * 1.5)}`,
  };
}
