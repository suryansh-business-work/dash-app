/** A page's settings: its address, how search results and shared links show it, its header and footer, its own head code. */
import { FormDate, FormDialog, FormField, FormSwitch, FormText, useApi, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Paper from '@mui/material/Paper';
import TextField from '@mui/material/TextField';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { documentPath, put, siteApi, txt, updateRecord, type DesignDocument, type Rec } from '../api.ts';
import { MONO, Row, strings, useSite } from '../common.tsx';
import { pageSettingsSchema } from '../schemas.ts';
import { ShareFields } from './SiteDialog.tsx';

const TEXTS = ['title', 'path', 'seoTitle', 'metaDescription', 'ogImageUrl', 'ogTitle', 'ogDescription', 'keywords', 'jsonLd', 'canonicalUrl', 'owner', 'lastReviewed'] as const;

const formOf = (page: Rec) => ({
  ...(Object.fromEntries(TEXTS.map((key) => [key, txt(page, key)])) as Record<(typeof TEXTS)[number], string>),
  noindex: page.values.noindex === true,
  inNavigation: page.values.inNavigation === true,
  showHeader: page.values.showHeader !== false,
  showFooter: page.values.showFooter !== false,
  headHtml: null as string | null,
});

/** Roughly what a search engine shows for the page. */
function SearchPreview({ site, form }: Readonly<{ site: Rec; form: ReturnType<typeof formOf> }>) {
  const title = form.seoTitle || form.title || txt(site, 'seoTitle') || txt(site, 'name');
  const text = form.metaDescription || txt(site, 'seoDescription');
  return (
    <Paper variant="outlined" component="section" aria-label="Search result" sx={{ p: 1.5, overflowWrap: 'anywhere' }}>
      <Typography variant="caption" color="text.secondary">{strings(site.values.domains)[0] ?? 'example.com'}{form.path}</Typography>
      <Typography variant="subtitle1" component="p" sx={{ fontWeight: 600 }}>{title}</Typography>
      <Typography variant="body2" color="text.secondary">{text || 'No description: search engines pick a line from the page.'}</Typography>
    </Paper>
  );
}

export function PageSettings({ page, site, onClose, onSaved }: Readonly<{ page: Rec; site: Rec; onClose: () => void; onSaved: () => void }>) {
  const { org, admin } = useSite();
  const doc = useApi<DesignDocument>(admin ? siteApi(org, documentPath('pages', page.id)) : null);
  const form = useSchemaForm(pageSettingsSchema, {
    defaultValues: formOf(page),
    onSubmit: async ({ headHtml, ...values }) => {
      if (headHtml !== null) await put(org, `${documentPath('pages', page.id)}/head`, { headHtml });
      await updateRecord(org, 'pages', page, values);
      onSaved();
    },
  });
  const typed = form.watch();
  return (
    <FormDialog title={`${txt(page, 'title')} settings`} maxWidth="md" onClose={onClose} form={form}>
      <Row>
        <FormText name="title" label="Title" required />
        <FormText name="path" label="Address" hint="Like /about. Old links stop working when it changes." required />
      </Row>
      <MoreFields title={t('Header, footer and navigation')}>
        <Box sx={{ display: 'flex', flexWrap: 'wrap', columnGap: 2 }}>
          <FormSwitch name="showHeader" label="Show the header" />
          <FormSwitch name="showFooter" label="Show the footer" />
          <FormSwitch name="inNavigation" label="In the navigation" />
        </Box>
      </MoreFields>
      <MoreFields title={t('Search engines')}>
        <Stack spacing={2.5}>
          <SearchPreview site={site} form={typed} />
          <FormText name="seoTitle" label="SEO title" hint={`${typed.seoTitle.length} of 70 characters`} />
          <FormText name="metaDescription" label="SEO description" hint={`${typed.metaDescription.length} of 170 characters`} multiline minRows={2} />
          <Row>
            <FormText name="canonicalUrl" label="Canonical address" hint="Only when the same page also lives elsewhere" />
            <FormText name="keywords" label="Keywords" />
          </Row>
          <FormSwitch name="noindex" label="Hide this page from search engines" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Shared links')}>
        <ShareFields />
      </MoreFields>
      <MoreFields title={t('Care and code')}>
        <Stack spacing={2.5}>
          <Row>
            <FormText name="owner" label="Owner" hint="Who keeps it up to date" />
            <FormDate name="lastReviewed" label="Last reviewed" />
          </Row>
          <FormText name="jsonLd" label="Structured data (JSON-LD)" multiline minRows={3} slotProps={MONO} />
          {admin ? (
            <FormField<string | null> name="headHtml">
              {({ value, error, onChange, ...input }) => (
                <TextField {...input} label="Code in the head" value={value ?? doc.data?.headHtml ?? ''} onChange={(e) => onChange(e.target.value)} disabled={!doc.data} multiline minRows={3} fullWidth slotProps={MONO}
                  error={!!(error ?? doc.error)} helperText={error ?? doc.error?.message ?? 'For this page only, live as soon as you save'} />
              )}
            </FormField>
          ) : <Typography variant="body2" color="text.secondary">Only the organization's owners and admins can change the page's head code.</Typography>}
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
