/** One section of a shop page: what it shows, its words and links, and when. The server checks it before it joins the page. */
import { FormDateTime, FormDialog, FormRows, FormSelect, FormSwitch, FormText, request, useSchemaForm, type AnyForm, MoreFields, t } from '@dashapp/platform-ui';
import Typography from '@mui/material/Typography';
import Stack from '@mui/material/Stack';
import { fitted } from '../checks.ts';
import { FormRecords, Row, useShop } from '../common.tsx';
import type { SectionKind, ShownItem } from '../store/api.ts';
import { ICONS } from '../store/Sections.tsx';
import { FormLink, FormPicture } from './fields.tsx';
import { formOf, KIND_OPTIONS, KINDS, NO_ITEM, schema, sectionOf, SOURCES, withItems, type Section } from './shape.ts';

const SOURCE_OPTIONS = Object.entries(SOURCES).map(([value, label]) => ({ value, label }));
const ICON_OPTIONS = Object.entries(ICONS).map(([value, { label }]) => ({ value, label }));
const LOOKS = [{ value: 'grid', label: 'In a grid' }, { value: 'row', label: 'Small, in one line' }];
const ONE: Partial<Record<SectionKind, string>> = { slider: 'Slide', banners: 'Banner', points: 'Reason' };

function Items({ kind }: Readonly<{ kind: SectionKind }>) {
  const one = ONE[kind]!;
  const drawn = kind === 'points';
  return (
    <FormRows<ShownItem> name="items" label={one} addLabel={`Add a ${one.toLowerCase()}`} newRow={() => ({ ...NO_ITEM, icon: drawn ? 'star' : '' })} min={1} max={12} reorderable>
      {(nameOf) => (
        <>
          <Row>
            <FormText name={nameOf('title')} label="Title" size="small" />
            {drawn ? <FormSelect name={nameOf('icon')} label="Drawing" size="small" options={ICON_OPTIONS} /> : <FormText name={nameOf('eyebrow')} label="A few words over the title" size="small" />}
          </Row>
          <FormText name={nameOf('text')} label="Text" size="small" multiline />
          {!drawn && (
            <Row>
              <FormPicture name={nameOf('picture')} label="Picture" hint={kind === 'slider' ? 'Wide, such as 1800 x 600.' : 'Such as 800 x 450.'} />
              <FormPicture name={nameOf('phonePicture')} label="Picture for phones" hint={kind === 'slider' ? 'Upright, such as 800 x 1000. Left out, the other one is cut.' : 'Left out, the same one.'} />
            </Row>
          )}
          <Row>
            <FormLink name={nameOf('link')} label="Leads to" />
            {!drawn && <FormText name={nameOf('button')} label="Words on the link" size="small" hint="Left empty: Have a look." />}
          </Row>
        </>
      )}
    </FormRows>
  );
}

function Products({ form }: Readonly<{ form: AnyForm }>) {
  const source = form.watch('source') as string;
  return (
    <>
      <FormSelect name="source" label="Which products" size="small" options={SOURCE_OPTIONS} />
      {source === 'collection' && <FormRecords name="collection" module="collections" label="Collection" />}
      {source === 'category' && <FormRecords name="category" module="categories" label="Category" hint="With the categories below it." />}
      {source === 'chosen' && <FormRecords name="products" module="products" label="Products" hint="In this order. Shoppers see only those on sale." />}
    </>
  );
}

/** `onDone` gets the section and the names of what was chosen in it. */
export function SectionDialog({ start, names, isNew, onDone, onClose }: Readonly<{
  start: Section; names: Record<string, string>; isNew: boolean; onDone: (next: Section, names: Record<string, string>) => void; onClose: () => void;
}>) {
  const { api } = useShop();
  const form = useSchemaForm(schema, {
    defaultValues: formOf(start, names),
    onSubmit: async (values) => {
      const next = sectionOf(start.id, values);
      const check = request(`${api}/sections/home/preview`, { method: 'POST', body: { version: 0, sections: [next] } });
      await fitted(check, (key, message) => [key.replace('sections.0.', ''), message]);
      const chosen = [...values.collection, ...values.category, ...values.groups, ...values.products];
      onDone(next, Object.fromEntries(chosen.map((n) => [n.id, n.name])));
      onClose();
    },
  });
  const kind = form.watch('kind');
  // Slides, banners and reasons begin with one that is open.
  const switched = (next: string) => {
    if (withItems(next as SectionKind) && !form.getValues('items').length) form.setValue('items', [{ ...NO_ITEM, icon: next === 'points' ? 'star' : '' }]);
  };
  const groups = kind === 'categories' || kind === 'brands';
  const words = kind !== 'slider';
  return (
    <FormDialog title={isNew ? 'Add a section' : 'Change the section'} submitLabel={isNew ? 'Add it' : 'Take it over'} form={form} onClose={onClose} maxWidth="md"
      description="Shoppers see it once you save the page.">
      <FormSelect name="kind" label="What it shows" size="small" options={KIND_OPTIONS} hint={KINDS[kind].hint} onChange={switched} />
      <FormText name="title" label={words ? 'Title' : 'Name of the slides'} size="small" hint={words ? undefined : 'Only screen readers say it.'} />
      {words && <FormText name="text" label={kind === 'text' ? 'Text' : 'Text under the title'} size="small" multiline minRows={kind === 'text' ? 6 : 1} hint={kind === 'text' ? 'An empty line starts a paragraph, "# " a heading, "- " a list item.' : undefined} />}
      {withItems(kind) && <Items kind={kind} />}
      {kind === 'products' && <Products form={form} />}
      {groups && <FormRecords name="groups" module={kind} label={KINDS[kind].label} hint="In this order. Left empty, all of them." />}
      <MoreFields title={t('Layout and link')}>
        <Stack spacing={2.5}>
          {(kind === 'products' || kind === 'sale') && <FormText name="most" label="How many products" size="small" hint="1 to 24." />}
          {(groups || kind === 'banners') && <FormSelect name="look" label="How it stands" size="small" options={LOOKS} />}
          {words && (
            <Row>
              <FormLink name="link" label="The title leads to" hint={kind === 'products' || kind === 'sale' ? 'Left empty, to all of these products.' : undefined} />
              <FormText name="button" label="Words on that link" size="small" hint="Left empty: See all." />
            </Row>
          )}
        </Stack>
      </MoreFields>
      <MoreFields title={t('When it shows')}>
        <Stack spacing={2.5}>
          <FormSwitch name="active" label="Show it" />
          <Row>
            <FormDateTime name="from" label="From" size="small" />
            <FormDateTime name="until" label="Until" size="small" hint={kind === 'sale' ? 'The section counts down to it.' : undefined} />
          </Row>
          <Typography variant="caption" color="text.secondary">Left empty, it shows always. Times are in your own time zone.</Typography>
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
