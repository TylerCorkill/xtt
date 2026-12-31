/* The sign-in this tab started, kept across the provider's redirect so that `signin-done`
 * can name the provider. Storage errors are swallowed: sign-in never depends on this. */
import { track } from './analytics';
import type { Provider } from './auth';

const KEY = 'xtt:signin';
/* 10 minutes at the provider plus 10 for the two-factor code, the server's limits. */
const TTL_MS = 20 * 60 * 1000;
const PROVIDERS: readonly string[] = ['github', 'google', 'apple', 'dev'] satisfies Provider[];

export function startSignin(provider: string): void {
  if (!PROVIDERS.includes(provider)) return;
  track('signin-start', { provider });
  try { sessionStorage.setItem(KEY, JSON.stringify({ provider, at: Date.now() })); } catch {}
}

/** Call when a signed-in user is seen. Sends once per remembered start. */
export function finishSignin(): void {
  try {
    const raw = sessionStorage.getItem(KEY);
    if (!raw) return;
    sessionStorage.removeItem(KEY);
    const { provider, at } = JSON.parse(raw) as { provider: string; at: number };
    if (PROVIDERS.includes(provider) && Date.now() - at <= TTL_MS) track('signin-done', { provider });
  } catch {}
}

export function forgetSignin(): void {
  try { sessionStorage.removeItem(KEY); } catch {}
}
