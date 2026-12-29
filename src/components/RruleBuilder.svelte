<script lang="ts">
  import { Repeat } from 'lucide-svelte';
  import { fmt, i18n } from '../lib/i18n.svelte';
  import Dropdown from './Dropdown.svelte';
  import {
    WEEKDAY_CODES,
    buildRrule,
    createDefaultRruleConfig,
    formatRruleDescription,
    formatYmdForInput,
    getNthOfMonthForDate,
    getRrulePresets,
    jsDayToWeekdayCode,
    parseRrule,
    weekdayCodeToJsDay,
    type RruleConfig,
    type RruleFreq,
    type WeekdayCode,
  } from '../lib/rrule';

  interface Props {
    value: string | null;
    anchorDate: Date;
    disabled?: boolean;
    onChange: (next: string | null) => void;
  }

  let { value, anchorDate, disabled = false, onChange }: Props = $props();

  const d = $derived(i18n.dict);
  const presets = $derived(getRrulePresets(anchorDate, i18n.lang));

  let customExpanded = $state(false);
  let config = $state<RruleConfig>(createDefaultRruleConfig(new Date()));

  const selectedPreset = $derived.by(() => {
    if (!value) return 'none';
    const match = presets.find((p) => p.rrule === value);
    return match && !customExpanded ? match.id : 'custom';
  });

  $effect(() => {
    if (value) {
      const parsed = parseRrule(value, anchorDate);
      if (parsed) {
        config = parsed;
      }
    } else {
      config = createDefaultRruleConfig(anchorDate);
    }
  });

  function handlePresetSelect(id: string) {
    if (disabled) return;
    if (id === 'custom') {
      customExpanded = true;
      if (!value) {
        const fresh = createDefaultRruleConfig(anchorDate);
        config = fresh;
        onChange(buildRrule(fresh));
      }
      return;
    }
    customExpanded = false;
    const found = presets.find((p) => p.id === id);
    onChange(found?.rrule ?? null);
  }

  function updateConfig(patch: Partial<RruleConfig>) {
    const next: RruleConfig = { ...config, ...patch };
    if (next.freq === 'WEEKLY' && next.byDay.length === 0) {
      next.byDay = [jsDayToWeekdayCode(anchorDate.getDay())];
    }
    if (next.endMode === 'until' && !next.until) {
      const inThreeMonths = new Date(
        anchorDate.getFullYear(),
        anchorDate.getMonth() + 3,
        anchorDate.getDate(),
      );
      next.until = formatYmdForInput(inThreeMonths);
    }
    config = next;
    onChange(buildRrule(next));
  }

  function toggleWeekday(code: WeekdayCode) {
    const exists = config.byDay.includes(code);
    const next = exists
      ? config.byDay.filter((c) => c !== code)
      : [...config.byDay, code];
    if (next.length === 0) return; // keep at least 1 day selected
    updateConfig({ byDay: next });
  }

  const nthInfo = $derived(getNthOfMonthForDate(anchorDate));
  const nthOrdinalLabel = $derived(
    nthInfo.pos === -1 ? d.rrule.ordinals[5] : (d.rrule.ordinals[nthInfo.pos] ?? `${nthInfo.pos}`),
  );
  const nthDayLabel = $derived(d.weekdays.long[weekdayCodeToJsDay(nthInfo.day)]);
</script>

<div class="space-y-2.5">
  <div class="flex items-center gap-2">
    <Repeat size={15} class="shrink-0" style="color: var(--text-muted);" />
    <div class="min-w-0 flex-1">
      <Dropdown
        {disabled}
        fullWidth={true}
        ariaLabel={d.rrule.label}
        value={selectedPreset}
        options={[
          ...presets.map((p) => ({ value: p.id, label: p.label })),
          { value: 'custom', label: d.rrule.custom },
        ]}
        onChange={handlePresetSelect}
      />
    </div>
  </div>

  {#if value}
    <div class="pl-6 text-[12px]" style="color: var(--text-secondary);">
      {formatRruleDescription(value, i18n.lang, anchorDate)}
    </div>
  {/if}

  {#if (customExpanded || selectedPreset === 'custom') && !disabled}
    <div
      class="ml-6 space-y-3 rounded-xl border p-3"
      style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
    >
      <!-- Repeat Every N + Freq -->
      <div class="flex flex-wrap items-center gap-2">
        <span class="text-[12px] font-medium" style="color: var(--text-secondary);">
          {d.rrule.repeatEvery}
        </span>
        <input
          type="number"
          min={1}
          max={99}
          value={config.interval}
          oninput={(e) => {
            const v = parseInt(e.currentTarget.value, 10);
            updateConfig({ interval: Number.isFinite(v) && v >= 1 ? v : 1 });
          }}
          class="tabular-nums h-8 w-16 rounded-lg border px-2 text-[12px]"
          style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
        />
        <Dropdown
          size="sm"
          triggerClass="bg-[var(--bg-elevated)]"
          ariaLabel={d.rrule.repeatEvery}
          value={config.freq}
          options={[
            { value: 'DAILY', label: d.rrule.unitDay },
            { value: 'WEEKLY', label: d.rrule.unitWeek },
            { value: 'MONTHLY', label: d.rrule.unitMonth },
            { value: 'YEARLY', label: d.rrule.unitYear },
          ]}
          onChange={(v) => updateConfig({ freq: v as RruleFreq })}
        />
      </div>

      <!-- Weekly Day Toggles -->
      {#if config.freq === 'WEEKLY'}
        <div>
          <div class="mb-1.5 text-[12px] font-medium" style="color: var(--text-secondary);">
            {d.rrule.repeatOn}
          </div>
          <div class="flex flex-wrap gap-1.5">
            {#each WEEKDAY_CODES as code (code)}
              {@const jsDay = weekdayCodeToJsDay(code)}
              {@const active = config.byDay.includes(code)}
              <button
                type="button"
                onclick={() => toggleWeekday(code)}
                class="gm3-pressable flex h-8 w-8 items-center justify-center rounded-full border text-[11px] font-semibold"
                style={active
                  ? 'background-color: var(--accent); border-color: var(--accent); color: var(--on-accent);'
                  : 'background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);'}
              >
                {d.weekdays.narrow[jsDay]}
              </button>
            {/each}
          </div>
        </div>
      {/if}

      <!-- Monthly Mode -->
      {#if config.freq === 'MONTHLY'}
        <div class="space-y-1.5 text-[12px]">
          <label class="flex items-center gap-2">
            <input
              type="radio"
              name="monthly-mode"
              checked={config.monthlyMode === 'dayOfMonth'}
              onchange={() =>
                updateConfig({
                  monthlyMode: 'dayOfMonth',
                  byMonthDay: anchorDate.getDate(),
                })}
            />
            <span>{fmt(d.rrule.monthlyByDayOfMonth, { day: anchorDate.getDate() })}</span>
          </label>
          <label class="flex items-center gap-2">
            <input
              type="radio"
              name="monthly-mode"
              checked={config.monthlyMode === 'nthWeekday'}
              onchange={() =>
                updateConfig({
                  monthlyMode: 'nthWeekday',
                  nthWeekday: nthInfo,
                })}
            />
            <span>
              {fmt(d.rrule.monthlyByNthWeekday, { nth: nthOrdinalLabel, day: nthDayLabel })}
            </span>
          </label>
        </div>
      {/if}

      <!-- End Condition -->
      <div class="space-y-2 border-t pt-2.5 text-[12px]" style="border-color: var(--border-grid);">
        <div class="font-medium" style="color: var(--text-secondary);">{d.rrule.ends}</div>

        <label class="flex items-center gap-2">
          <input
            type="radio"
            name="rrule-end"
            checked={config.endMode === 'never'}
            onchange={() => updateConfig({ endMode: 'never' })}
          />
          <span>{d.rrule.never}</span>
        </label>

        <div class="flex items-center gap-2">
          <label class="flex items-center gap-2">
            <input
              type="radio"
              name="rrule-end"
              checked={config.endMode === 'until'}
              onchange={() => updateConfig({ endMode: 'until' })}
            />
            <span>{d.rrule.onDate}</span>
          </label>
          {#if config.endMode === 'until'}
            <input
              type="date"
              value={config.until ?? ''}
              onchange={(e) => updateConfig({ until: e.currentTarget.value })}
              class="tabular-nums h-7 rounded-lg border px-2 text-[12px]"
              style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
            />
          {/if}
        </div>

        <div class="flex items-center gap-2">
          <label class="flex items-center gap-2">
            <input
              type="radio"
              name="rrule-end"
              checked={config.endMode === 'count'}
              onchange={() => updateConfig({ endMode: 'count', count: config.count || 10 })}
            />
            <span>{d.rrule.afterCount}</span>
          </label>
          {#if config.endMode === 'count'}
            <input
              type="number"
              min={1}
              max={999}
              value={config.count ?? 10}
              oninput={(e) => {
                const c = parseInt(e.currentTarget.value, 10);
                updateConfig({ count: Number.isFinite(c) && c >= 1 ? c : 1 });
              }}
              class="tabular-nums h-7 w-16 rounded-lg border px-2 text-[12px]"
              style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
            />
            <span>{d.rrule.occurrences}</span>
          {/if}
        </div>
      </div>
    </div>
  {/if}
</div>
