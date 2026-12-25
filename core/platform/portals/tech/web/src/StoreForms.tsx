/** The forms of an app in a store: its store settings, its listing in each language, and App Review. */
import { Form, FormDialog, FormSelect, FormSubmit, FormText, formatDateTime, notifySuccess, StatusChip, useApi, useConfirm, usePortal, useSchemaForm, type Tone, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import {
  appPath, pushListing, removeListing, saveListing, saveStoreSettings, sendToReview, type AppDetail, type StoreDetail, type StoreListing, type StoreReview,
  type StoreSettings,
} from './api.ts';
import { message, Rows, useAct, More } from './common.tsx';
import { countryCodes, storeListingSchema, storeReviewSchema, storeSettingsSchema } from './schemas.ts';

type App = StoreDetail['app'];

/** How a check, a review or a step stands, in words and colour. */
const STATES: Record<string, [string, Tone]> = {
  pass: ['Fine', 'good'], warn: ['Look first', 'warn'], stop: ['Stops it', 'bad'], unknown: ['Unknown', 'neutral'],
  submitted: ['Sent to App Review', 'good'], waiting: ['Waiting', 'warn'], failed: ['Stopped', 'bad'], done: ['Done', 'good'],
};

export function State({ value }: Readonly<{ value: string }>) {
  const [label, tone] = STATES[value] ?? [value, 'neutral'];
  return <StatusChip label={label} tone={tone} />;
}

const COUNTRIES = [{ value: 'all', label: 'Every country the store has' }, { value: 'only', label: 'Only the countries named' }];
const DISTRIBUTION = [{ value: 'public', label: 'Anyone in the App Store' }, { value: 'custom', label: 'Custom app for named organizations' }];

export function StoreSettingsForm({ app, settings, disabled, onSaved }: Readonly<{ app: App; settings: StoreSettings; disabled: boolean; onSaved: () => void }>) {
  const { org } = usePortal();
  const ios = app.platform === 'ios';
  const form = useSchemaForm(storeSettingsSchema(app.platform), {
    defaultValues: { ...settings, territories: settings.territories.join(', ') },
    onSubmit: async (values) => {
      await saveStoreSettings(org.slug, app.id, { ...values, territories: countryCodes(values.territories) });
      notifySuccess('Store settings saved.');
      onSaved();
    },
  });
  return (
    <Form form={form} spacing={1.5} label="Store settings">
      <FormSelect name="countries" label="Where it is sold" options={COUNTRIES} disabled={disabled} />
      <FormText name="territories" label="Countries" hint={ios ? 'Three-letter codes, like USA, IND, GBR. Used when only named countries get it.' : 'Two-letter codes, like US, IN, GB. Used when only named countries get it.'} disabled={disabled} />
      {ios && <FormSelect name="distribution" label="Who gets it" options={DISTRIBUTION} disabled={disabled} />}
      <FormText name="repo" label="Repository with the listing files" hint="owner/repository, or only the repository of your GitHub connection's owner." disabled={disabled} />
      <Stack direction="row" spacing={1.5}>
        <FormText name="path" label="Folder" hint="fastlane when left empty." disabled={disabled} />
        <FormText name="ref" label="Branch" hint="main when left empty." disabled={disabled} />
      </Stack>
      {ios && (
        <>
          <Typography variant="subtitle2">Contact for App Review</Typography>
          <Stack direction="row" spacing={1.5}>
            <FormText name="contactFirstName" label="First name" disabled={disabled} />
            <FormText name="contactLastName" label="Last name" disabled={disabled} />
          </Stack>
          <Stack direction="row" spacing={1.5}>
            <FormText name="contactEmail" label="Email" disabled={disabled} />
            <FormText name="contactPhone" label="Phone" disabled={disabled} />
          </Stack>
        </>
      )}
      <Box><FormSubmit disabled={disabled} /></Box>
    </Form>
  );
}

function ListingDialog({ app, listing, onClose, onDone }: Readonly<{ app: App; listing: StoreListing | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const ios = app.platform === 'ios';
  const form = useSchemaForm(storeListingSchema, {
    defaultValues: {
      locale: listing?.locale ?? '', title: listing?.title ?? '', subtitle: listing?.subtitle ?? '', shortDescription: listing?.shortDescription ?? '',
      description: listing?.description ?? '', keywords: listing?.keywords ?? '', promotionalText: listing?.promotionalText ?? '', whatsNew: listing?.whatsNew ?? '',
      screenshots: (listing?.screenshots ?? []).join('\n'), icon: listing?.icon ?? '', featureGraphic: listing?.featureGraphic ?? '',
    },
    onSubmit: async ({ locale, screenshots, ...texts }) => {
      const body = { ...texts, screenshots: screenshots.split('\n').map((s) => s.trim()).filter(Boolean) };
      await saveListing(org.slug, app.id, locale, body);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={listing ? `Change the ${listing.locale} listing` : 'Add a language'} submitLabel="Save" onClose={onClose}>
      <FormText name="locale" label="Language" hint="Like en-US or hi-IN." disabled={listing !== null} />
      <FormText name="title" label={ios ? 'Name' : 'Title'} />
      <More title={t('Store text')}>
        {ios ? <FormText name="subtitle" label="Subtitle" /> : <FormText name="shortDescription" label="Short description" />}
        <FormText name="description" label="Description" multiline minRows={4} />
        {ios && <FormText name="keywords" label="Keywords" hint="Separated by commas, 100 characters in all." />}
        {ios && <FormText name="promotionalText" label="Promotional text" multiline minRows={2} />}
        <FormText name="whatsNew" label="What is new" multiline minRows={2} />
      </More>
      <More title={t('Pictures')}>
        <FormText name="screenshots" label="Screenshots" hint="One https address per line, at most 10, PNG or JPEG." multiline minRows={3} />
        {!ios && <FormText name="icon" label="Icon" hint="An https address of a 512 × 512 PNG." />}
        {!ios && <FormText name="featureGraphic" label="Feature graphic" hint="An https address of a 1024 × 500 picture." />}
      </More>
    </FormDialog>
  );
}

export function ListingSection({ app, listings, canManage, onChanged }: Readonly<{ app: App; listings: StoreListing[]; canManage: boolean; onChanged: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const [editing, setEditing] = useState<StoreListing | 'new' | null>(null);
  const remove = async (l: StoreListing) => {
    const sure = await confirm({ title: `Remove the ${l.locale} listing?`, message: 'The store keeps what it has; only the copy kept here goes.', confirmLabel: 'Remove', destructive: true });
    if (sure) await act(() => removeListing(org.slug, app.id, l.locale).then(onChanged), 'The listing was removed.');
  };
  return (
    <Stack spacing={1}>
      <Rows
        label="Store listing" head={['Language', 'Title', 'Screenshots', 'Saved', 'Sent to the store', '']} empty="No listing kept here yet."
        rows={listings.map((l) => ({
          key: l.locale,
          cells: [
            l.locale, l.title || '—', String(l.screenshots.length), `${formatDateTime(l.at)} · ${l.by}`, l.pushedAt ? formatDateTime(l.pushedAt) : 'Not yet',
            canManage
              ? <Stack key="a" direction="row"><Button color="inherit" aria-label={`Change ${l.locale}`} onClick={() => setEditing(l)}>Change</Button><Button color="inherit" aria-label={`Remove ${l.locale}`} disabled={busy} onClick={() => void remove(l)}>Remove</Button></Stack>
              : '',
          ],
        }))}
      />
      {canManage && (
        <Stack direction="row" spacing={1}>
          <Button variant="outlined" color="inherit" onClick={() => setEditing('new')}>Add a language</Button>
          <Button variant="outlined" color="inherit" disabled={busy || listings.length === 0} onClick={() => void act(() => pushListing(org.slug, app.id).then(onChanged), 'The listing is in the store.')}>Push the listing to the store</Button>
        </Stack>
      )}
      {editing && (
        <ListingDialog app={app} listing={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onDone={() => { setEditing(null); notifySuccess('Listing saved.'); onChanged(); }} />
      )}
    </Stack>
  );
}

function Review({ review }: Readonly<{ review: StoreReview }>) {
  return (
    <Stack spacing={0.5}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <Typography variant="subtitle2">Version {review.version} ({review.build})</Typography>
        <State value={review.status} />
        <Typography variant="caption" color="text.secondary">{formatDateTime(review.at)} · {review.by}</Typography>
      </Stack>
      <Rows label={`Steps of ${review.version}`} head={['Step', 'State', 'What happened']} empty="No step was taken." rows={review.steps.map((s) => ({ key: s.key, cells: [s.key, <State key="s" value={s.status} />, s.detail] }))} />
    </Stack>
  );
}

export function ReviewSection({ app, reviews, canManage, onSent }: Readonly<{ app: App; reviews: StoreReview[]; canManage: boolean; onSent: () => void }>) {
  const { org } = usePortal();
  const { data, error } = useApi<AppDetail>(appPath(org.slug, app.id));
  const builds = (data?.builds ?? []).filter((b) => b.environment === 'production' && b.status === 'built').map((b) => ({ value: b.id, label: `${b.version} (${b.number})` }));
  const form = useSchemaForm(storeReviewSchema, {
    defaultValues: { build: '' },
    onSubmit: async ({ build }) => {
      const said = await sendToReview(org.slug, app.id, build);
      notifySuccess(said.message);
      onSent();
    },
  });
  return (
    <Stack spacing={2}>
      {canManage && (
        <Form form={form} spacing={1.5} label="Send to App Review">
          <FormSelect name="build" label="Build" options={builds} hint={error ? message(error) : 'A production build that was built. Apple attaches it once it has processed it.'} />
          <Box><FormSubmit busyLabel="Sending…">Send to App Review</FormSubmit></Box>
        </Form>
      )}
      {reviews.length === 0
        ? <Typography variant="body2" color="text.secondary">Nothing was sent to App Review yet.</Typography>
        : reviews.map((r) => <Review key={r.id} review={r} />)}
    </Stack>
  );
}
