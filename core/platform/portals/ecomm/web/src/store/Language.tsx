/** The language of the shop page. The organization's languages and their texts come from the Localization portal; the shopper picks one, which stays in this browser. What the shop wrote itself (names, descriptions, pages) reads as it was written. */
import { Loading, t, useApi } from '@dashapp/platform-ui';
import Translate from '@mui/icons-material/Translate';
import IconButton from '@mui/material/IconButton';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import { Fragment, useLayoutEffect, useMemo, useState, type ReactNode } from 'react';
// The shared shell sets the language of a portal with these; the shop page has no shell and no session.
import { announceLanguage, setUiLanguage, type Texts, type UiLanguage } from '../../../../../ui/src/i18n/texts.ts';
import { useStore, type Facts } from './api.ts';
import { useKept } from './stored.ts';

export { LanguageTheme } from '../../../../../ui/src/i18n/LanguageTheme.tsx';

/** What the shopper picked, else a language of the browser that the shop has, else the shop's own. */
function pick({ languages, language }: Facts, kept: string): string {
  const offered = (code: string) => languages.some((l) => l.code === code);
  const wanted = [kept, ...navigator.languages.flatMap((tag) => [tag, tag.split('-')[0]!])];
  return wanted.find(offered) ?? language;
}

function speak(language: UiLanguage | null): void {
  setUiLanguage(language);
  document.documentElement.lang = language?.code ?? 'en';
  document.documentElement.dir = language?.rtl ? 'rtl' : 'ltr';
  announceLanguage();
}

/** Loads the texts first and then shows what is inside. Without texts, and in a shop without languages, everything reads in English. */
export function InLanguage({ org, api, facts, children }: Readonly<{ org: string; api: string; facts: Facts; children: ReactNode }>) {
  const [kept] = useKept(org, 'language', '');
  const { languages } = facts;
  const code = pick(facts, kept);
  const { data, loading } = useApi<Pick<Texts, 'texts'>>(languages.length > 0 ? `${api}/texts/${encodeURIComponent(code)}` : null);
  const rtl = languages.some((l) => l.code === code && l.rtl);
  const language = useMemo<UiLanguage | null>(() => (data ? { code, rtl, dateFormat: null, timeFormat: null, texts: data.texts, places: {} } : null), [code, rtl, data]);
  // Before what is inside draws: it reads `t()` while it renders.
  setUiLanguage(language);
  useLayoutEffect(() => speak(language), [language]);
  useLayoutEffect(() => () => speak(null), []);
  if (loading) return <Loading />;
  return <Fragment key={language ? code : ''}>{children}</Fragment>;
}

/** The languages of the shop, each under its own name. Nothing where there is only one. */
export function LanguagePicker() {
  const { org, facts } = useStore();
  const [kept, keep] = useKept(org, 'language', '');
  const [at, setAt] = useState<HTMLElement | null>(null);
  if (facts.languages.length < 2) return null;
  const now = pick(facts, kept);
  return (
    <>
      <IconButton aria-label={t('Language')} aria-haspopup="menu" onClick={(event) => setAt(event.currentTarget)}><Translate /></IconButton>
      <Menu open={at !== null} anchorEl={at} onClose={() => setAt(null)}>
        {facts.languages.map((l) => <MenuItem key={l.code} lang={l.code} selected={l.code === now} onClick={() => { setAt(null); keep(() => l.code); }}>{l.nativeName}</MenuItem>)}
      </Menu>
    </>
  );
}
