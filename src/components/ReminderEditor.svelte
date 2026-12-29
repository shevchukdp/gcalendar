<script lang="ts">
  import { Bell, Mail, Plus, X } from 'lucide-svelte';
  import { i18n } from '../lib/i18n.svelte';
  import Dropdown from './Dropdown.svelte';
  import {
    MAX_REMINDERS_PER_ENTITY,
    defaultNewReminderRule,
    minutesToBestUnit,
    unitToMinutes,
    validateReminderInput,
  } from '../lib/reminders';
  import type { ReminderMethod, ReminderRule, ReminderUnit } from '../lib/types';

  interface Props {
    rules: ReminderRule[];
    onChange: (next: ReminderRule[]) => void;
    disabled?: boolean;
    emptyHint?: string;
  }

  let { rules, onChange, disabled = false, emptyHint }: Props = $props();

  const d = $derived(i18n.dict);

  interface EditableRow {
    key: number;
    method: ReminderMethod;
    value: number;
    unit: ReminderUnit;
    error: string | null;
  }

  let rowSeq = 0;
  let rows = $state<EditableRow[]>([]);
  let lastSyncedJson = '';

  $effect(() => {
    const incomingJson = JSON.stringify(rules);
    if (incomingJson === lastSyncedJson) return;
    lastSyncedJson = incomingJson;
    rows = rules.map((r) => {
      const best = minutesToBestUnit(r.minutes);
      return {
        key: ++rowSeq,
        method: r.method,
        value: best.value,
        unit: best.unit,
        error: null,
      };
    });
  });

  function emitValidRows(nextRows: EditableRow[]) {
    const out: ReminderRule[] = [];
    const seen = new Set<string>();
    for (const row of nextRows) {
      const check = validateReminderInput(row.value, row.unit);
      if (!check.valid) continue;
      const k = `${row.method}:${check.minutes}`;
      if (seen.has(k)) continue;
      seen.add(k);
      out.push({ method: row.method, minutes: check.minutes });
    }
    lastSyncedJson = JSON.stringify(out);
    onChange(out);
  }

  function addRow() {
    if (disabled || rows.length >= MAX_REMINDERS_PER_ENTITY) return;
    const candidate = defaultNewReminderRule(rules);
    const best = minutesToBestUnit(candidate.minutes);
    const next = [
      ...rows,
      {
        key: ++rowSeq,
        method: candidate.method,
        value: best.value,
        unit: best.unit,
        error: null,
      },
    ];
    rows = next;
    emitValidRows(next);
  }

  function removeRow(key: number) {
    if (disabled) return;
    const next = rows.filter((r) => r.key !== key);
    rows = next;
    emitValidRows(next);
  }

  function updateRow(
    key: number,
    patch: Partial<{ method: ReminderMethod; value: number; unit: ReminderUnit }>,
  ) {
    if (disabled) return;
    const next = rows.map((r) => {
      if (r.key !== key) return r;
      const merged = { ...r, ...patch };
      const check = validateReminderInput(merged.value, merged.unit);
      let error: string | null = null;
      if (!check.valid) {
        error =
          check.errorCode === 'negative'
            ? d.reminders.errNegative
            : d.reminders.errMax4Weeks;
      }
      return { ...merged, error };
    });
    rows = next;
    emitValidRows(next);
  }

  const maxUnitValue = (unit: ReminderUnit): number => {
    return unit === 'weeks' ? 4 : unit === 'days' ? 28 : unit === 'hours' ? 672 : 40320;
  };
</script>

<div class="space-y-2">
  {#if rows.length === 0}
    <p class="text-[12px]" style="color: var(--text-muted);">
      {emptyHint ?? d.reminders.customEmptySilent}
    </p>
  {:else}
    <div class="space-y-2">
      {#each rows as row (row.key)}
        <div>
          <div class="flex flex-wrap items-center gap-2">
            <div class="flex items-center gap-1.5">
              <span style="color: var(--text-muted);">
                {#if row.method === 'email'}
                  <Mail size={14} />
                {:else}
                  <Bell size={14} />
                {/if}
              </span>
              <Dropdown
                size="sm"
                {disabled}
                ariaLabel="Reminder method"
                value={row.method}
                options={[
                  { value: 'popup', label: d.reminders.methodPopup },
                  { value: 'email', label: d.reminders.methodEmail },
                ]}
                onChange={(v) => updateRow(row.key, { method: v as ReminderMethod })}
              />
            </div>

            <input
              type="number"
              {disabled}
              min={0}
              max={maxUnitValue(row.unit)}
              value={row.value}
              oninput={(e) => {
                const n = Number(e.currentTarget.value);
                updateRow(row.key, { value: Number.isNaN(n) ? 0 : n });
              }}
              class="tabular-nums h-8 w-20 rounded-lg border px-2 text-[12px]"
              style="background-color: var(--bg-surface); border-color: {row.error
                ? 'var(--danger)'
                : 'var(--border-subtle)'}; color: var(--text-primary);"
            />

            <Dropdown
              size="sm"
              {disabled}
              ariaLabel="Reminder unit"
              value={row.unit}
              options={[
                { value: 'minutes', label: d.reminders.unitMinutes },
                { value: 'hours', label: d.reminders.unitHours },
                { value: 'days', label: d.reminders.unitDays },
                { value: 'weeks', label: d.reminders.unitWeeks },
              ]}
              onChange={(v) => {
                const nextUnit = v as ReminderUnit;
                const mins = unitToMinutes(row.value, nextUnit);
                updateRow(row.key, {
                  unit: nextUnit,
                  value: mins > 40320 && row.unit === 'minutes' ? 1 : row.value,
                });
              }}
            />

            {#if !disabled}
              <button
                type="button"
                onclick={() => removeRow(row.key)}
                title={d.reminders.removeReminder}
                aria-label={d.reminders.removeReminder}
                class="gm3-pressable gm3-hover-surface flex h-7 w-7 items-center justify-center rounded-full"
                style="color: var(--text-muted);"
              >
                <X size={14} />
              </button>
            {/if}
          </div>
          {#if row.error}
            <p class="mt-1 text-[11px]" style="color: var(--danger);">{row.error}</p>
          {/if}
        </div>
      {/each}
    </div>
  {/if}

  {#if !disabled}
    <div class="flex items-center justify-between pt-0.5">
      {#if rows.length < MAX_REMINDERS_PER_ENTITY}
        <button
          type="button"
          onclick={addRow}
          class="gm3-pressable gm3-hover-surface inline-flex items-center gap-1.5 rounded-full px-2.5 py-1 text-[12px] font-medium"
          style="color: var(--accent);"
        >
          <Plus size={14} />
          <span>{d.reminders.addReminder}</span>
        </button>
      {:else}
        <span class="text-[11px]" style="color: var(--text-muted);">
          {d.reminders.maxReached}
        </span>
      {/if}
    </div>
  {/if}
</div>
