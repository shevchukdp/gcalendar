import type { Language } from './types';
import type { LocaleDictionary } from './locales/id';
import { getDict } from './locales/helpers';

export * from './locales/helpers';

/** Reactive bilingual translator state for Svelte 5 components. */
class I18nState {
  lang = $state<Language>('id');
  dict = $derived<LocaleDictionary>(getDict(this.lang));

  setLanguage(lang: Language): void {
    this.lang = lang;
    if (typeof document !== 'undefined') {
      document.documentElement.lang = lang;
    }
  }
}

export const i18n = new I18nState();
