/** WhatsApp templates and prices as Integrations knows them: picking a template, and what a campaign costs. */
import {
  canManage, Card, Form, FormDialog, formatMoney, FormNumber, FormSubmit, FormText, moneyLabel, notifySuccess, orgApi, orgCurrency, request, uiLocale, useApi, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Autocomplete from '@mui/material/Autocomplete';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { plural } from './common.tsx';
import { mediaSchema, priceSchema } from './schemas.ts';

export type Template = {
  id: string; name: string; language: string | null; category: string | null; status: string; reason: string | null; header: string | null; body: string | null; footer: string | null; variables: number | null;
  links: TemplateLink[];
};
/** A button of a template that opens an address: for each person their own (`personal`), counted by this portal (`ours`). */
export type TemplateLink = { index: number; text: string; url: string; personal: boolean; ours: boolean };
export type Cost = {
  messages: number; category: string; amount: number; unpriced: number; sent: boolean; lines: Array<{ code: string; price: number; messages: number; amount: number }>;
};
export const templatesPath = (org: string) => `${orgApi(org)}/whatsapp/templates`;
export const mediaPath = (org: string) => `${orgApi(org)}/whatsapp/media`;
export const pricePath = (org: string) => `${orgApi(org)}/whatsapp/price`;
export const costPath = (org: string, campaign: string) => `${orgApi(org)}/campaigns/${encodeURIComponent(campaign)}/cost`;

const STATE: Record<string, string> = { pending: 'in review', rejected: 'refused', paused: 'paused', disabled: 'switched off' };
/** What a template can start with. */
export const HEADERS: Record<string, string> = { image: 'a picture', video: 'a video', document: 'a document' };
const KINDS: Record<string, string> = { marketing: 'marketing', utility: 'utility', authentication: 'sign-in code' };

/** What is wrong with a template for a message with `given` values; '' when it fits. */
export function templateProblem(t: Template, given: number): string {
  if (t.status !== 'approved') return `WhatsApp has not approved this template: it is ${STATE[t.status] ?? 'not ready'}${t.reason ? ` (${t.reason})` : ''}.`;
  if (t.variables !== null && t.variables !== given) return `It needs ${plural(t.variables, 'value', 'values')}, and ${given} ${given === 1 ? 'is' : 'are'} written below.`;
  return '';
}

/** The templates of the provider, none until Integrations has read them, and the address that makes a button countable. */
function useTemplates(): { items: Template[]; buttonBase: string } {
  const { org } = usePortal();
  return useApi<{ items: Template[]; buttonBase: string }>(templatesPath(org.slug)).data ?? { items: [], buttonBase: '' };
}

/** A template by its name: the approved one of its languages first. */
function templateNamed(all: Template[], name: string): Template | undefined {
  const same = all.filter((t) => t.name === name.trim());
  return same.find((t) => t.status === 'approved') ?? same[0];
}

/** What each link button of a template opens: a field per button that asks for something, words for the rest. */
export function ButtonLinks({ template, value, onChange, error }: Readonly<{ template: string; value: string; onChange: (lines: string) => void; error?: string }>) {
  const { items, buttonBase } = useTemplates();
  const links = templateNamed(items, template)?.links ?? [];
  const asked = links.filter((l) => l.personal);
  const lines = value.split('\n');
  const set = (at: number, line: string) => onChange(asked.map((_, n) => (n === at ? line : lines[n] ?? '')).join('\n'));
  if (links.length === 0) return null;
  return (
    <Stack spacing={2} role="group" aria-label="Buttons">
      <Typography variant="subtitle2" component="h3">Buttons</Typography>
      {asked.map((l, n) => (
        <TextField
          key={l.index}
          label={l.ours ? `Page the button “${l.text}” opens` : `End of the address of “${l.text}”`}
          placeholder={l.ours ? 'https://' : undefined}
          value={lines[n] ?? ''}
          onChange={(e) => set(n, e.target.value)}
          helperText={l.ours ? 'Every person gets an address of their own, so presses are counted per button and person.' : `It comes after ${l.url} and can use personal fields. Presses are not counted.`}
          size="small"
          fullWidth
        />
      ))}
      {links.filter((l) => !l.personal).map((l) => <Typography key={l.index} variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>“{l.text}” always opens {l.url}</Typography>)}
      {error && <Alert severity="error">{error}</Alert>}
      {!links.some((l) => l.ours) && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>To count who presses a button, give it this address in the template: {buttonBase}</Typography>}
    </Stack>
  );
}

/** The name of a template: picked from the provider's, or typed when Integrations has not read them. */
export function TemplateField({ label, value, given, onChange, error, helperText }: Readonly<{
  label: string; value: string; given: number; onChange: (name: string) => void; error?: string; helperText: string;
}>) {
  const { items: all } = useTemplates();
  const picked = templateNamed(all, value);
  const problem = picked ? templateProblem(picked, given) : '';
  const names = [...new Set(all.map((t) => t.name))];
  return (
    <div>
      <Autocomplete<string, false, true, true>
        freeSolo
        disableClearable
        options={names}
        inputValue={value}
        onInputChange={(_, v) => onChange(v)}
        renderInput={(p) => <TextField {...p} label={label} error={Boolean(error)} helperText={error ?? helperText} size="small" fullWidth />}
      />
      {picked?.body && (
        <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', mt: 1, pl: 1.5, borderLeft: 3, borderColor: 'divider' }}>{picked.body}{picked.footer ? `\n${picked.footer}` : ''}</Typography>
      )}
      {picked?.header && HEADERS[picked.header] && <Typography variant="body2" color="text.secondary" sx={{ mt: 1 }}>It starts with {HEADERS[picked.header]}. Without one of its own, the message uses the usual one of the campaign settings.</Typography>}
      {problem && <Alert severity="warning" sx={{ mt: 1 }}>{problem}</Alert>}
    </div>
  );
}

/** One message's price, with every decimal the price list has. */
const unitPrice = (n: number) => new Intl.NumberFormat(uiLocale(), { style: 'currency', currency: orgCurrency(), maximumFractionDigits: 4 }).format(n);
const place = (code: string) => (code === 'own' ? 'Your own price' : code ? `Country code ${code}` : 'Every other country');

/** What a WhatsApp campaign costs now, or cost once it went out. */
export function CostCard({ campaign }: Readonly<{ campaign: string }>) {
  const { org, session } = usePortal();
  const cost = useApi<Cost>(costPath(org.slug, campaign));
  const [pricing, setPricing] = useState(false);
  const c = cost.data;
  // Before the audience is picked there is nothing to count; the page says what is missing.
  if (!c) return null;
  return (
    <Card title="What it costs" action={canManage(session, org) && <Button onClick={() => setPricing(true)}>Set your own price</Button>}>
      <Typography variant="body1">
        {c.sent ? '' : 'About '}{formatMoney(c.amount)} for {plural(c.messages, `${KINDS[c.category] ?? c.category} message`, `${KINDS[c.category] ?? c.category} messages`)}{c.sent ? ' sent' : ''}
      </Typography>
      {c.lines.map((l) => (
        <Typography key={`${l.code}-${l.price}`} variant="body2" color="text.secondary">{place(l.code)}: {l.messages} × {unitPrice(l.price)} = {formatMoney(l.amount)}</Typography>
      ))}
      {c.unpriced > 0 && (
        <Alert severity="info" sx={{ mt: 1 }}>
          No price is known for {plural(c.unpriced, 'message', 'messages')}, so the amount leaves {c.unpriced === 1 ? 'it' : 'them'} out. Add prices under Message prices in Integrations, or set your own here.
        </Alert>
      )}
      {pricing && (
        <PriceDialog
          onClose={() => setPricing(false)}
          onDone={() => {
            setPricing(false);
            cost.reload();
          }}
        />
      )}
    </Card>
  );
}

function PriceDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const now = useApi<{ price: number | null }>(pricePath(org.slug));
  const form = useSchemaForm(priceSchema, {
    defaultValues: { price: '' },
    values: now.data ? { price: String(now.data.price ?? '') } : undefined,
    onSubmit: async (body) => {
      await request(pricePath(org.slug), { method: 'PUT', body });
      onDone();
    },
  });
  return (
    <FormDialog title="Your own price" description="Used for every number whose country has no price in Integrations." submitLabel="Save price" onClose={onClose} form={form}>
      <FormNumber name="price" label={moneyLabel('Price of one message ({currency})')} hint="Leave it empty when you do not know it." slotProps={{ htmlInput: { step: 'any', min: 0 } }} />
    </FormDialog>
  );
}

type Media = { image: string; video: string; document: string };

/** The picture, video and document templates start with when a message brings none of its own. */
export function DefaultMedia() {
  const { org } = usePortal();
  const media = useApi<Media>(mediaPath(org.slug));
  return media.data && <MediaForm media={media.data} />;
}

function MediaForm({ media }: Readonly<{ media: Media }>) {
  const { org, session } = usePortal();
  const form = useSchemaForm(mediaSchema, {
    defaultValues: media,
    onSubmit: async (body) => {
      await request(mediaPath(org.slug), { method: 'PUT', body });
      notifySuccess('Usual media saved.');
    },
  });
  const disabled = !canManage(session, org);
  return (
    <Form form={form} label="Usual media">
      <Card title="Usual media of WhatsApp templates">
        <Typography variant="body2" color="text.secondary" sx={{ mb: 2 }}>Some templates start with a picture, video or document. These are sent when a campaign or sequence brings none of its own.</Typography>
        <FormText name="image" label="Picture address" hint="https://…, a JPG or PNG" disabled={disabled} sx={{ mb: 2 }} />
        <FormText name="video" label="Video address" hint="https://…, an MP4" disabled={disabled} sx={{ mb: 2 }} />
        <FormText name="document" label="Document address" hint="https://…, a PDF" disabled={disabled} />
      </Card>
      {!disabled && <div><FormSubmit>Save media</FormSubmit></div>}
    </Form>
  );
}
