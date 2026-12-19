/** The shop's own links: in the row under its name, and in columns at the foot of every page. */
import { Card, Form, formatDateTime, FormRows, FormSubmit, FormText, Loading, notifySuccess, Problem, request, rules, useApi, useSchemaForm, y } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { useShop } from '../common.tsx';
import type { ShopLink, ShopLinks } from '../store/api.ts';
import { FormLink, WithPlaces } from './fields.tsx';

export type Menus = ShopLinks & { version: number; by: string; at: string };

const label = () => rules.text(40).required('Enter 1 to 40 characters.');
const links = () => y.array(y.object({ label: label(), link: rules.text(500).required('Choose a page or type an address.') })).defined();
const schema = y.object({ header: links(), footer: y.array(y.object({ title: label(), links: links().min(1, 'Add a link.') })).defined() });
const noLink = (): ShopLink => ({ label: '', link: '' });

function Links({ name, title, max, min }: Readonly<{ name: string; title: string; max: number; min?: number }>) {
  return (
    <FormRows<ShopLink> name={name} label={title} newRow={noLink} rowTitle={(_, i) => `Link ${i + 1}`} addLabel="Add a link" min={min} max={max} reorderable>
      {(nameOf) => (
        <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: 'minmax(0, 1fr)', sm: 'repeat(2, minmax(0, 1fr))' } }}>
          <FormText name={nameOf('label')} label="Text" required />
          <FormLink name={nameOf('link')} label="Leads to" />
        </Box>
      )}
    </FormRows>
  );
}

function Menu({ of, onSaved }: Readonly<{ of: Menus; onSaved: (next: Menus) => void }>) {
  const { api, manager } = useShop();
  const form = useSchemaForm(schema, {
    defaultValues: { header: of.header, footer: of.footer },
    onSubmit: async (values) => {
      onSaved(await request<Menus>(`${api}/menus`, { method: 'PUT', body: { version: of.version, ...values } }));
      notifySuccess('Shoppers see the new links.');
    },
  });
  return (
    <WithPlaces>
      <Form form={form} label="Menu and footer" spacing={2}>
        <Stack component="fieldset" disabled={!manager} spacing={2} sx={{ border: 0, p: 0, m: 0, minWidth: 0 }}>
          {of.at && <Typography variant="body2" color="text.secondary">Last changed {formatDateTime(of.at)} by {of.by}.</Typography>}
          <Card title="Under the name of the shop">
            <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>They stand after the categories with "Show in menu".</Typography>
            <Links name="header" title="Links of the menu" max={8} />
          </Card>
          <Card title="At the foot of every page">
            <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>They stand after the help and the pages with "Show in footer".</Typography>
            <FormRows<ShopLinks['footer'][number]> name="footer" label="Columns" newRow={() => ({ title: '', links: [noLink()] })} rowTitle={(_, i) => `Column ${i + 1}`} addLabel="Add a column" max={4} reorderable>
              {(nameOf, i) => (
                <>
                  <FormText name={nameOf('title')} label="Title" required />
                  <Links name={nameOf('links')} title={`Links of column ${i + 1}`} min={1} max={12} />
                </>
              )}
            </FormRows>
          </Card>
        </Stack>
        {manager && <Box><FormSubmit>Save the links</FormSubmit></Box>}
      </Form>
    </WithPlaces>
  );
}

export function MenuForm() {
  const { data, error, reload } = useApi<Menus>(`${useShop().api}/menus`);
  const [saved, setSaved] = useState<Menus | null>(null);
  const now = saved ?? data;
  if (now) return <Menu key={now.version} of={now} onSaved={setSaved} />;
  return error ? <Problem error={error} retry={reload} /> : <Loading />;
}
