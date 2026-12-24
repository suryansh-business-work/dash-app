/** The page where owners and admins set the rules of a portal (`kit::rules_route` on the server, at `/api/o/{org}/{portal}/settings`). */
import Typography from '@mui/material/Typography';
import type { ComponentType } from 'react';
import { useApi } from '../api.ts';
import { t } from '../i18n/texts.ts';
import { moment, send, useDesk } from './desk.tsx';
import { Card } from './display.tsx';
import { act, Loaded, Page } from './pieces.tsx';

type Signed = { savedAt: string; savedBy: string };
/** The rules as a form holds them: numbers as text, without who saved them. */
export type TypedRules<T> = { [K in Exclude<keyof T, keyof Signed>]: T[K] extends number ? string : T[K] };
/** What the form of the rules gets. Only a `boss` may save. */
export type RulesFormProps<T> = Readonly<{ typed: TypedRules<T>; save: (rules: object) => Promise<void>; boss: boolean }>;

const typedRules = <T extends Signed>({ savedAt: _at, savedBy: _by, ...rules }: T) =>
  Object.fromEntries(Object.entries(rules).map(([key, value]) => [key, typeof value === 'number' ? String(value) : value])) as TypedRules<T>;

export function RulesPage<T extends Signed>({ title, card, form: Form }: Readonly<{ title: string; card: string; form: ComponentType<RulesFormProps<T>> }>) {
  const { api, boss } = useDesk('settings');
  const state = useApi<T>(api('settings'));
  const save = async (rules: object) => { if (await act(() => send('PUT', api('settings'), rules), t('Saved.'))) state.reload(); };
  return (
    <Page title={title} description={boss ? undefined : t('Only owners and admins change these.')}>
      <Loaded state={state}>
        {(s) => (
          <Card title={card}>
            <Form key={s.savedAt} typed={typedRules(s)} save={save} boss={boss} />
            {s.savedAt && <Typography variant="body2" color="text.secondary" sx={{ mt: 1.5 }}>{t('Last saved {{when}} by {{who}}.', { when: moment(s.savedAt), who: s.savedBy })}</Typography>}
          </Card>
        )}
      </Loaded>
    </Page>
  );
}
