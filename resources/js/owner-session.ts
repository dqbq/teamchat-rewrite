// Shared owner-session handling for the rewrite frontend.
//
// The owner proves ownership once with the owner token; the server
// exchanges it for a signed session token (POST /api/owner/session).
// Only the session token is kept, and only in sessionStorage, so it
// dies with the tab. The owner token itself is never persisted:
// it lives in the unlock form's state just long enough to send.
//
// Rooms/Show (owner composer) and Mega/Index (owner-only metrics)
// both go through here so the storage key, headers and error
// wording can never drift apart between pages.

export const OWNER_SESSION_KEY = 'teamchat-owner-session';

export type UnlockResult =
  | { ok: true; session: string; lifetimeSecs: number | null }
  | { ok: false; error: string };

export type OwnerFetchResult<T> =
  | { ok: true; data: T }
  | { ok: false; error: string; refused: boolean };

/** The session token held by this tab, if the owner unlocked. */
export function readOwnerSession(): string | null {
  try {
    return window.sessionStorage.getItem(OWNER_SESSION_KEY);
  } catch {
    // Storage can be unavailable (privacy mode, blocked cookies);
    // an unreadable session is the same as no session.
    return null;
  }
}

/** Keep the session token for this tab only. */
export function storeOwnerSession(session: string): void {
  try {
    window.sessionStorage.setItem(OWNER_SESSION_KEY, session);
  } catch {
    // The session still works for this page view; it simply will
    // not survive navigation. Nothing else to do honestly.
  }
}

/** Forget the session token on this tab (lock). */
export function clearOwnerSession(): void {
  try {
    window.sessionStorage.removeItem(OWNER_SESSION_KEY);
  } catch {
    // Already gone or unreachable; locking is best-effort locally.
    // The server-side session still expires on its own clock.
  }
}

/**
 * Exchange the owner token for a session token. The token is sent
 * once, in the `x-owner-token` header, and never stored. On success
 * the session token is stored for this tab and returned.
 */
export async function unlockOwnerSession(token: string): Promise<UnlockResult> {
  let res: Response;
  try {
    res = await fetch('/api/owner/session', {
      method: 'POST',
      headers: { 'x-owner-token': token },
    });
  } catch {
    return { ok: false, error: 'Owner session request failed.' };
  }
  const data = (await res.json().catch(() => ({}))) as {
    session_token?: string;
    lifetime_secs?: number;
    error?: string;
  };
  if (!res.ok || !data.session_token) {
    return { ok: false, error: data.error ?? 'Owner proof refused.' };
  }
  storeOwnerSession(data.session_token);
  return {
    ok: true,
    session: data.session_token,
    lifetimeSecs: data.lifetime_secs ?? null,
  };
}

/**
 * Fetch an owner-only endpoint with the session header. A refusal
 * (403) is reported distinctly so callers can drop the dead session
 * and ask the owner to unlock again instead of retrying forever.
 */
export async function fetchOwnerJson<T>(
  path: string,
  session: string,
): Promise<OwnerFetchResult<T>> {
  let res: Response;
  try {
    res = await fetch(path, {
      headers: { 'x-owner-session': session },
    });
  } catch {
    return { ok: false, error: 'Owner request failed.', refused: false };
  }
  const data = (await res.json().catch(() => ({}))) as T & {
    error?: string;
  };
  if (!res.ok) {
    return {
      ok: false,
      error: data.error ?? 'Owner request refused.',
      refused: res.status === 403,
    };
  }
  return { ok: true, data };
}

/**
 * POST JSON to an owner-only endpoint with the session header.
 * Same refusal contract as fetchOwnerJson: 403 means the session
 * is dead and the caller should ask for proof again. The body is
 * judged server-side; an idempotent repeat is a success the
 * server reports honestly (changed: false), never a client guess.
 */
export async function postOwnerJson<T>(
  path: string,
  session: string,
  payload: Record<string, unknown>,
): Promise<OwnerFetchResult<T>> {
  let res: Response;
  try {
    res = await fetch(path, {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        'x-owner-session': session,
      },
      body: JSON.stringify(payload),
    });
  } catch {
    return { ok: false, error: 'Owner request failed.', refused: false };
  }
  const data = (await res.json().catch(() => ({}))) as T & {
    error?: string;
  };
  if (!res.ok) {
    return {
      ok: false,
      error: data.error ?? 'Owner request refused.',
      refused: res.status === 403,
    };
  }
  return { ok: true, data };
}

/** Human wording for a session lifetime, for status lines. */
export function describeLifetime(lifetimeSecs: number | null): string {
  if (lifetimeSecs == null || lifetimeSecs <= 0) {
    return 'Owner session active.';
  }
  if (lifetimeSecs < 3600) {
    const minutes = Math.round(lifetimeSecs / 60);
    return `Owner session active for about ${minutes} minute${minutes === 1 ? '' : 's'}.`;
  }
  const hours = Math.round((lifetimeSecs / 3600) * 10) / 10;
  return `Owner session active for about ${hours} hour${hours === 1 ? '' : 's'}.`;
}
