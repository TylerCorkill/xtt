/** How long the board took to be ready, as one of four groups. Each includes its lower bound. */
export function loadGroup(ms: number): '<2s' | '2–5s' | '5–15s' | '>15s' {
  if (ms < 2000) return '<2s';
  if (ms < 5000) return '2–5s';
  if (ms < 15000) return '5–15s';
  return '>15s';
}
