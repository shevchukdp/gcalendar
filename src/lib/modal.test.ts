import { describe, expect, it } from 'vitest';
import {
  MODAL_DURATION_FULL_MS,
  MODAL_DURATION_MINIMAL_MS,
  MODAL_DURATION_OFF_MS,
  MODAL_DURATION_REDUCED_MS,
  modalBackdropClickOnBackdrop,
  modalBackdropClicked,
  modalFadeProgress,
  resolveModalDurationMs,
} from './modal';
import { getDict } from './locales/helpers';
import type { Language } from './types';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import accountDeleteDialogSrc from '../components/AccountDeleteDialog.svelte?raw';
import backupRestoreDialogSrc from '../components/BackupRestoreDialog.svelte?raw';
import calendarDeleteDialogSrc from '../components/CalendarDeleteDialog.svelte?raw';
import calendarFormModalSrc from '../components/CalendarFormModal.svelte?raw';
import calendarReminderModalSrc from '../components/CalendarReminderModal.svelte?raw';
import eventEditorModalSrc from '../components/EventEditorModal.svelte?raw';
import icsImportModalSrc from '../components/IcsImportModal.svelte?raw';
import makeOneOffDialogSrc from '../components/MakeOneOffDialog.svelte?raw';
import migrationModalSrc from '../components/MigrationModal.svelte?raw';
import oauthWizardModalSrc from '../components/OAuthWizardModal.svelte?raw';
import scopeDialogSrc from '../components/ScopeDialog.svelte?raw';
import templateDeleteDialogSrc from '../components/TemplateDeleteDialog.svelte?raw';
import mainAppSrc from '../windows/MainApp.svelte?raw';

describe('GM3 dialog backdrop dismissal gate', () => {
  it('dismisses only dismissible dialogs when the backdrop itself is clicked', () => {
    expect(modalBackdropClicked(true, true)).toBe(true);
    expect(modalBackdropClicked(true, false)).toBe(false);
    expect(modalBackdropClicked(false, true)).toBe(false);
    expect(modalBackdropClicked(false, false)).toBe(false);
  });

  it('ignores clicks bubbling from modal children (blocking confirms stay open)', () => {
    expect(modalBackdropClickOnBackdrop(true, true)).toBe(true);
    expect(modalBackdropClickOnBackdrop(false, true)).toBe(false);
    expect(modalBackdropClickOnBackdrop(true, false)).toBe(false);
  });
});

describe('GM3 dialog fade progress across motion tiers', () => {
  it('uses cubic ease-out fade progress and instant completion for motion off', () => {
    expect(modalFadeProgress(0, MODAL_DURATION_FULL_MS)).toBe(0);
    expect(modalFadeProgress(100, MODAL_DURATION_FULL_MS)).toBeCloseTo(0.875, 6);
    expect(modalFadeProgress(200, MODAL_DURATION_FULL_MS)).toBe(1);
    expect(modalFadeProgress(250, MODAL_DURATION_FULL_MS)).toBe(1);
    expect(modalFadeProgress(60, MODAL_DURATION_MINIMAL_MS)).toBeCloseTo(0.875, 6);
    expect(modalFadeProgress(0, MODAL_DURATION_OFF_MS)).toBe(1);
    expect(modalFadeProgress(999, MODAL_DURATION_OFF_MS)).toBe(1);
    expect(modalFadeProgress(-5, MODAL_DURATION_FULL_MS)).toBe(0);
  });

  it('resolves full/minimal/off and OS reduced-motion modal slots', () => {
    expect(resolveModalDurationMs('full', false, false)).toBe(200);
    expect(resolveModalDurationMs('minimal', false, false)).toBe(120);
    expect(resolveModalDurationMs('off', false, false)).toBe(0);
    expect(resolveModalDurationMs('full', true, false)).toBe(MODAL_DURATION_REDUCED_MS);
    expect(resolveModalDurationMs('minimal', true, false)).toBe(MODAL_DURATION_REDUCED_MS);
    expect(resolveModalDurationMs('full', true, true)).toBe(200);
    expect(resolveModalDurationMs('off', true, false)).toBe(0);
  });
});

describe('GM3 dialog chrome labels across all four locales', () => {
  const languages: Language[] = ['en', 'ru', 'uk', 'de'];
  it('provides localized close/cancel chrome labels without legacy-brand mentions', () => {
    for (const lang of languages) {
      const d = getDict(lang);
      expect(d.common.close.trim().length).toBeGreaterThan(0);
      expect(d.common.cancel.trim().length).toBeGreaterThan(0);
      expect(d.common.close).not.toBe('common.close');
      expect(d.common.close.toLowerCase()).not.toContain('tempora');
    }
    expect(getDict('en').common.close).toBe('Close');
  });
});

describe('GM3 dialog CSS contract', () => {
  const appCss = readFileSync(fileURLToPath(new URL('../app.css', import.meta.url)), 'utf8');

  it('bundles Inter via @font-face from packaging/fonts', () => {
    expect(appCss).toMatch(/@font-face\s*\{[\s\S]*font-family:\s*'Inter'[\s\S]*url\('\.\.\/packaging\/fonts\/Inter-Regular\.ttf'\)/);
    expect(appCss).toContain("font-display: swap;");
  });

  it('keeps accent caret, 2 px focus ring and OS reduced-motion preference', () => {
    expect(appCss).toMatch(/input,\s*textarea,\s*select\s*\{\s*caret-color:\s*var\(--accent\);\s*\}/);
    expect(appCss).toMatch(/:focus-visible\s*\{\s*outline:\s*2px solid var\(--accent\);\s*outline-offset:\s*2px;\s*\}/);
    expect(appCss).toContain('@media (prefers-reduced-motion: reduce)');
  });

  it('keeps GM3 modal scrim/panel fade enter over the modal motion slot', () => {
    expect(appCss).toMatch(/\.gm3-modal-surface\s*\{[\s\S]*transition:[\s\S]*var\(--dur-modal\)[\s\S]*@starting-style\s*\{[\s\S]*opacity:\s*0;/);
    expect(appCss).toMatch(/\.gm3-backdrop\s*\{[\s\S]*transition:\s*opacity var\(--dur-modal\)[\s\S]*@starting-style\s*\{[\s\S]*opacity:\s*0;/);
  });
});

describe('GM3 drawer click-outside dismissal click-through', () => {
  it('dismisses drawers without an inset overlay blocking header controls', () => {
    expect(mainAppSrc).not.toContain('fixed inset-0 z-[35] bg-transparent');
    expect(mainAppSrc).toContain("window.addEventListener('click', onWindowClick, true)");
    expect(mainAppSrc).toContain("target.closest('.gm3-drawer-right')");
    expect(mainAppSrc).toContain("target.closest('[data-settings-toggle]')");
  });
});

describe('GM3 dialog chrome coverage', () => {
  const dialogSources: Array<[string, string]> = [
    ['AccountDeleteDialog.svelte', accountDeleteDialogSrc],
    ['BackupRestoreDialog.svelte', backupRestoreDialogSrc],
    ['CalendarDeleteDialog.svelte', calendarDeleteDialogSrc],
    ['CalendarFormModal.svelte', calendarFormModalSrc],
    ['CalendarReminderModal.svelte', calendarReminderModalSrc],
    ['EventEditorModal.svelte', eventEditorModalSrc],
    ['IcsImportModal.svelte', icsImportModalSrc],
    ['MakeOneOffDialog.svelte', makeOneOffDialogSrc],
    ['MigrationModal.svelte', migrationModalSrc],
    ['OAuthWizardModal.svelte', oauthWizardModalSrc],
    ['ScopeDialog.svelte', scopeDialogSrc],
    ['TemplateDeleteDialog.svelte', templateDeleteDialogSrc],
  ];

  it('every dialog renders GM3 backdrop/modal chrome and a localized close button', () => {
    for (const [name, src] of dialogSources) {
      expect(src, name).toContain('gm3-backdrop');
      expect(src, name).toContain('gm3-modal-surface');
      expect(src, name).toContain('role="dialog"');
      expect(src, name).toContain('aria-modal="true"');
      expect(src, name).toMatch(/aria-label=\{d\.common\.close\}/);
    }
  });

  it('ICS import is dismissible on backdrop click while blocking confirms ignore it', () => {
    expect(icsImportModalSrc).toContain('modalBackdropClickOnBackdrop');
    const destructive: Array<[string, string]> = [
      ['AccountDeleteDialog.svelte', accountDeleteDialogSrc],
      ['BackupRestoreDialog.svelte', backupRestoreDialogSrc],
      ['CalendarDeleteDialog.svelte', calendarDeleteDialogSrc],
      ['MakeOneOffDialog.svelte', makeOneOffDialogSrc],
      ['TemplateDeleteDialog.svelte', templateDeleteDialogSrc],
    ];
    for (const [name, src] of destructive) {
      expect(src, name).not.toContain('modalBackdropClickOnBackdrop');
    }
  });

  it('ScopeDialog owns the nested Esc close before MainApp closes the parent editor', () => {
    expect(scopeDialogSrc).toMatch(/window\.addEventListener\('keydown', onKeyDown, true\)/);
    expect(scopeDialogSrc).toContain('e.preventDefault();');
    expect(scopeDialogSrc).toContain('onCancel();');
  });
});
