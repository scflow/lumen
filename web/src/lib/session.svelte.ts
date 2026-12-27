type Session = {
  enabled: boolean;
  authenticated: boolean;
  setup: boolean;
  remaining_ms?: number;
};

export const session = $state<{ current?: Session; failed: boolean; submitting: boolean }>({
  failed: false, submitting: false,
});
let check = 0;
let expiry: number | undefined;

export async function refreshSession(afterSubmit = false) {
  // Rotating the cookie closes the old event stream before the new response arrives.
  if (session.submitting && !afterSubmit) return;
  const seq = ++check;
  try {
    const r = await fetch('/api/v1/auth/session', { cache: 'no-store', signal: AbortSignal.timeout(8000) });
    if (!r.ok) throw new Error();
    const next: Session = await r.json();
    if (seq !== check || (session.submitting && !afterSubmit)) return;
    if (typeof next.authenticated !== 'boolean') throw new Error();
    clearTimeout(expiry);
    session.failed = false;
    if (session.current?.authenticated && !next.authenticated) {
      // Dispose the entire dashboard, including cached telemetry and open dialogs.
      location.reload();
      return;
    }
    session.current = next;
    if (next.enabled && next.authenticated && next.remaining_ms != null) {
      expiry = window.setTimeout(() => location.reload(), next.remaining_ms + 100);
    }
  } catch {
    if (seq === check && !session.current) session.failed = true;
  }
}

export async function signOut() {
  const r = await fetch('/api/v1/auth/logout', { method: 'POST', signal: AbortSignal.timeout(8000) });
  if (!r.ok) throw new Error();
  location.reload();
}
