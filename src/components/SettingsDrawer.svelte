<script lang="ts">
  import {
    AlertTriangle,
    Bell,
    BookOpen,
    CheckCircle,
    CheckCircle2,
    DatabaseBackup,
    Download,
    FileSearch,
    Globe,
    Monitor,
    Plus,
    RefreshCw,
    RotateCcw,
    ShieldAlert,
    Upload,
    UserCheck,
    UserPlus,
    WifiOff,
    X,
  } from 'lucide-svelte';
  import { appStore, isTauriRuntime } from '../lib/stores/app.svelte';
  import { fmt, i18n } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import Dropdown from './Dropdown.svelte';
  import {
    backupExportSummary,
    backupInspectSummary,
    backupPathValid,
    backupRestoreSummary,
    obsidianErrorText,
    proxyUrlValid,
    syncErrorHintText,
  } from '../lib/locales/helpers';
  import type { LocaleDictionary } from '../lib/locales/id';
  import { syncDiagnosticCounts } from '../lib/syncDiagnostics';
  import type {
    AccountDto,
    AccountStatus,
    AnimationMode,
    CalendarView,
    Language,
    SyncIssueDto,
    TaskbarPlacement,
    ThemeMode,
  } from '../lib/types';

  interface Props {
    onClose: () => void;
    onOpenOAuth: () => void;
    onRestoreBackup: (path: string) => void;
    onRemoveAccount: (account: AccountDto) => void;
  }

  let { onClose, onOpenOAuth, onRestoreBackup, onRemoveAccount }: Props = $props();

  const d = $derived(i18n.dict);
  const diagnostics = $derived(syncDiagnosticCounts(appStore.sync, appStore.syncIssues));
  let toastTestSent = $state(false);
  let shortcutDraft = $state(appStore.settings.quickAddShortcut);
  let headerTitleDraft = $state(appStore.settings.headerTitle ?? '');
  let proxyUrlDraft = $state(appStore.settings.proxyUrl ?? '');
  let proxyInvalid = $state(false);
  let obsidianVaultDraft = $state(appStore.settings.obsidianVaultPath ?? '');
  let obsidianFolderDraft = $state(appStore.settings.obsidianNoteFolder ?? '');
  let backupPathDraft = $state('');
  let exportingBackup = $state(false);
  let inspectingBackup = $state(false);
  let backupErrorMsg = $state<string | null>(null);
  let accountEmailDraft = $state('');
  let accountDisplayNameDraft = $state('');
  let accountIsPrimaryDraft = $state(false);
  let accountAdding = $state(false);
  let accountFormError = $state<string | null>(null);

  $effect(() => {
    shortcutDraft = appStore.settings.quickAddShortcut;
    headerTitleDraft = appStore.settings.headerTitle ?? '';
    proxyUrlDraft = appStore.settings.proxyUrl ?? '';
    obsidianVaultDraft = appStore.settings.obsidianVaultPath ?? '';
    obsidianFolderDraft = appStore.settings.obsidianNoteFolder ?? '';
  });

  function commitProxyUrl(draft: string): void {
    const trimmed = draft.trim();
    if (!proxyUrlValid(trimmed)) {
      proxyInvalid = true;
      return;
    }
    proxyInvalid = false;
    if (trimmed !== appStore.settings.proxyUrl) {
      void appStore.updateSettings({ proxyUrl: trimmed });
    }
  }

  function commitObsidianVaultPath(draft: string): void {
    const trimmed = draft.trim();
    if (trimmed !== appStore.settings.obsidianVaultPath) {
      void appStore.updateSettings({ obsidianVaultPath: trimmed });
    }
  }

  function commitObsidianNoteFolder(draft: string): void {
    const trimmed = draft.trim();
    if (trimmed !== appStore.settings.obsidianNoteFolder) {
      void appStore.updateSettings({ obsidianNoteFolder: trimmed });
    }
  }

  async function fillDefaultBackupPath() {
    backupErrorMsg = null;
    const path = await appStore.defaultBackupPath();
    if (path) {
      backupPathDraft = path;
    } else {
      backupErrorMsg = appStore.errorBanner ?? d.errors.generic;
    }
  }

  async function runExportBackup() {
    if (exportingBackup) return;
    exportingBackup = true;
    backupErrorMsg = null;
    try {
      const res = await appStore.exportBackup(backupPathDraft);
      if (!res) backupErrorMsg = appStore.errorBanner ?? d.errors.saveFailed;
    } finally {
      exportingBackup = false;
    }
  }

  async function runInspectBackup() {
    if (inspectingBackup) return;
    inspectingBackup = true;
    backupErrorMsg = null;
    try {
      const res = await appStore.inspectBackup(backupPathDraft);
      if (!res) backupErrorMsg = appStore.errorBanner ?? d.errors.loadFailed;
    } finally {
      inspectingBackup = false;
    }
  }

  function requestRestoreBackup() {
    if (!backupPathValid(backupPathDraft)) {
      backupErrorMsg = d.backup.pathRequired;
      return;
    }
    backupErrorMsg = null;
    onRestoreBackup(backupPathDraft.trim());
  }

  function parseSnapshotSummary(json: string): string {
    try {
      const obj = JSON.parse(json) as {
        summary?: string;
        title?: string;
        startAt?: string;
        start_at?: string;
      };
      const label = obj.summary || obj.title || '';
      const time = obj.startAt || obj.start_at || '';
      return time ? `${label} (${time})` : label;
    } catch {
      return json.slice(0, 100);
    }
  }

  async function sendTestToast() {
    if (!isTauriRuntime()) return;
    await ipc.testToastNotification();
    toastTestSent = true;
    setTimeout(() => {
      toastTestSent = false;
    }, 2500);
  }

  async function disconnectGoogle() {
    if (!isTauriRuntime()) return;
    const status = await ipc.oauthDisconnect();
    appStore.oauth = status;
  }

  function accountStatusLabel(dict: LocaleDictionary, status: AccountStatus): string {
    switch (status) {
      case 'connected':
        return dict.settings.accountStatusConnected;
      case 'reauth':
        return dict.settings.accountStatusReauth;
      case 'error':
        return dict.settings.accountStatusError;
      case 'offline':
        return dict.settings.accountStatusOffline;
      case 'revoked':
        return dict.settings.accountStatusRevoked;
    }
  }

  function accountStatusColors(status: AccountStatus): string {
    if (status === 'connected') {
      return 'background-color: var(--success-bg); border-color: var(--success-border); color: var(--success);';
    }
    if (status === 'reauth' || status === 'offline') {
      return 'background-color: var(--warning-bg); border-color: var(--warning-border); color: var(--warning);';
    }
    return 'background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);';
  }

  async function submitAddAccount(e: SubmitEvent) {
    e.preventDefault();
    if (accountAdding) return;
    const email = accountEmailDraft.trim();
    if (!email) {
      accountFormError = d.settings.accountValidationEmail;
      return;
    }
    accountFormError = null;
    accountAdding = true;
    try {
      const created = await appStore.addAccount({
        email,
        displayName: accountDisplayNameDraft.trim() || undefined,
        isPrimary: accountIsPrimaryDraft,
      });
      if (created) {
        accountEmailDraft = '';
        accountDisplayNameDraft = '';
        accountIsPrimaryDraft = false;
      } else {
        accountFormError = appStore.errorBanner ?? d.errors.saveFailed;
      }
    } finally {
      accountAdding = false;
    }
  }

  function syncIssueTargetLabel(issue: SyncIssueDto): string {
    if (issue.scope === 'calendar') {
      return appStore.calendars.find((c) => c.id === issue.targetId)?.summary ?? issue.targetId;
    }
    if (issue.scope === 'task_list') {
      return appStore.taskLists.find((l) => l.id === issue.targetId)?.title ?? issue.targetId;
    }
    if (issue.scope === 'tasks') return d.tasks.title;
    return issue.targetId || issue.scope;
  }

  function conflictBadgeColor(mode: string) {
    if (mode === 'docked') {
      return 'background-color: var(--success-bg); color: var(--success); border-color: var(--success-border);';
    }
    if (mode === 'floating_fallback') {
      return 'background-color: var(--warning-bg); color: var(--warning); border-color: var(--warning-border);';
    }
    return 'background-color: var(--bg-surface); color: var(--text-muted); border-color: var(--border-subtle);';
  }
</script>

<aside
  aria-label={d.settings.title}
  class="gm3-drawer-right fixed inset-y-0 right-0 z-40 flex w-full max-w-[460px] flex-col border-l"
  style="background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
>
  <div
    class="flex items-center justify-between border-b px-5 py-4"
    style="border-color: var(--border-grid);"
  >
    <h2 class="text-[18px] font-semibold" style="color: var(--text-primary);">
      {d.settings.title}
    </h2>
    <button
      type="button"
      onclick={onClose}
      aria-label={d.common.close}
      class="gm3-pressable gm3-hover-surface flex h-8 w-8 items-center justify-center rounded-full"
      style="color: var(--text-secondary);"
    >
      <X size={18} />
    </button>
  </div>

  <div class="flex-1 space-y-6 overflow-y-auto px-5 py-4 text-[13px]">
    <!-- 1. Google Accounts -->
    <section class="space-y-3">
      <h3 class="flex items-center gap-2 text-[14px] font-semibold" style="color: var(--text-primary);">
        <UserCheck size={16} style="color: var(--accent);" />
        <span>{d.settings.accountsSection}</span>
      </h3>

      <div
        class="space-y-3 rounded-xl border p-3.5"
        style="background-color: var(--bg-surface); border-color: var(--border-grid);"
      >
        {#if appStore.accounts.length === 0}
          <p class="text-[12px]" style="color: var(--text-muted);">
            {d.settings.accountsEmpty}
          </p>
        {:else}
          <div class="space-y-2" role="list" aria-label={d.settings.accountsSection}>
            {#each appStore.accounts as account (account.id)}
              {@const statusLabel = accountStatusLabel(d, account.status)}
              {@const statusColors = accountStatusColors(account.status)}
              <div
                role="listitem"
                class="flex flex-wrap items-center justify-between gap-2 rounded-xl border px-3 py-2"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
              >
                <div class="min-w-0 flex flex-col">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-[13px] font-medium" style="color: var(--text-primary);">
                      {account.accountEmail}
                    </span>
                    {#if account.isPrimary}
                      <span
                        class="rounded-full border px-2 py-0.5 text-[10.5px] font-medium"
                        style="background-color: var(--accent-container); border-color: var(--border-subtle); color: var(--on-accent-container);"
                      >
                        {d.settings.accountPrimaryBadge}
                      </span>
                    {/if}
                    <span
                      class="rounded-full border px-2 py-0.5 text-[10.5px] font-medium"
                      style={statusColors}
                    >
                      {statusLabel}
                    </span>
                  </div>
                  {#if account.displayName}
                    <span class="text-[11px]" style="color: var(--text-secondary);">
                      {account.displayName}
                    </span>
                  {/if}
                </div>
                <button
                  type="button"
                  onclick={() => onRemoveAccount(account)}
                  aria-label={fmt(d.settings.accountRemoveLabel, { email: account.accountEmail })}
                  class="gm3-pressable gm3-hover-surface rounded-full border px-2.5 py-1 text-[12px]"
                  style="border-color: var(--danger-border); color: var(--danger);"
                >
                  <span>{d.settings.accountRemoveButton}</span>
                </button>
              </div>
            {/each}
          </div>
        {/if}

        <div
          class="space-y-2 rounded-xl border p-2.5"
          style="background-color: var(--bg-elevated); border-color: var(--border-grid);"
        >
          <div class="flex items-center gap-1.5 font-semibold" style="color: var(--text-secondary);">
            <UserPlus size={13} class="shrink-0" style="color: var(--accent);" />
            <span>{d.settings.accountAddButton}</span>
          </div>
          <form onsubmit={submitAddAccount} class="space-y-2">
            <label class="block space-y-1">
              <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
                {d.settings.accountEmailLabel}
              </span>
              <input
                type="email"
                bind:value={accountEmailDraft}
                placeholder={d.settings.accountEmailPlaceholder}
                aria-label={d.settings.accountEmailLabel}
                class="h-9 w-full rounded-lg border px-2.5 text-[13px]"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
              />
            </label>
            <label class="block space-y-1">
              <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
                {d.settings.accountDisplayNameLabel}
              </span>
              <input
                type="text"
                bind:value={accountDisplayNameDraft}
                placeholder={d.settings.accountDisplayNamePlaceholder}
                aria-label={d.settings.accountDisplayNameLabel}
                class="h-9 w-full rounded-lg border px-2.5 text-[13px]"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
              />
            </label>
            <label class="flex items-center gap-2.5 text-[13px]">
              <input
                type="checkbox"
                checked={accountIsPrimaryDraft}
                onchange={(e) => (accountIsPrimaryDraft = e.currentTarget.checked)}
                aria-label={d.settings.accountPrimaryLabel}
              />
              <span style="color: var(--text-primary);">{d.settings.accountPrimaryLabel}</span>
            </label>
            {#if accountFormError}
              <div
                role="alert"
                class="rounded-xl border px-3 py-2 text-[12px]"
                style="background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);"
              >
                {accountFormError}
              </div>
            {/if}
            <button
              type="submit"
              disabled={accountAdding}
              class="gm3-pressable gm3-hover-surface inline-flex items-center gap-2 rounded-full border px-4 py-1.5 text-[12px] font-medium disabled:opacity-45"
              style="border-color: var(--border-subtle); background-color: var(--bg-surface); color: var(--text-primary);"
            >
              <Plus size={13} />
              <span>{accountAdding ? d.common.loading : d.settings.accountAddButton}</span>
            </button>
          </form>
        </div>
      </div>

      <div
        class="rounded-xl border p-3.5"
        style="background-color: var(--bg-surface); border-color: var(--border-grid);"
      >
        <div class="flex items-center gap-1.5 font-semibold" style="color: var(--text-secondary);">
          <UserCheck size={13} class="shrink-0" style="color: var(--accent);" />
          <span>{d.settings.accountSection}</span>
        </div>
        {#if appStore.oauth.state === 'connected'}
          <div class="space-y-2">
            <div class="flex items-center justify-between gap-2">
              <div class="min-w-0">
                <div class="flex items-center gap-1.5">
                  {#if appStore.sync.state === 'error'}
                    <AlertTriangle size={14} class="shrink-0" style="color: var(--danger);" />
                  {:else if appStore.sync.state === 'offline'}
                    <WifiOff size={14} class="shrink-0" style="color: var(--warning);" />
                  {:else if appStore.sync.state === 'syncing'}
                    <RefreshCw
                      size={14}
                      class="shrink-0 {appStore.settings.animationMode !== 'off' ? 'gm3-sync-spin' : ''}"
                      style="color: var(--text-muted);"
                    />
                  {:else if appStore.isSynced}
                    <CheckCircle2 size={14} class="shrink-0" style="color: var(--success);" />
                  {/if}
                  <div class="truncate font-medium" style="color: var(--text-primary);">
                    {fmt(d.settings.connectedAs, {
                      email: appStore.oauth.accountEmail ?? 'Google',
                    })}
                  </div>
                </div>
                {#if appStore.sync.lastSyncedAt}
                  <div class="tabular-nums mt-0.5 text-[11px]" style="color: var(--text-muted);">
                    {appStore.sync.lastSyncedAt}
                  </div>
                {/if}
              </div>
              <div class="flex shrink-0 gap-1.5">
                <button
                  type="button"
                  onclick={() => appStore.syncNow()}
                  class="gm3-pressable inline-flex items-center gap-1 rounded-full border px-2.5 py-1 text-[12px]"
                  style="border-color: var(--border-subtle); background-color: var(--bg-elevated);"
                >
                  <RefreshCw
                    size={12}
                    class={appStore.sync.state === 'syncing' && appStore.settings.animationMode !== 'off'
                      ? 'gm3-sync-spin'
                      : ''}
                    style="color: {appStore.sync.state === 'syncing' ? 'var(--text-muted)' : 'inherit'};"
                  />
                  <span>{d.topbar.syncNow}</span>
                </button>
                <button
                  type="button"
                  onclick={disconnectGoogle}
                  class="gm3-pressable rounded-full border px-2.5 py-1 text-[12px]"
                  style="border-color: var(--danger-border); color: var(--danger);"
                >
                  {d.settings.disconnectGoogle}
                </button>
              </div>
            </div>

            {#if appStore.sync.lastError}
              <div
                class="flex items-start gap-1.5 rounded-lg border px-2.5 py-1.5 text-[11px]"
                style="background-color: {appStore.sync.state === 'offline'
                  ? 'var(--warning-bg)'
                  : 'var(--danger-bg)'}; border-color: {appStore.sync.state === 'offline'
                  ? 'var(--warning-border)'
                  : 'var(--danger-border)'}; color: {appStore.sync.state === 'offline'
                  ? 'var(--warning)'
                  : 'var(--danger)'};"
              >
                <AlertTriangle size={13} class="mt-0.5 shrink-0" />
                <span class="break-words">{syncErrorHintText(i18n.lang, appStore.sync.lastError)}</span>
              </div>
            {/if}

            <div
              class="mt-2 space-y-1 rounded-xl border p-2.5 text-[11px]"
              role="group"
              aria-label={d.settings.syncDiagnosticsHeading}
              style="background-color: var(--bg-elevated); border-color: var(--border-grid);"
            >
              <div class="flex items-center gap-1.5 font-semibold" style="color: var(--text-secondary);">
                <RefreshCw size={13} class="shrink-0" style="color: var(--accent);" />
                <span>{d.settings.syncDiagnosticsHeading}</span>
              </div>
              <div class="mt-1 flex flex-wrap gap-1.5">
                <span
                  class="tabular-nums rounded-full border px-2 py-0.5 text-[10.5px]"
                  style="background-color: var(--bg-surface); border-color: var(--border-grid); color: var(--text-secondary);"
                >
                  {fmt(d.settings.syncDiagnosticsPending, { n: diagnostics.pendingQueue })}
                </span>
                <span
                  class="tabular-nums rounded-full border px-2 py-0.5 text-[10.5px]"
                  style="background-color: {diagnostics.openConflicts > 0
                    ? 'var(--warning-bg)'
                    : 'var(--bg-surface)'}; border-color: {diagnostics.openConflicts > 0
                    ? 'var(--warning-border)'
                    : 'var(--border-grid)'}; color: {diagnostics.openConflicts > 0
                    ? 'var(--warning)'
                    : 'var(--text-secondary)'};"
                >
                  {fmt(d.settings.syncDiagnosticsConflicts, { n: diagnostics.openConflicts })}
                </span>
                <span
                  class="tabular-nums rounded-full border px-2 py-0.5 text-[10.5px]"
                  style="background-color: {diagnostics.syncIssues > 0
                    ? 'var(--warning-bg)'
                    : 'var(--bg-surface)'}; border-color: {diagnostics.syncIssues > 0
                    ? 'var(--warning-border)'
                    : 'var(--border-grid)'}; color: {diagnostics.syncIssues > 0
                    ? 'var(--warning)'
                    : 'var(--text-secondary)'};"
                >
                  {fmt(d.settings.syncDiagnosticsIssues, { n: diagnostics.syncIssues })}
                </span>
              </div>
              <div class="tabular-nums text-[10.5px]" style="color: var(--text-muted);">
                {d.settings.syncDiagnosticsLastSynced}: {appStore.sync.lastSyncedAt ?? d.settings.syncDiagnosticsNever}
              </div>
            </div>
          </div>
        {:else if appStore.oauth.state === 'expired'}
          <div class="flex items-center justify-between gap-2">
            <span class="text-[12px] font-medium" style="color: var(--warning);">
              {d.settings.expiredSession}
            </span>
            <button
              type="button"
              onclick={onOpenOAuth}
              class="gm3-pressable shrink-0 rounded-full px-3.5 py-1.5 text-[12px] font-semibold"
              style="background-color: var(--accent); color: var(--on-accent);"
            >
              {d.common.reconnectGoogle}
            </button>
          </div>
        {:else}
          <div class="flex items-center justify-between gap-2">
            <span class="text-[12px]" style="color: var(--text-secondary);">
              {d.settings.notConnected}
            </span>
            <button
              type="button"
              onclick={onOpenOAuth}
              class="gm3-pressable shrink-0 rounded-full px-3.5 py-1.5 text-[12px] font-semibold"
              style="background-color: var(--accent); color: var(--on-accent);"
            >
              {d.settings.setupGoogle}
            </button>
          </div>
        {/if}
      </div>
    </section>

    <!-- 2. Network Proxy -->
    <section class="space-y-3 border-t pt-4" style="border-color: var(--border-grid);">
      <h3 class="flex items-center gap-2 text-[14px] font-semibold" style="color: var(--text-primary);">
        <Globe size={16} style="color: var(--accent);" />
        <span>{d.settings.proxySection}</span>
      </h3>

      <p class="text-[11px]" style="color: var(--text-muted);">{d.settings.proxyHint}</p>

      <label class="block space-y-1">
        <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
          {d.settings.proxyLabel}
        </span>
        <input
          type="text"
          bind:value={proxyUrlDraft}
          placeholder="http://proxy:3128"
          onblur={() => commitProxyUrl(proxyUrlDraft)}
          onkeydown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              e.currentTarget.blur();
            }
          }}
          class="h-9 w-full rounded-lg border px-2.5 text-[13px]"
          style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
        />
      </label>

      {#if proxyInvalid}
        <p class="text-[11px]" style="color: var(--danger);">{d.settings.proxyInvalid}</p>
      {/if}
    </section>

    <!-- 3. Appearance & Language -->
    <section class="space-y-3 border-t pt-4" style="border-color: var(--border-grid);">
      <h3 class="text-[14px] font-semibold" style="color: var(--text-primary);">
        {d.settings.appearanceSection}
      </h3>

      <label class="block space-y-1">
        <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
          {d.settings.headerName}
        </span>
        <input
          type="text"
          maxlength={32}
          bind:value={headerTitleDraft}
          placeholder={d.settings.headerNamePlaceholder}
          onblur={() => {
            const trimmed = headerTitleDraft.trim().slice(0, 32);
            const nextVal = trimmed && trimmed !== d.appName ? trimmed : null;
            if (nextVal !== appStore.settings.headerTitle) {
              void appStore.updateSettings({ headerTitle: nextVal ?? '' });
            }
          }}
          onkeydown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              e.currentTarget.blur();
            }
          }}
          class="h-9 w-full rounded-lg border px-2.5 text-[13px]"
          style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
        />
      </label>

      <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <div class="space-y-1">
          <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
            {d.settings.language}
          </span>
          <Dropdown
            fullWidth={true}
            ariaLabel={d.settings.language}
            value={appStore.settings.language}
            options={[
              { value: 'en', label: d.settings.languageEn },
              { value: 'ru', label: d.settings.languageRu },
              { value: 'uk', label: d.settings.languageUk },
              { value: 'de', label: d.settings.languageDe },
              { value: 'id', label: d.settings.languageId },
            ]}
            onChange={(v) => void appStore.updateSettings({ language: v as Language })}
          />
        </div>

        <div class="space-y-1">
          <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
            {d.settings.theme}
          </span>
          <Dropdown
            fullWidth={true}
            ariaLabel={d.settings.theme}
            value={appStore.settings.theme}
            options={[
              { value: 'system', label: d.settings.themeSystem },
              { value: 'light', label: d.settings.themeLight },
              { value: 'dark', label: d.settings.themeDark },
            ]}
            onChange={(v) => void appStore.updateSettings({ theme: v as ThemeMode })}
          />
        </div>
      </div>

      <div class="space-y-1">
        <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
          {d.settings.animation}
        </span>
        <Dropdown
          fullWidth={true}
          ariaLabel={d.settings.animation}
          value={appStore.settings.animationMode}
          options={[
            { value: 'full', label: d.settings.animationFull },
            { value: 'minimal', label: d.settings.animationMinimal },
            { value: 'off', label: d.settings.animationOff },
          ]}
          onChange={(v) => void appStore.setExplicitAnimationMode(v as AnimationMode)}
        />
      </div>
    </section>

    <!-- 4. Calendar Defaults -->
    <section class="space-y-3 border-t pt-4" style="border-color: var(--border-grid);">
      <h3 class="text-[14px] font-semibold" style="color: var(--text-primary);">
        {d.settings.calendarSection}
      </h3>

      <div class="grid grid-cols-1 gap-3 sm:grid-cols-3">
        <div class="space-y-1">
          <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
            {d.settings.defaultView}
          </span>
          <Dropdown
            fullWidth={true}
            ariaLabel={d.settings.defaultView}
            value={appStore.settings.defaultView}
            options={[
              { value: 'day', label: d.topbar.viewDay },
              { value: 'week', label: d.topbar.viewWeek },
              { value: 'month', label: d.topbar.viewMonth },
              { value: 'agenda', label: d.topbar.viewAgenda },
            ]}
            onChange={(v) => void appStore.updateSettings({ defaultView: v as CalendarView })}
          />
        </div>

        <div class="space-y-1">
          <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
            {d.settings.weekStartsOn}
          </span>
          <Dropdown
            fullWidth={true}
            ariaLabel={d.settings.weekStartsOn}
            value={String(appStore.settings.weekStartsOn)}
            options={[
              { value: '1', label: d.settings.weekStartMonday },
              { value: '0', label: d.settings.weekStartSunday },
              { value: '6', label: d.settings.weekStartSaturday },
            ]}
            onChange={(v) =>
              void appStore.updateSettings({
                weekStartsOn: Number(v) as 0 | 1 | 6,
              })}
          />
        </div>

        <div class="space-y-1">
          <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
            {d.settings.timeFormat}
          </span>
          <Dropdown
            fullWidth={true}
            ariaLabel={d.settings.timeFormat}
            value={appStore.settings.timeFormat}
            options={[
              { value: '24h', label: d.settings.time24h },
              { value: '12h', label: d.settings.time12h },
            ]}
            onChange={(v) =>
              void appStore.updateSettings({ timeFormat: v as '24h' | '12h' })}
          />
        </div>
      </div>

      <label class="flex items-center gap-2.5 text-[13px]">
        <input
          type="checkbox"
          checked={appStore.settings.showTasksInAllDay}
          onchange={(e) =>
            appStore.updateSettings({ showTasksInAllDay: e.currentTarget.checked })}
        />
        <span style="color: var(--text-primary);">{d.settings.showTasksInAllDay}</span>
      </label>
    </section>

    <!-- 5. Windows Desktop & Notifications -->
    <section class="space-y-3 border-t pt-4" style="border-color: var(--border-grid);">
      <h3 class="flex items-center gap-2 text-[14px] font-semibold" style="color: var(--text-primary);">
        <Monitor size={16} style="color: var(--accent);" />
        <span>{d.settings.desktopSection}</span>
      </h3>

      <div class="space-y-1 rounded-xl border p-3" style="background-color: var(--bg-surface); border-color: var(--border-grid);">
        <label class="flex items-center gap-2.5 text-[13px]">
          <input
            type="checkbox"
            checked={appStore.settings.logWindow}
            onchange={(e) =>
              void appStore.updateSettings({ logWindow: e.currentTarget.checked })}
          />
          <span style="color: var(--text-primary);">{d.settings.logWindowLabel}</span>
        </label>
        <p class="mt-0.5 text-[11px]" style="color: var(--text-muted);">{d.settings.logWindowHint}</p>
      </div>

      <label class="flex items-center gap-2.5 text-[13px]">
        <input
          type="checkbox"
          checked={appStore.settings.autostart}
          onchange={(e) => appStore.updateSettings({ autostart: e.currentTarget.checked })}
        />
        <span style="color: var(--text-primary);">{d.settings.autostart}</span>
      </label>

      <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <label class="space-y-1">
          <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
            {d.settings.globalShortcut}
          </span>
          <input
            type="text"
            bind:value={shortcutDraft}
            onblur={() => {
              const trimmed = shortcutDraft.trim();
              if (trimmed && trimmed !== appStore.settings.quickAddShortcut) {
                void appStore.updateSettings({ quickAddShortcut: trimmed });
              }
            }}
            class="h-9 w-full rounded-lg border px-2.5 text-[12px]"
            style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
          />
        </label>

        <label class="space-y-1">
          <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
            {d.settings.snoozeMinutes}
          </span>
          <input
            type="number"
            min={1}
            max={120}
            value={appStore.settings.snoozeMinutes}
            onchange={(e) => {
              const v = parseInt(e.currentTarget.value, 10);
              if (Number.isFinite(v)) {
                void appStore.updateSettings({ snoozeMinutes: Math.max(1, Math.min(120, v)) });
              }
            }}
            class="tabular-nums h-9 w-full rounded-lg border px-2.5 text-[12px]"
            style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
          />
        </label>
      </div>

      <!-- Daily Task Reminder -->
      <div class="flex flex-wrap items-center justify-between gap-2">
        <label class="flex items-center gap-2.5 text-[13px]">
          <input
            type="checkbox"
            checked={appStore.settings.dailyTasksReminderEnabled}
            onchange={(e) =>
              appStore.updateSettings({ dailyTasksReminderEnabled: e.currentTarget.checked })}
          />
          <span style="color: var(--text-primary);">{d.settings.dailyTasksReminder}</span>
        </label>

        {#if appStore.settings.dailyTasksReminderEnabled}
          <input
            type="time"
            aria-label={d.settings.dailyTasksReminderTime}
            value={appStore.settings.dailyTasksReminderTime}
            onchange={(e) =>
              appStore.updateSettings({ dailyTasksReminderTime: e.currentTarget.value })}
            class="tabular-nums h-8 rounded-lg border px-2 text-[12px]"
            style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
          />
        {/if}
      </div>

      <!-- Taskbar Widget + Live Host Status -->
      <div
        class="space-y-2.5 rounded-xl border p-3.5"
        style="background-color: var(--bg-surface); border-color: var(--border-grid);"
      >
        <label class="flex items-center gap-2.5 text-[13px] font-medium">
          <input
            type="checkbox"
            checked={appStore.settings.taskbarWidgetEnabled}
            onchange={(e) =>
              appStore.updateSettings({ taskbarWidgetEnabled: e.currentTarget.checked })}
          />
          <span style="color: var(--text-primary);">{d.settings.taskbarWidget}</span>
        </label>

        {#if appStore.settings.taskbarWidgetEnabled}
          <div class="space-y-1">
            <span class="block text-[12px]" style="color: var(--text-secondary);">
              {d.settings.taskbarPlacement}
            </span>
            <Dropdown
              size="sm"
              fullWidth={true}
              triggerClass="bg-[var(--bg-elevated)]"
              ariaLabel={d.settings.taskbarPlacement}
              value={appStore.settings.taskbarPlacement}
              options={[
                { value: 'auto', label: d.settings.placementAuto },
                { value: 'left_edge', label: d.settings.placementLeftEdge },
                { value: 'before_notification_area', label: d.settings.placementBeforeTray },
                { value: 'before_start_button', label: d.settings.placementBeforeStart },
              ]}
              onChange={(v) =>
                void appStore.updateSettings({
                  taskbarPlacement: v as TaskbarPlacement,
                })}
            />
          </div>
        {/if}

        <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
          <span class="text-[12px]" style="color: var(--text-muted);">
            {d.settings.hostStatusLabel}:
          </span>
          <span
            class="tabular-nums inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-medium"
            style={conflictBadgeColor(appStore.taskbarHost.mode)}
          >
            <span>
              {appStore.taskbarHost.mode === 'docked'
                ? d.settings.hostDocked
                : appStore.taskbarHost.mode === 'floating_fallback'
                  ? d.settings.hostFloating
                  : d.settings.hostDisabled}
            </span>
            {#if appStore.taskbarHost.width > 0}
              <span>
                · {Math.round(appStore.taskbarHost.width)}×{Math.round(appStore.taskbarHost.height)}
              </span>
            {/if}
          </span>
        </div>

        {#if appStore.taskbarHost.reason}
          <p class="text-[11px]" style="color: var(--text-muted);">
            {appStore.taskbarHost.reason}
          </p>
        {/if}
      </div>

      <!-- Test Toast Button -->
      <div class="flex items-center gap-3">
        <button
          type="button"
          onclick={sendTestToast}
          class="gm3-pressable gm3-hover-surface inline-flex items-center gap-2 rounded-full border px-4 py-1.5 text-[12px] font-medium"
          style="border-color: var(--border-subtle); background-color: var(--bg-surface); color: var(--text-primary);"
        >
          <Bell size={14} />
          <span>{d.settings.testToast}</span>
        </button>
        {#if toastTestSent}
          <span class="inline-flex items-center gap-1 text-[12px]" style="color: var(--success);">
            <CheckCircle size={13} />
            <span>{d.settings.testToastSent}</span>
          </span>
        {/if}
      </div>
    </section>

    <!-- 6. Obsidian -->
    <section class="space-y-3 border-t pt-4" style="border-color: var(--border-grid);">
      <h3 class="flex items-center gap-2 text-[14px] font-semibold" style="color: var(--text-primary);">
        <BookOpen size={16} style="color: var(--accent);" />
        <span>{d.obsidian.section}</span>
      </h3>

      <label class="flex items-center gap-2.5 text-[13px]">
        <input
          type="checkbox"
          checked={appStore.settings.obsidianEnabled}
          onchange={(e) =>
            void appStore.updateSettings({ obsidianEnabled: e.currentTarget.checked })}
        />
        <span style="color: var(--text-primary);">{d.obsidian.enable}</span>
      </label>

      {#if appStore.obsidian.vaultError}
        <p class="text-[11px]" style="color: var(--danger);">
          {obsidianErrorText(i18n.lang, appStore.obsidian.vaultError)}
        </p>
      {/if}

      <label class="block space-y-1">
        <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
          {d.obsidian.vaultPath}
        </span>
        <input
          type="text"
          bind:value={obsidianVaultDraft}
          onblur={() => commitObsidianVaultPath(obsidianVaultDraft)}
          onkeydown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              e.currentTarget.blur();
            }
          }}
          class="h-9 w-full rounded-lg border px-2.5 text-[13px]"
          style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
        />
      </label>

      <label class="block space-y-1">
        <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
          {d.obsidian.noteFolder}
        </span>
        <input
          type="text"
          bind:value={obsidianFolderDraft}
          onblur={() => commitObsidianNoteFolder(obsidianFolderDraft)}
          onkeydown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              e.currentTarget.blur();
            }
          }}
          class="h-9 w-full rounded-lg border px-2.5 text-[13px]"
          style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
        />
      </label>

      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onclick={() => void appStore.rescanObsidian()}
          class="gm3-pressable gm3-hover-surface rounded-full border px-3 py-1 text-[12px] font-medium"
          style="border-color: var(--border-subtle); background-color: var(--bg-elevated); color: var(--text-secondary);"
        >
          {d.obsidian.rescan}
        </button>
        {#if appStore.obsidian.enabled && appStore.obsidian.snapshot && !appStore.obsidian.vaultError}
          <span class="inline-flex items-center gap-1 text-[11px]" style="color: var(--success);">
            <CheckCircle size={13} />
            <span>{d.obsidian.scanOk}</span>
          </span>
        {/if}
      </div>

      <p class="text-[10px]" style="color: var(--text-muted);">{d.obsidian.readOnly}</p>
    </section>

    <!-- 7. Sync Conflict Recovery -->
    <section class="space-y-3 border-t pt-4" style="border-color: var(--border-grid);">
      <h3 class="flex items-center gap-2 text-[14px] font-semibold" style="color: var(--text-primary);">
        <ShieldAlert size={16} style="color: var(--warning);" />
        <span>{d.settings.conflictsSection}</span>
      </h3>

      {#if appStore.openConflicts.length === 0}
        <p class="text-[12px]" style="color: var(--text-muted);">{d.settings.noConflicts}</p>
      {:else}
        <div class="space-y-2.5">
          {#each appStore.openConflicts as conflict (conflict.id)}
            <div
              class="space-y-2 rounded-xl border p-3"
              style="background-color: var(--bg-surface); border-color: var(--warning-border);"
            >
              <div class="flex items-start justify-between gap-2">
                <div>
                  <div class="flex items-center gap-1.5 font-semibold" style="color: var(--text-primary);">
                    <AlertTriangle size={14} style="color: var(--warning);" />
                    <span>{conflict.summary}</span>
                  </div>
                  <div class="mt-0.5 text-[11px]" style="color: var(--text-muted);">
                    {conflict.reason}
                  </div>
                </div>
                <span class="tabular-nums text-[10px]" style="color: var(--text-muted);">
                  {conflict.createdAt.slice(0, 10)}
                </span>
              </div>

              <div class="space-y-1 rounded-lg p-2 text-[11px]" style="background-color: var(--bg-elevated);">
                <div>
                  <span class="font-semibold" style="color: var(--accent);">
                    {d.settings.conflictLocal}:
                  </span>
                  <span style="color: var(--text-secondary);">
                    {parseSnapshotSummary(conflict.localSnapshotJson)}
                  </span>
                </div>
                <div>
                  <span class="font-semibold" style="color: var(--text-muted);">
                    {d.settings.conflictRemote}:
                  </span>
                  <span style="color: var(--text-secondary);">
                    {parseSnapshotSummary(conflict.remoteSnapshotJson)}
                  </span>
                </div>
              </div>

              <div class="flex justify-end gap-2">
                <button
                  type="button"
                  onclick={() => appStore.dismissConflict(conflict.id)}
                  class="gm3-pressable gm3-hover-surface rounded-full px-3 py-1 text-[12px]"
                  style="color: var(--text-secondary);"
                >
                  {d.common.dismiss}
                </button>
                <button
                  type="button"
                  onclick={() => appStore.restoreConflict(conflict.id)}
                  class="gm3-pressable inline-flex items-center gap-1 rounded-full px-3.5 py-1 text-[12px] font-semibold"
                  style="background-color: var(--accent); color: var(--on-accent);"
                >
                  <RotateCcw size={12} />
                  <span>{d.settings.restoreLocal}</span>
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- 8. Sync Issues -->
    <section class="space-y-3 border-t pt-4" style="border-color: var(--border-grid);">
      <h3 class="flex items-center gap-2 text-[14px] font-semibold" style="color: var(--text-primary);">
        <AlertTriangle size={16} style="color: var(--warning);" />
        <span>{d.settings.syncIssuesSection}</span>
      </h3>

      {#if appStore.syncIssues.length === 0}
        <p class="text-[12px]" style="color: var(--text-muted);">{d.settings.noSyncIssues}</p>
      {:else}
        <div class="space-y-2.5">
          {#each appStore.syncIssues as issue (`${issue.scope}:${issue.targetId}`)}
            <div
              class="space-y-2 rounded-xl border p-3"
              style="background-color: var(--bg-surface); border-color: var(--warning-border);"
            >
              <div class="flex items-start justify-between gap-2">
                <div>
                  <div class="flex items-center gap-1.5 font-semibold" style="color: var(--text-primary);">
                    <AlertTriangle size={14} style="color: var(--warning);" />
                    <span>{syncIssueTargetLabel(issue)}</span>
                  </div>
                  <div class="mt-0.5 text-[11px]" style="color: var(--text-muted);">
                    {issue.message}
                  </div>
                </div>
                <span class="tabular-nums text-[10px]" style="color: var(--text-muted);">
                  {issue.lastSeen.slice(0, 10)}
                </span>
              </div>

              <div class="text-[10px]" style="color: var(--text-muted);">
                {issue.firstSeen.slice(0, 10)} – {issue.lastSeen.slice(0, 10)}
              </div>

              <div class="flex justify-end gap-2">
                <button
                  type="button"
                  onclick={() => void appStore.clearSyncIssue(issue.scope, issue.targetId)}
                  class="gm3-pressable gm3-hover-surface rounded-full px-3 py-1 text-[12px]"
                  style="color: var(--text-secondary);"
                >
                  {d.settings.syncIssueClear}
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- 9. Backup & Restore -->
    <section class="space-y-3 border-t pt-4" style="border-color: var(--border-grid);">
      <h3 class="flex items-center gap-2 text-[14px] font-semibold" style="color: var(--text-primary);">
        <DatabaseBackup size={16} style="color: var(--accent);" />
        <span>{d.backup.section}</span>
      </h3>

      <p class="text-[11px]" style="color: var(--text-muted);">{d.backup.hint}</p>

      <label class="block space-y-1">
        <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
          {d.backup.pathLabel}
        </span>
        <input
          type="text"
          aria-label={d.backup.pathLabel}
          bind:value={backupPathDraft}
          placeholder={d.backup.pathPlaceholder}
          onkeydown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              e.currentTarget.blur();
            }
          }}
          class="h-9 w-full rounded-lg border px-2.5 text-[13px]"
          style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
        />
      </label>

      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          disabled={exportingBackup}
          onclick={() => void fillDefaultBackupPath()}
          class="gm3-pressable gm3-hover-surface rounded-full border px-3 py-1 text-[12px] font-medium disabled:opacity-45"
          style="border-color: var(--border-subtle); background-color: var(--bg-elevated); color: var(--text-secondary);"
        >
          {d.backup.defaultPath}
        </button>
        <button
          type="button"
          disabled={!backupPathValid(backupPathDraft) || exportingBackup}
          onclick={() => void runExportBackup()}
          class="gm3-pressable gm3-hover-surface inline-flex items-center gap-2 rounded-full border px-4 py-1.5 text-[12px] font-medium disabled:opacity-45"
          style="border-color: var(--border-subtle); background-color: var(--bg-surface); color: var(--text-primary);"
        >
          <Download size={14} />
          <span>{exportingBackup ? d.common.loading : d.backup.exportButton}</span>
        </button>
        <button
          type="button"
          disabled={!backupPathValid(backupPathDraft) || inspectingBackup}
          onclick={() => void runInspectBackup()}
          class="gm3-pressable gm3-hover-surface inline-flex items-center gap-2 rounded-full border px-3 py-1 text-[12px] font-medium disabled:opacity-45"
          style="border-color: var(--border-subtle); background-color: var(--bg-elevated); color: var(--text-secondary);"
        >
          <FileSearch size={14} />
          <span>{inspectingBackup ? d.common.loading : d.backup.inspectButton}</span>
        </button>
        <button
          type="button"
          disabled={!backupPathValid(backupPathDraft)}
          onclick={requestRestoreBackup}
          class="gm3-pressable inline-flex items-center gap-2 rounded-full border px-3 py-1 text-[12px] font-semibold disabled:opacity-45"
          style="border-color: var(--warning-border); background-color: var(--bg-elevated); color: var(--warning);"
        >
          <Upload size={14} />
          <span>{d.backup.restoreButton}</span>
        </button>
      </div>

      {#if backupErrorMsg}
        <div
          role="alert"
          class="rounded-xl border px-3 py-2 text-[12px]"
          style="background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);"
        >
          {backupErrorMsg}
        </div>
      {/if}

      <div class="flex flex-wrap items-center gap-2">
        {#if appStore.backupSummary}
          <span class="inline-flex items-center gap-1 text-[11px]" style="color: var(--success);">
            <CheckCircle size={13} />
            <span>{backupExportSummary(i18n.lang, appStore.backupSummary)}</span>
          </span>
        {/if}
        {#if appStore.backupInspect}
          <span class="inline-flex items-center gap-1 text-[11px]" style="color: var(--text-secondary);">
            <FileSearch size={13} />
            <span>{backupInspectSummary(i18n.lang, appStore.backupInspect)}</span>
          </span>
        {/if}
        {#if appStore.restoreSummary}
          <span class="inline-flex items-center gap-1 text-[11px]" style="color: var(--success);">
            <CheckCircle size={13} />
            <span>{backupRestoreSummary(i18n.lang, appStore.restoreSummary)}</span>
          </span>
        {/if}
      </div>
    </section>
  </div>
</aside>
