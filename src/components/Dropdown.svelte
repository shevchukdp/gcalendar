<script module lang="ts">
  export interface DropdownOption {
    value: string;
    label: string;
    dotColor?: string;
    hint?: string;
    disabled?: boolean;
  }
</script>

<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { Check, ChevronDown } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';

  interface Props {
    value: string;
    options: DropdownOption[];
    onChange: (value: string) => void;
    ariaLabel?: string;
    disabled?: boolean;
    size?: 'sm' | 'md';
    align?: 'left' | 'right';
    fullWidth?: boolean;
    triggerClass?: string;
    menuWidth?: string;
    placeholder?: string;
    leadingDotColor?: string;
    pillTrigger?: boolean;
  }

  let {
    value,
    options,
    onChange,
    ariaLabel,
    disabled = false,
    size = 'md',
    align = 'left',
    fullWidth = false,
    triggerClass = '',
    menuWidth,
    placeholder = '',
    leadingDotColor,
    pillTrigger = false,
  }: Props = $props();

  const uid = `ag-dd-${Math.random().toString(36).slice(2, 9)}`;

  let open = $state(false);
  let closing = $state(false);
  let highlightedIndex = $state(-1);
  let triggerEl: HTMLButtonElement | undefined = $state();
  let menuEl: HTMLDivElement | undefined = $state();

  let posLeft = $state(0);
  let posTop = $state(0);
  let posMinWidth = $state(140);
  let posMaxHeight = $state(280);
  let transformOrigin = $state('top left');
  let ddOffsetY = $state('-4px');

  let closeTimer: ReturnType<typeof setTimeout> | null = null;

  const selectedOption = $derived(options.find((opt) => opt.value === value) ?? null);
  const effectiveDotColor = $derived(leadingDotColor ?? selectedOption?.dotColor ?? null);
  const displayLabel = $derived(selectedOption?.label ?? placeholder);

  function clearCloseTimer() {
    if (closeTimer !== null) {
      clearTimeout(closeTimer);
      closeTimer = null;
    }
  }

  onDestroy(() => {
    clearCloseTimer();
  });

  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  function findFirstEnabledIndex(): number {
    return options.findIndex((o) => !o.disabled);
  }

  function findLastEnabledIndex(): number {
    for (let i = options.length - 1; i >= 0; i--) {
      if (!options[i]?.disabled) return i;
    }
    return -1;
  }

  function findInitialHighlight(mode: 'active' | 'first' | 'last'): number {
    if (mode === 'first') return findFirstEnabledIndex();
    if (mode === 'last') return findLastEnabledIndex();
    const activeIdx = options.findIndex((o) => o.value === value && !o.disabled);
    return activeIdx >= 0 ? activeIdx : findFirstEnabledIndex();
  }

  function computePreOpenGeometry(rect: DOMRect) {
    const vpW = window.innerWidth;
    const vpH = window.innerHeight;
    const margin = 8;
    const gap = 4;
    const estH = Math.min(280, Math.max(48, options.length * 32 + 10));
    const spaceBelow = vpH - rect.bottom - margin - gap;
    const spaceAbove = rect.top - margin - gap;
    const openUp = estH > spaceBelow && spaceAbove > spaceBelow;
    const availH = Math.max(110, openUp ? spaceAbove : spaceBelow);
    posMaxHeight = Math.min(280, availH);
    posMinWidth = fullWidth
      ? Math.max(120, Math.round(rect.width))
      : Math.max(136, Math.round(rect.width));
    const estW = Math.min(posMinWidth, vpW - margin * 2);
    const rawLeft = align === 'right' ? rect.right - estW : rect.left;
    posLeft = Math.max(margin, Math.min(rawLeft, vpW - margin - estW));
    const clampedH = Math.min(estH, posMaxHeight);
    const rawTop = openUp ? rect.top - gap - clampedH : rect.bottom + gap;
    posTop = Math.max(margin, Math.min(rawTop, vpH - margin - clampedH));
    transformOrigin = `${openUp ? 'bottom' : 'top'} ${align === 'right' ? 'right' : 'left'}`;
    ddOffsetY = openUp ? '4px' : '-4px';
  }

  function positionMenu() {
    if (!open || !triggerEl || !menuEl) return;
    const rect = triggerEl.getBoundingClientRect();
    const vpW = window.innerWidth;
    const vpH = window.innerHeight;
    const margin = 8;
    const gap = 4;

    posMinWidth = fullWidth
      ? Math.max(120, Math.round(rect.width))
      : Math.max(136, Math.round(rect.width));

    const mW = menuEl.offsetWidth || posMinWidth;
    const mH = menuEl.scrollHeight || menuEl.offsetHeight || 160;
    const spaceBelow = vpH - rect.bottom - margin - gap;
    const spaceAbove = rect.top - margin - gap;
    const openUp = mH > spaceBelow && spaceAbove > spaceBelow;
    const availH = Math.max(110, openUp ? spaceAbove : spaceBelow);
    posMaxHeight = Math.min(280, availH);

    const renderedH = Math.min(mH, posMaxHeight);
    const rawTop = openUp ? rect.top - gap - renderedH : rect.bottom + gap;
    posTop = Math.max(margin, Math.min(rawTop, vpH - margin - renderedH));

    const effectiveW = Math.min(mW, vpW - margin * 2);
    const rawLeft = align === 'right' ? rect.right - effectiveW : rect.left;
    posLeft = Math.max(margin, Math.min(rawLeft, vpW - margin - effectiveW));

    transformOrigin = `${openUp ? 'bottom' : 'top'} ${align === 'right' ? 'right' : 'left'}`;
    ddOffsetY = openUp ? '4px' : '-4px';
  }

  async function openMenu(highlightMode: 'active' | 'first' | 'last' = 'active') {
    if (disabled || !triggerEl) return;
    clearCloseTimer();
    closing = false;
    highlightedIndex = findInitialHighlight(highlightMode);
    computePreOpenGeometry(triggerEl.getBoundingClientRect());
    open = true;
    await tick();
    positionMenu();
    const activeEl = menuEl?.querySelector<HTMLElement>('[data-highlighted="true"]');
    activeEl?.scrollIntoView({ block: 'nearest' });
  }

  function closeMenu(restoreFocus = false) {
    if (!open || closing) return;
    clearCloseTimer();
    if (appStore.settings.animationMode === 'off') {
      open = false;
      closing = false;
      if (restoreFocus) triggerEl?.focus();
      return;
    }
    closing = true;
    if (restoreFocus) triggerEl?.focus();
    closeTimer = setTimeout(() => {
      closeTimer = null;
      open = false;
      closing = false;
    }, 110);
  }

  export function close() {
    closeMenu(false);
  }

  function selectOption(nextValue: string, restoreFocus: boolean) {
    const opt = options.find((o) => o.value === nextValue);
    if (!opt || opt.disabled) return;
    closeMenu(restoreFocus);
    if (nextValue !== value) {
      onChange(nextValue);
    }
  }

  function moveHighlight(delta: number) {
    if (options.length === 0) return;
    const len = options.length;
    let idx = highlightedIndex < 0 ? (delta > 0 ? -1 : 0) : highlightedIndex;
    for (let step = 0; step < len; step++) {
      idx = (idx + delta + len) % len;
      if (!options[idx]?.disabled) {
        highlightedIndex = idx;
        void tick().then(() => {
          menuEl?.querySelector<HTMLElement>('[data-highlighted="true"]')?.scrollIntoView({
            block: 'nearest',
          });
        });
        return;
      }
    }
  }

  function highlightEdge(edge: 'first' | 'last') {
    const idx = edge === 'first' ? findFirstEnabledIndex() : findLastEnabledIndex();
    if (idx < 0) return;
    highlightedIndex = idx;
    void tick().then(() => {
      menuEl?.querySelector<HTMLElement>('[data-highlighted="true"]')?.scrollIntoView({
        block: 'nearest',
      });
    });
  }

  function handleTriggerClick() {
    if (open && !closing) {
      closeMenu(false);
    } else {
      void openMenu('active');
    }
  }

  function handleTriggerKeyDown(e: KeyboardEvent) {
    if (disabled) return;
    if (!open || closing) {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        void openMenu('first');
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        void openMenu('last');
      }
    }
  }

  $effect(() => {
    if (disabled && open && !closing) {
      closeMenu(false);
    }
  });

  $effect(() => {
    if (!open || closing) return;

    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (!target) return;
      if (triggerEl?.contains(target) || menuEl?.contains(target)) return;
      closeMenu(false);
    };

    const onScroll = (e: Event) => {
      const target = e.target as Node | null;
      if (menuEl && target && (menuEl === target || menuEl.contains(target))) return;
      closeMenu(false);
    };

    const onResize = () => {
      closeMenu(false);
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        closeMenu(true);
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        e.stopPropagation();
        moveHighlight(1);
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        e.stopPropagation();
        moveHighlight(-1);
      } else if (e.key === 'Home') {
        e.preventDefault();
        e.stopPropagation();
        highlightEdge('first');
      } else if (e.key === 'End') {
        e.preventDefault();
        e.stopPropagation();
        highlightEdge('last');
      } else if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        e.stopPropagation();
        const highlighted = options[highlightedIndex];
        if (highlighted && !highlighted.disabled) {
          selectOption(highlighted.value, true);
        } else {
          closeMenu(true);
        }
      } else if (e.key === 'Tab') {
        closeMenu(false);
      }
    };

    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('resize', onResize);
    window.addEventListener('keydown', onKeyDown, true);

    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('resize', onResize);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  });
</script>

<button
  bind:this={triggerEl}
  type="button"
  role="combobox"
  {disabled}
  aria-haspopup="listbox"
  aria-expanded={open && !closing}
  aria-controls={open ? `${uid}-listbox` : undefined}
  aria-activedescendant={open && !closing && highlightedIndex >= 0
    ? `${uid}-opt-${highlightedIndex}`
    : undefined}
  aria-label={ariaLabel}
  onclick={handleTriggerClick}
  onkeydown={handleTriggerKeyDown}
  class="gm3-pressable gm3-hover-surface inline-flex items-center justify-between gap-2 border text-left font-medium disabled:cursor-not-allowed disabled:opacity-55 {pillTrigger
    ? size === 'sm'
      ? `h-8 rounded-full ${triggerClass.includes('px-') ? '' : 'px-3'} text-[12px]`
      : `h-9 rounded-full ${triggerClass.includes('px-') ? '' : 'px-3.5'} text-[13px]`
    : size === 'sm'
      ? `h-8 rounded-lg ${triggerClass.includes('px-') ? '' : 'px-2.5'} text-[12px]`
      : `h-9 rounded-lg ${triggerClass.includes('px-') ? '' : 'px-2.5'} text-[13px]`} {fullWidth ? 'w-full' : ''} {triggerClass.includes('bg-')
    ? ''
    : pillTrigger
      ? 'bg-[var(--bg-elevated)]'
      : 'bg-[var(--bg-surface)]'} {triggerClass}"
  style="border-color: {open && !closing
    ? 'var(--accent)'
    : 'var(--border-subtle)'}; color: var(--text-primary);"
>
  <span class="flex min-w-0 items-center gap-2">
    {#if effectiveDotColor}
      <span
        class="h-2.5 w-2.5 shrink-0 rounded-full"
        style="background-color: {effectiveDotColor};"
      ></span>
    {/if}
    <span class="truncate">{displayLabel}</span>
  </span>
  <ChevronDown
    size={14}
    class="shrink-0"
    style="color: var(--text-muted); transform: rotate({open && !closing
      ? 180
      : 0}deg); transition: transform var(--dur-press) var(--ease-out);"
  />
</button>

{#if open}
  <div
    id="{uid}-listbox"
    bind:this={menuEl}
    use:portal
    data-ag-dropdown="true"
    data-closing={closing ? 'true' : undefined}
    role="listbox"
    aria-label={ariaLabel}
    class="ag-dropdown-panel fixed z-[100] overflow-y-auto rounded-xl border p-1 select-none"
    style="left: {posLeft}px; top: {posTop}px; max-height: {posMaxHeight}px; min-width: {posMinWidth}px; width: {menuWidth
      ? menuWidth
      : fullWidth
        ? `${posMinWidth}px`
        : 'max-content'}; max-width: calc(100vw - 16px); --transform-origin: {transformOrigin}; --dd-offset-y: {ddOffsetY}; background-color: var(--bg-dropdown); border-color: var(--border-dropdown); box-shadow: var(--shadow-lg); color: var(--text-primary);"
  >
    {#each options as opt, idx (opt.value)}
      {@const active = opt.value === value}
      {@const highlighted = idx === highlightedIndex}
      <button
        id="{uid}-opt-{idx}"
        type="button"
        role="option"
        aria-selected={active}
        disabled={opt.disabled}
        data-highlighted={highlighted ? 'true' : undefined}
        onmouseenter={() => {
          if (!opt.disabled) highlightedIndex = idx;
        }}
        onclick={() => {
          if (!opt.disabled) selectOption(opt.value, false);
        }}
        class="ag-dropdown-item flex w-full items-center justify-between gap-2.5 px-2.5 py-1.5 text-left text-[13px] disabled:cursor-not-allowed disabled:opacity-45"
        style={active ? 'font-weight: 600;' : 'font-weight: 400;'}
      >
        <span class="flex min-w-0 items-center gap-2">
          {#if opt.dotColor}
            <span
              class="h-2.5 w-2.5 shrink-0 rounded-full"
              style="background-color: {opt.dotColor};"
            ></span>
          {/if}
          <span class="truncate">{opt.label}</span>
        </span>

        <span class="flex shrink-0 items-center gap-2">
          {#if opt.hint}
            <kbd class="text-[11px] font-normal" style="color: var(--text-muted);">{opt.hint}</kbd>
          {/if}
          <span class="flex h-4 w-4 items-center justify-center" style="color: var(--accent);">
            {#if active}
              <Check size={14} />
            {/if}
          </span>
        </span>
      </button>
    {/each}
  </div>
{/if}
