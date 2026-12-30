/**
 * GM3 dialog framework helpers. Mirrors the dialog scrim/fade/chrome contract
 * already expressed by the CSS tokens in src/app.css and keeps backdrop-click
 * dismissal gated to dismissible dialogs only.
 */

export const MODAL_DURATION_FULL_MS = 200;
export const MODAL_DURATION_MINIMAL_MS = 120;
export const MODAL_DURATION_OFF_MS = 0;
export const MODAL_DURATION_REDUCED_MS = 110;

/** Backdrop click dismissal gate: blocking confirms always ignore backdrop clicks. */
export function modalBackdropClicked(closeOnOutside: boolean, clicked: boolean): boolean {
  return closeOnOutside && clicked;
}

/** True only when the click landed on the backdrop element itself, not its modal children. */
export function modalBackdropClickOnBackdrop(
  targetIsBackdrop: boolean,
  closeOnOutside: boolean,
): boolean {
  return modalBackdropClicked(closeOnOutside, targetIsBackdrop);
}

/** Cubic ease-out fade progress for a modal slot; off (0 ms) resolves to instant 1.0. */
export function modalFadeProgress(elapsedMs: number, durationMs: number): number {
  if (durationMs <= 0) return 1;
  const clamped = Math.min(1, Math.max(0, elapsedMs / durationMs));
  return 1 - Math.pow(1 - clamped, 3);
}

/**
 * Resolve the effective modal fade slot from the motion tier and the OS
 * reduced-motion preference. Matches src/app.css: off is instant; reduced
 * motion without an explicit override uses 110 ms; minimal uses 120 ms;
 * full uses 200 ms.
 */
export function resolveModalDurationMs(
  motion: 'full' | 'minimal' | 'off',
  prefersReducedMotion: boolean,
  motionExplicit: boolean,
): number {
  if (motion === 'off') return MODAL_DURATION_OFF_MS;
  if (prefersReducedMotion && !motionExplicit) return MODAL_DURATION_REDUCED_MS;
  if (motion === 'minimal') return MODAL_DURATION_MINIMAL_MS;
  return MODAL_DURATION_FULL_MS;
}
