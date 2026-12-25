/** A site's settings: its name and domains, collections, header and footer, how it looks in search and shared links. */
import { FormDialog, FormField, FormSelect, FormSwitch, FormText, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { createRecord, txt, updateRecord, type Rec } from '../api.ts';
import { Choice, choices, MONO, Row, strings, useRecords, useSite } from '../common.tsx';
import { FormImage } from '../images/Images.tsx';
import { siteSchema, SLUG, slugify } from '../schemas.ts';

export const COLLECTIONS: ReadonlyArray<readonly [string, string, string]> = [
  ['blog', 'Blog', 'blogPath'], ['careers', 'Careers', 'careersPath'], ['newsletter', 'Newsletter', 'newsletterPath'],
  ['case-studies', 'Case studies', 'caseStudiesPath'], ['newsroom', 'Newsroom', 'newsroomPath'],
  ['products', 'Products', 'productsPath'],
];
const CARDS = [['summary', 'Small picture'], ['summary-large-image', 'Large picture']] as const;

const TEXTS = [
  'name', 'key', 'faviconUrl', 'seoTitle', 'seoDescription', 'ogImageUrl', 'ogTitle', 'ogDescription', 'twitterCard', 'keywords', 'jsonLd',
  'headerFragment', 'footerFragment', 'language',
] as const;

const formOf = (site: Rec | null) => ({
  ...(Object.fromEntries(TEXTS.map((key) => [key, txt(site, key)])) as Record<(typeof TEXTS)[number], string>),
  ...Object.fromEntries(COLLECTIONS.map(([c, , key]) => [key, txt(site, key) || `/${c}`])),
  collections: strings(site?.values.collections),
  domains: strings(site?.values.domains).join(', '),
  blockedPaths: strings(site?.values.blockedPaths).join(', '),
  markets: strings(site?.values.markets).join(', '),
  autoTranslate: site?.values.autoTranslate === true,
  active: site?.values.active !== false,
  hideFromSearch: site?.values.hideFromSearch === true,
});

export function SiteDialog({ site, onClose, onSaved }: Readonly<{ site: Rec | null; onClose: () => void; onSaved: (site: Rec) => void }>) {
  const { org } = useSite();
  const form = useSchemaForm(siteSchema, {
    defaultValues: formOf(site),
    onSubmit: async (all) => {
      const off = COLLECTIONS.filter(([c]) => !all.collections.includes(c)).map(([, , key]) => key);
      const values = Object.fromEntries(Object.entries(all).filter(([key]) => !off.includes(key)));
      onSaved(site ? await updateRecord(org, 'sites', site, values) : await createRecord(org, 'sites', values));
    },
  });
  const [name, key, collections] = form.watch(['name', 'key', 'collections']);
  return (
    <FormDialog title={site ? `${txt(site, 'name')} settings` : 'New site'} onClose={onClose} maxWidth="md" form={form}>
      <Row>
        <FormText name="name" label="Name" required onChange={(v) => {
          if (!site && (!key || key === slugify(name))) form.setValue('key', slugify(v), { shouldValidate: !!form.errors.key });
        }} />
        <FormText name="key" label="Key" hint="Used in the site's API address" required disabled={!!site && SLUG.test(txt(site, 'key'))} />
      </Row>
      <MoreFields title={t('Web address and status')}>
        <Stack spacing={2.5}>
          <FormText name="domains" label="Domains" hint="example.com, www.example.com. A domain belongs to one site." />
          <FormSwitch name="active" label="Site is live" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Collections')}>
        <Stack spacing={2.5}>
          {COLLECTIONS.map(([c, label, path]) => (
            <Stack key={c} direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
              <FormControlLabel sx={{ minWidth: 170 }} label={label} control={<Checkbox checked={collections.includes(c)} onChange={(e) => form.setValue('collections', e.target.checked ? [...collections, c] : collections.filter((x) => x !== c))} />} />
              {collections.includes(c) && <div style={{ flex: '1 1 180px' }}><FormText name={path} label={`${label} address`} /></div>}
            </Stack>
          ))}
        </Stack>
      </MoreFields>
      {site && (
        <MoreFields title={t('Header and footer')}>
          <Chrome site={site} />
        </MoreFields>
      )}
      <MoreFields title={t('Languages')}>
        <Stack spacing={2.5}>
          <Typography variant="body2" color="text.secondary">Every page also opens in each language, at an address like /de-at. Visitors choose at the end of the page.</Typography>
          <Row>
            <FormText name="language" label="Written in" hint="A short code like en or hi. Empty is English." />
            <FormText name="markets" label="Also shown in" hint="hi, de-at, ar" />
          </Row>
          <FormSwitch name="autoTranslate" label="Let AI translate new texts by itself (uses AI credit)" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Search and shared links')}>
        <Stack spacing={2.5}>
          <Typography variant="body2" color="text.secondary">What a page shows when it has no words or picture of its own.</Typography>
          <Row><FormText name="seoTitle" label="SEO title" /><FormText name="seoDescription" label="SEO description" /></Row>
          <ShareFields />
          <FormImage name="faviconUrl" label="Favicon address" />
          <Row>
            <FormSelect name="twitterCard" label="Card on X" options={choices(CARDS)} none="Small picture (default)" />
            <FormText name="keywords" label="Keywords" />
          </Row>
          <FormText name="jsonLd" label="Structured data (JSON-LD)" multiline minRows={3} slotProps={MONO} />
          <FormSwitch name="hideFromSearch" label="Hide the whole site from search engines" />
          <FormText name="blockedPaths" label="Paths search engines should skip" hint="/thank-you, /internal" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

/** How links to the site or a page look where they are shared. */
export const ShareFields = () => (
  <>
    <Row><FormText name="ogTitle" label="Share title" /><FormText name="ogDescription" label="Share description" /></Row>
    <FormImage name="ogImageUrl" label="Share image" help="1200 × 630 works best" />
  </>
);

/** The components every page of the site starts and ends with. */
function Chrome({ site }: Readonly<{ site: Rec }>) {
  const components = useRecords('fragments', { site: site.id });
  const choice = (kind: 'header' | 'footer', label: string, help: string, problem?: string) => {
    const options = (components.data ?? []).filter((c) => txt(c, 'kind') === kind).map((c) => [c.id, txt(c, 'name')] as const);
    return (
      <FormField<string> name={`${kind}Fragment`}>
        {/* Until the list is here the chosen one has no name to show. */}
        {({ value, onChange, error }) => <Choice label={label} value={options.some(([id]) => id === value) ? value : ''} onChange={onChange} options={options} allowEmpty="None" error={error ?? problem} help={help} />}
      </FormField>
    );
  };
  return (
    <Row>
      {choice('header', 'Header', 'On top of every page', components.error?.message)}
      {choice('footer', 'Footer', 'At the end of every page')}
    </Row>
  );
}
