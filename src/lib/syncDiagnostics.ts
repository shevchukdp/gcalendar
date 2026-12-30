import type { SyncIssueDto, SyncStatusDto } from './types';

export type SyncDiagnosticKind =
  | 'retry_after'
  | 'proxy_hint'
  | 'gone_calendar'
  | 'auth_expired'
  | 'generic';

export interface SyncDiagnosticCounts {
  pendingQueue: number;
  openConflicts: number;
  syncIssues: number;
}

const RETRY_AFTER_RE = /retry after (\d+)s/i;

export function parseRetryAfterSeconds(message: string | null | undefined): number | null {
  const raw = (message ?? '').trim();
  if (!raw) return null;
  const match = raw.match(RETRY_AFTER_RE);
  if (!match) return null;
  const seconds = Number.parseInt(match[1], 10);
  return Number.isFinite(seconds) && seconds >= 0 ? seconds : null;
}

export function syncDiagnosticKind(message: string | null | undefined): SyncDiagnosticKind | null {
  const raw = (message ?? '').trim();
  if (!raw) return null;
  if (parseRetryAfterSeconds(raw) !== null) return 'retry_after';
  if (
    raw.includes('proxy or middlebox') ||
    raw.includes('Settings → Network proxy') ||
    raw.includes('Network proxy')
  ) {
    return 'proxy_hint';
  }
  if (/Gone \(410\)/i.test(raw)) return 'gone_calendar';
  if (
    raw.includes('access_denied') ||
    raw.includes('invalid_grant') ||
    raw.includes('re-authorization')
  ) {
    return 'auth_expired';
  }
  return 'generic';
}

export function sanitizeDiagnosticCount(n: number): number {
  if (!Number.isFinite(n)) return 0;
  return Math.max(0, Math.trunc(n));
}

export function syncDiagnosticCounts(
  status: SyncStatusDto,
  issues: SyncIssueDto[],
): SyncDiagnosticCounts {
  return {
    pendingQueue: sanitizeDiagnosticCount(status.pendingQueueCount),
    openConflicts: sanitizeDiagnosticCount(status.openConflictsCount),
    syncIssues: sanitizeDiagnosticCount(issues.length),
  };
}
