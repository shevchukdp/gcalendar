import { describe, expect, it } from 'vitest';

import { syncDiagnosticCounts, syncDiagnosticKind } from './syncDiagnostics';
import { syncErrorHintText } from './locales/helpers';
import type { SyncIssueDto, SyncStatusDto } from './types';

const status: SyncStatusDto = {
  state: 'error',
  lastSyncedAt: null,
  pendingQueueCount: 4,
  openConflictsCount: 2,
  lastError: null,
};

const issues: SyncIssueDto[] = [
  {
    scope: 'calendar',
    targetId: 'holiday',
    message: 'calendar holiday: Gone (410): deleted',
    firstSeen: '2026-12-30T00:00:00Z',
    lastSeen: '2026-12-30T01:00:00Z',
  },
];

describe('Cluster N sync diagnostics helpers', () => {
  it('classifies backend sync error diagnostics', () => {
    expect(syncDiagnosticKind(null)).toBeNull();
    expect(syncDiagnosticKind('  ')).toBeNull();
    expect(syncDiagnosticKind('Retryable (429): quota (retry after 7s)')).toBe('retry_after');
    expect(
      syncDiagnosticKind(
        'unparseable response (120 bytes): <html> — non-JSON body: possibly a proxy or middlebox (set a proxy address in Settings → Network proxy)',
      ),
    ).toBe('proxy_hint');
    expect(syncDiagnosticKind('calendar hol: Gone (410): deleted')).toBe('gone_calendar');
    expect(syncDiagnosticKind('Google OAuth error: invalid_grant')).toBe('auth_expired');
    expect(syncDiagnosticKind('network timeout')).toBe('generic');
  });

  it('localizes retry-after, proxy, gone-calendar and generic error hints across all five locales', () => {
    const retryRaw = 'Retryable (429): quota (retry after 17s)';
    for (const lang of ['en', 'id', 'ru', 'uk', 'de'] as const) {
      const hint = syncErrorHintText(lang, retryRaw);
      expect(hint).toContain('17');
      expect(hint).not.toContain('{');
      expect(hint).not.toBe(retryRaw);
    }

    expect(syncErrorHintText('en', 'possibly a proxy or middlebox')).toContain('Network proxy');
    expect(syncErrorHintText('uk', 'possibly a proxy or middlebox')).toContain('проксі');
    expect(syncErrorHintText('ru', 'Gone (410): deleted')).toContain('календарь');
    expect(syncErrorHintText('id', 'invalid_grant')).toBe('Sesi Google kedaluwarsa — silakan hubungkan ulang');
    expect(syncErrorHintText('de', 'plain timeout')).toBe('plain timeout');
    expect(syncErrorHintText('en', '')).toBe('');
  });

  it('clamps diagnostic counts safely', () => {
    const counts = syncDiagnosticCounts(status, issues);
    expect(counts.pendingQueue).toBe(4);
    expect(counts.openConflicts).toBe(2);
    expect(counts.syncIssues).toBe(1);

    const negative = syncDiagnosticCounts(
      { ...status, pendingQueueCount: -3, openConflictsCount: Number.NaN },
      [],
    );
    expect(negative.pendingQueue).toBe(0);
    expect(negative.openConflicts).toBe(0);
    expect(negative.syncIssues).toBe(0);
  });
});
