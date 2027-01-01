<script lang="ts">
  import { onDestroy } from 'svelte';
  import { Calendar, ChevronDown, ListTodo, Pencil, Plus, Trash2, X } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { fmt, i18n, toLocalYmd } from '../lib/i18n.svelte';
  import Dropdown from './Dropdown.svelte';
  import type { TaskRecord } from '../lib/types';

  interface Props {
    onClose: () => void;
  }

  let { onClose }: Props = $props();

  const d = $derived(i18n.dict);

  let newTitle = $state('');
  let newDueDate = $state('');
  let showCompleted = $state(false);
  let editingTaskId = $state<string | null>(null);
  let editTitle = $state('');
  let editNotes = $state('');
  let editDueDate = $state('');
  let completingIds = $state<Set<string>>(new Set());
  const completeTimers = new Map<string, ReturnType<typeof setTimeout>>();

  onDestroy(() => {
    for (const timer of completeTimers.values()) {
      clearTimeout(timer);
    }
    completeTimers.clear();
  });

  const openTasks = $derived(
    appStore.tasks.filter((t) => t.status === 'needsAction' || completingIds.has(t.id)),
  );
  const completedTasks = $derived(
    appStore.tasks.filter((t) => t.status === 'completed' && !completingIds.has(t.id)),
  );
  const completedLoaded = $derived(appStore.completedTasksLoaded);

  function toggleShowCompleted() {
    showCompleted = !showCompleted;
    if (showCompleted) {
      // Completed tasks are fetched lazily, only when the accordion is opened.
      void appStore.refreshCompletedTasks();
    }
  }

  // Prune orphan inline-edit state and completing timers once a task disappears.
  $effect(() => {
    const ids = new Set(appStore.tasks.map((t) => t.id));
    if (editingTaskId !== null && !ids.has(editingTaskId)) {
      editingTaskId = null;
      editTitle = '';
      editNotes = '';
      editDueDate = '';
    }
    let changed = false;
    const next = new Set(completingIds);
    for (const id of completingIds) {
      if (!ids.has(id)) {
        const timer = completeTimers.get(id);
        if (timer) {
          clearTimeout(timer);
          completeTimers.delete(id);
        }
        next.delete(id);
        changed = true;
      }
    }
    if (changed) completingIds = next;
  });

  function handleCompleteClick(task: TaskRecord) {
    if (completingIds.has(task.id)) {
      const existingTimer = completeTimers.get(task.id);
      if (existingTimer) {
        clearTimeout(existingTimer);
        completeTimers.delete(task.id);
      }
      const next = new Set(completingIds);
      next.delete(task.id);
      completingIds = next;
      void appStore.toggleTask(task.id, false);
      return;
    }

    const durMs = appStore.settings.animationMode === 'off' ? 0 : 180;
    if (durMs > 0) {
      const next = new Set(completingIds);
      next.add(task.id);
      completingIds = next;
      const timer = setTimeout(() => {
        completeTimers.delete(task.id);
        const after = new Set(completingIds);
        after.delete(task.id);
        completingIds = after;
      }, durMs);
      completeTimers.set(task.id, timer);
    }
    void appStore.toggleTask(task.id, true);
  }

  const todayYmd = $derived(toLocalYmd(new Date(appStore.nowMs)));

  async function handleListChange(listId: string) {
    appStore.activeTaskListId = listId;
    await appStore.refreshTasks();
  }

  async function handleAddTask(e: SubmitEvent) {
    e.preventDefault();
    const title = newTitle.trim();
    if (!title || !appStore.activeTaskListId) return;
    newTitle = '';
    const due = newDueDate || null;
    newDueDate = '';
    await appStore.createTask({
      taskListId: appStore.activeTaskListId,
      title,
      dueDate: due,
    });
  }

  function startEdit(task: TaskRecord) {
    editingTaskId = task.id;
    editTitle = task.title;
    editNotes = task.notes;
    editDueDate = task.dueDate?.slice(0, 10) ?? '';
  }

  async function saveEdit(task: TaskRecord) {
    const title = editTitle.trim();
    const notes = editNotes;
    const dueDate = editDueDate || null;
    const clearDueDate = !editDueDate && Boolean(task.dueDate);
    editingTaskId = null;
    editTitle = '';
    editNotes = '';
    editDueDate = '';
    if (!title) return;
    await appStore.updateTask({
      taskId: task.id,
      title,
      notes,
      dueDate,
      clearDueDate,
    });
  }
</script>

<aside
  aria-label={d.tasks.title}
  class="flex h-full w-full flex-col border-l"
  style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
>
  <!-- Header -->
  <div
    class="flex items-center justify-between border-b px-4 py-3"
    style="border-color: var(--border-grid);"
  >
    <div class="flex items-center gap-2">
      <ListTodo size={17} style="color: var(--accent);" />
      <h2 class="text-[14px] font-semibold" style="color: var(--text-primary);">
        {d.tasks.title}
      </h2>
    </div>
    <button
      type="button"
      onclick={onClose}
      aria-label={d.common.close}
      class="gm3-pressable gm3-hover-surface flex h-7 w-7 items-center justify-center rounded-full"
      style="color: var(--text-secondary);"
    >
      <X size={16} />
    </button>
  </div>

  <!-- List Selector + Inline Add -->
  <div class="space-y-2.5 border-b px-3.5 py-3" style="border-color: var(--border-grid);">
    {#if appStore.taskLists.length > 0}
      <Dropdown
        size="sm"
        fullWidth={true}
        triggerClass="bg-[var(--bg-elevated)]"
        ariaLabel={d.tasks.listSelector}
        value={appStore.activeTaskListId ?? ''}
        options={appStore.taskLists.map((tl) => ({ value: tl.id, label: tl.title }))}
        onChange={(v) => void handleListChange(v)}
      />
    {/if}

    <form onsubmit={handleAddTask} class="space-y-1.5">
      <div class="flex items-center gap-1.5">
        <input
          type="text"
          bind:value={newTitle}
          placeholder={d.tasks.addPlaceholder}
          class="h-8 min-w-0 flex-1 rounded-lg border px-2.5 text-[12px]"
          style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
        />
        <button
          type="submit"
          aria-label={d.common.add}
          class="gm3-pressable flex h-8 w-8 shrink-0 items-center justify-center rounded-lg"
          style="background-color: var(--accent); color: var(--on-accent);"
        >
          <Plus size={15} />
        </button>
      </div>
      <div class="flex items-center gap-1.5">
        <Calendar size={12} style="color: var(--text-muted);" />
        <input
          type="date"
          aria-label={d.tasks.dueDate}
          bind:value={newDueDate}
          class="tabular-nums h-7 min-w-0 flex-1 rounded-md border px-2 text-[11px]"
          style="background-color: var(--bg-elevated); border-color: var(--border-grid); color: var(--text-secondary);"
        />
      </div>
    </form>
  </div>

  <!-- Tasks List -->
  <div class="flex-1 overflow-y-auto px-2.5 py-2">
    {#if openTasks.length === 0 && completedLoaded && completedTasks.length === 0}
      <p class="px-2 py-6 text-center text-[12px]" style="color: var(--text-muted);">
        {d.tasks.empty}
      </p>
    {:else}
      <div class="space-y-1">
        {#each openTasks as task (task.id)}
          {@const isOverdue = task.dueDate && task.dueDate.slice(0, 10) < todayYmd}
          {@const isToday = task.dueDate && task.dueDate.slice(0, 10) === todayYmd}

          {#if editingTaskId === task.id}
            <div
              class="space-y-1.5 rounded-xl border p-2.5"
              style="background-color: var(--bg-elevated); border-color: var(--accent);"
            >
              <input
                type="text"
                bind:value={editTitle}
                aria-label={d.tasks.editHint}
                class="h-7 w-full rounded border px-2 text-[12px] font-medium"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
              />
              <textarea
                rows={2}
                bind:value={editNotes}
                aria-label={d.tasks.editNotesPh}
                placeholder={d.tasks.editNotesPh}
                class="w-full rounded border p-1.5 text-[11px]"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-secondary);"
              ></textarea>
              <div class="flex items-center justify-between gap-1.5">
                <input
                  type="date"
                  bind:value={editDueDate}
                  aria-label={d.tasks.editDuePh}
                  placeholder={d.tasks.editDuePh}
                  class="tabular-nums h-7 rounded border px-1.5 text-[11px]"
                  style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-secondary);"
                />
                <div class="flex gap-1">
                  <button
                    type="button"
                    onclick={() => {
                      editingTaskId = null;
                      editTitle = '';
                      editNotes = '';
                      editDueDate = '';
                    }}
                    aria-label={d.tasks.editCancel}
                    class="gm3-pressable rounded px-2 py-1 text-[11px]"
                    style="color: var(--text-muted);"
                  >
                    {d.tasks.editCancel}
                  </button>
                  <button
                    type="button"
                    onclick={() => saveEdit(task)}
                    aria-label={d.tasks.editSave}
                    class="gm3-pressable rounded px-2.5 py-1 text-[11px] font-semibold"
                    style="background-color: var(--accent); color: var(--on-accent);"
                  >
                    {d.tasks.editSave}
                  </button>
                </div>
              </div>
            </div>
          {:else}
            {@const isChecking = completingIds.has(task.id)}
            <div
              class="gm3-hover-surface group flex items-start gap-2 rounded-xl px-2 py-2"
            >
              <button
                type="button"
                role="checkbox"
                aria-checked={isChecking}
                aria-label={task.title}
                onclick={() => handleCompleteClick(task)}
                class="gm3-pressable mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-full border"
                style={isChecking
                  ? 'background-color: var(--accent); border-color: var(--accent); color: var(--on-accent);'
                  : 'border-color: var(--text-muted);'}
              >
                <svg viewBox="0 0 16 16" class="h-3 w-3" fill="none">
                  <path
                    d="M3.5 8.5L6.5 11.5L12.5 4.5"
                    stroke="currentColor"
                    stroke-width="2"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                    class="task-check-path"
                    data-checked={isChecking ? 'true' : 'false'}
                  />
                </svg>
              </button>

              <button
                type="button"
                onclick={() => startEdit(task)}
                class="min-w-0 flex-1 text-left"
              >
                <div
                  class="text-[13px] leading-snug {isChecking ? 'line-through opacity-60' : ''}"
                  style="color: var(--text-primary);"
                >
                  {task.title}
                </div>
                {#if task.notes}
                  <div class="mt-0.5 truncate text-[11px]" style="color: var(--text-muted);">
                    {task.notes}
                  </div>
                {/if}
                {#if task.dueDate}
                  <span
                    class="tabular-nums mt-1 inline-block rounded-full border px-2 py-0.2 text-[10px] font-medium"
                    style={isOverdue
                      ? 'background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);'
                      : isToday
                        ? 'background-color: var(--accent-container); border-color: transparent; color: var(--on-accent-container);'
                        : 'background-color: var(--bg-elevated); border-color: var(--border-grid); color: var(--text-secondary);'}
                  >
                    {isToday ? d.tasks.dueToday : task.dueDate.slice(0, 10)}
                  </span>
                {/if}
              </button>

              <button
                type="button"
                onclick={() => startEdit(task)}
                aria-label={d.tasks.editHint}
                class="gm3-pressable gm3-hover-surface flex h-6 w-6 shrink-0 items-center justify-center rounded-full opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100"
                style="color: var(--text-muted);"
              >
                <Pencil size={13} />
              </button>

              <button
                type="button"
                onclick={() => appStore.deleteTask(task.id)}
                aria-label={d.common.delete}
                class="gm3-pressable gm3-hover-surface flex h-6 w-6 shrink-0 items-center justify-center rounded-full opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100"
                style="color: var(--text-muted);"
              >
                <Trash2 size={13} />
              </button>
            </div>
          {/if}
        {/each}
      </div>

      <!-- Completed Accordion -->
      {#if !completedLoaded || completedTasks.length > 0}
        <div class="mt-3 border-t pt-2" style="border-color: var(--border-grid);">
          <button
            type="button"
            aria-expanded={showCompleted}
            onclick={toggleShowCompleted}
            class="gm3-pressable gm3-hover-surface flex w-full items-center justify-between rounded-lg px-2 py-1.5 text-[12px] font-medium"
            style="color: var(--text-secondary);"
          >
            <span>
              {showCompleted
                ? d.tasks.hideCompleted
                : fmt(d.tasks.showCompleted, { n: completedTasks.length })}
            </span>
            <ChevronDown
              size={14}
              style="color: var(--text-muted); transform: rotate({showCompleted
                ? 180
                : 0}deg); transition: transform var(--dur-press) var(--ease-out);"
            />
          </button>

          {#if showCompleted}
            <div class="gm3-collapse-panel mt-1 space-y-1">
              {#each completedTasks as task (task.id)}
                <div class="gm3-hover-surface group flex items-center gap-2 rounded-xl px-2 py-1.5">
                  <button
                    type="button"
                    role="checkbox"
                    aria-checked={true}
                    aria-label={task.title}
                    onclick={() => appStore.toggleTask(task.id, false)}
                    class="gm3-pressable flex h-4 w-4 shrink-0 items-center justify-center rounded-full"
                    style="background-color: var(--accent); color: var(--on-accent);"
                  >
                    <svg viewBox="0 0 16 16" class="h-3 w-3" fill="none">
                      <path
                        d="M3.5 8.5L6.5 11.5L12.5 4.5"
                        stroke="currentColor"
                        stroke-width="2"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                        class="task-check-path"
                        data-checked="true"
                      />
                    </svg>
                  </button>
                  <span class="min-w-0 flex-1 truncate text-[12px] line-through opacity-60">
                    {task.title}
                  </span>
                  <button
                    type="button"
                    onclick={() => appStore.deleteTask(task.id)}
                    aria-label={d.common.delete}
                    class="gm3-pressable gm3-hover-surface flex h-6 w-6 shrink-0 items-center justify-center rounded-full opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100"
                    style="color: var(--text-muted);"
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    {/if}
  </div>
</aside>
