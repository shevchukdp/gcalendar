<script lang="ts">
  import { onMount } from 'svelte';
  import { Lock, Pencil, Trash2 } from 'lucide-svelte';
  import { i18n } from '../lib/i18n.svelte';
  import type { EventInstance } from '../lib/types';

  interface Props {
    event: EventInstance;
    x: number;
    y: number;
    onClose: () => void;
    onEdit: (ev: EventInstance) => void;
    onDelete: (ev: EventInstance) => void;
  }

  let { event, x, y, onClose, onEdit, onDelete }: Props = $props();

  const d = $derived(i18n.dict);

  const MENU_W = 176;
  const MENU_H = 88;
  const MARGIN = 8;

  const clampedPos = $derived.by(() => {
    const vw = typeof window !== 'undefined' ? window.innerWidth : 1200;
    const vh = typeof window !== 'undefined' ? window.innerHeight : 780;
    return {
      x: Math.round(Math.min(Math.max(MARGIN, x), Math.max(MARGIN, vw - MENU_W - MARGIN))),
      y: Math.round(Math.min(Math.max(MARGIN, y), Math.max(MARGIN, vh - MENU_H - MARGIN))),
    };
  });

  let menuEl: HTMLDivElement | undefined = $state();

  onMount(() => {
    const onPointerDown = (e: PointerEvent) => {
      if (menuEl && !menuEl.contains(e.target as Node)) {
        onClose();
      }
    };
    const onScrollOrResize = () => onClose();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };

    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('scroll', onScrollOrResize, true);
    window.addEventListener('resize', onScrollOrResize);
    window.addEventListener('keydown', onKeyDown);

    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('scroll', onScrollOrResize, true);
      window.removeEventListener('resize', onScrollOrResize);
      window.removeEventListener('keydown', onKeyDown);
    };
  });
</script>

<div
  bind:this={menuEl}
  data-event-context-menu
  role="menu"
  aria-label={event.summary || d.detail.title}
  class="gm3-context-menu fixed z-50 w-44 rounded-xl border p-1"
  style="
    left: {clampedPos.x}px;
    top: {clampedPos.y}px;
    background-color: var(--bg-elevated);
    border-color: var(--border-subtle);
    box-shadow: var(--shadow-lg);
  "
>
  <button
    type="button"
    role="menuitem"
    onclick={() => {
      const target = event;
      onClose();
      onEdit(target);
    }}
    class="gm3-hover-surface flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-[13px] font-medium"
    style="color: var(--text-primary);"
  >
    <Pencil size={14} style="color: var(--text-secondary);" />
    <span>{d.common.edit}</span>
  </button>

  <button
    type="button"
    role="menuitem"
    disabled={!event.canEditSchedule}
    onclick={() => {
      if (!event.canEditSchedule) return;
      const target = event;
      onClose();
      onDelete(target);
    }}
    class="gm3-hover-surface flex w-full items-center justify-between gap-2 rounded-lg px-3 py-2 text-left text-[13px] font-medium disabled:cursor-not-allowed disabled:opacity-45"
    style="color: var(--danger);"
  >
    <span class="flex items-center gap-2.5">
      <Trash2 size={14} />
      <span>{d.common.delete}</span>
    </span>
    {#if !event.canEditSchedule}
      <Lock size={12} style="color: var(--text-muted);" />
    {/if}
  </button>
</div>
