/** The product form: texts, photos, options and their variants, stock rules, tax and search engine texts. */
import { Card, Form, FormDate, FormField, FormRecordInput, FormRows, FormSubmit, FormSwitch, FormText, listQuery, moduleApi, moneyLabel, notifySuccess, request, SectionHeader, useApi, usePortal, useSchemaForm, withQuery, type AnyForm, type Field as FieldDef, type Module, type PortalRecord, type RecordPage } from '@dashapp/platform-ui';
import AutoAwesome from '@mui/icons-material/AutoAwesome';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useMemo, useRef, useState } from 'react';
import { text, type Product, type Texts } from '../api.ts';
import { AskDialog, Choice, Loaded, Row, useShop } from '../common.tsx';
import { FormWarehouse } from '../shipping/warehouses.tsx';
import { PARCEL } from './ManyProducts.tsx';
import { choicesOf, fieldsOfCard, productForm, productInput, productSchema, withOptions, writtenTexts, type ProductForm, type VariantForm } from './productForm.ts';

const WIDE = ['images', 'videoFile', 'description', 'shortDescription', 'seoDescription'];
const VALUES: FieldDef = { key: 'values', label: 'Values', type: 'tags', required: true, help: 'Type one and press Enter, such as S, M, L.' };

type Part = readonly [key: string, label: string, hint?: string];
const PRICES: Part[] = [['price', 'Price ({currency})'], ['compareAtPrice', 'Old price ({currency})', 'Shown crossed out.'], ['cost', 'Cost ({currency})', 'What the shop pays.'], ['sku', 'SKU', 'Left empty, one is made.'], ['barcode', 'Barcode']];
const LIMITS: Part[] = [['least', 'Fewest in an order', 'Left empty, one.'], ['most', 'Most in an order', 'Left empty, as Shop settings say.'], ['batch', 'Batch number']];

/** What a seller is not asked for. */
const SELLER_LEAVES = ['cost', 'barcode'];

/** One kind of the product. `seller`: in the request of a seller, who is asked less. */
function Variant({ index, variant, photos, seller }: Readonly<{ index: number; variant: VariantForm; photos: Array<{ value: string; label: string }>; seller?: boolean }>) {
  const at = (key: string) => `variants.${index}.${key}`;
  const name = variant.options.join(' / ') || 'This product';
  const part = ([key, label, hint]: Part) => <FormText key={key} name={at(key)} label={moneyLabel(label)} hint={hint} required={key === 'price'} size="small" />;
  return (
    <Paper variant="outlined" role="group" aria-label={name} sx={{ p: 1.25 }}>
      <Stack direction="row" sx={{ alignItems: 'center', mb: 1 }}>
        <Typography variant="subtitle2" sx={{ flexGrow: 1 }}>{name}</Typography>
        <FormSwitch name={at('active')} label="On sale" />
      </Stack>
      <Row columns={4}>
        {PRICES.filter(([key]) => !seller || !SELLER_LEAVES.includes(key)).map(part)}
        <FormText name={at('stock')} label="In stock" size="small" disabled={!!variant.id} hint={variant.id ? (seller ? 'You change it without asking.' : 'Change it under Stock.') : undefined} />
        {photos.length > 0 && (
          <FormField<string> name={at('image')}>
            {({ value, onChange }) => <Choice label="Photo" value={photos.some((p) => p.value === value) ? value : ''} onChange={onChange} options={photos} empty="The first one" />}
          </FormField>
        )}
        {PARCEL.map(part)}
        {!seller && LIMITS.map(part)}
        {!seller && <FormDate name={at('madeOn')} label="Made on" size="small" />}
        {!seller && <FormDate name={at('expiresOn')} label="Keeps until" size="small" hint="After this day it cannot be ordered." />}
      </Row>
    </Paper>
  );
}

type WithKinds = Pick<ProductForm, 'images' | 'options' | 'variants'>;

/** Keeps the variants of a form to the combinations of its options. */
export function useKinds({ getValues, setValue, watch }: AnyForm) {
  const kinds = JSON.stringify((watch('options') as WithKinds['options']).map((o) => o.values));
  const made = useRef(kinds);
  useEffect(() => {
    if (made.current === kinds) return;
    made.current = kinds;
    setValue('variants', withOptions(getValues('options'), getValues('variants')));
  }, [kinds, getValues, setValue]);
}

/** The options of a product and, for each combination of them, its price, stock and parcel. */
export function Kinds({ values, seller }: Readonly<{ values: WithKinds; seller?: boolean }>) {
  const { options, variants } = values;
  const photos = values.images.map((p) => ({ value: p.id, label: p.name }));
  return (
    <>
      <Card title="Options">
        <Stack spacing={1}>
          <Typography variant="body2" color="text.secondary">For a product that comes in sizes, colours or other kinds. Every combination becomes a variant below.</Typography>
          <FormRows name="options" label="Option" newRow={() => ({ name: '', values: [] })} max={3} addLabel="Add an option">
            {(nameOf) => <Row><FormText name={nameOf('name')} label="Name" size="small" hint="Such as Size or Colour." /><FormRecordInput name={nameOf('values')} field={VALUES} /></Row>}
          </FormRows>
        </Stack>
      </Card>
      <Card title={options.length ? `Variants (${variants.length})` : 'Price and stock'}>
        <Stack spacing={1}>{variants.map((v, i) => <Variant key={v.options.join('\n')} index={i} variant={v} photos={photos} seller={seller} />)}</Stack>
      </Card>
    </>
  );
}

function Pairs({ name, label, names }: Readonly<{ name: string; label: string; names: [string, string] }>) {
  return (
    <FormRows name={name} label={label} newRow={() => ({ name: '', value: '' })} max={40} reorderable addLabel={`Add a ${label.toLowerCase()}`}>
      {(nameOf) => <Row><FormText name={nameOf('name')} label={names[0]} size="small" /><FormText name={nameOf('value')} label={names[1]} size="small" multiline /></Row>}
    </FormRows>
  );
}

/** What the product has of the shop's filters, so shoppers find it when they narrow a list. */
function Filters({ filters }: Readonly<{ filters: PortalRecord[] }>) {
  return (
    <Card title="Filters">
      <Row>
        {filters.map((f) => <FormRecordInput key={f.id} name={`facets.${f.id}`} field={{ key: f.id, label: text(f, 'name'), type: 'multiselect', options: choicesOf(f).map((c) => ({ value: c, label: c })) }} />)}
      </Row>
    </Card>
  );
}

/** Asks what the AI should know, and puts what it writes into the form. Nothing is saved until the person saves. */
function Writer({ id, onTexts, onClose }: Readonly<{ id: string; onTexts: (texts: Texts) => void; onClose: () => void }>) {
  const { api } = useShop();
  return (
    <AskDialog title="Write with AI" submitLabel="Write" onClose={onClose}
      description="The AI writes the texts from what the product says now and what you add here. Check them before you save."
      asks={[{ key: 'notes', label: 'What should it know?', kind: 'long', help: 'Material, who it is for, the tone you want.' }]}
      onSubmit={async (values) => {
        onTexts(await request<Texts>(`${api}/products/${id}/describe`, { method: 'POST', body: values }));
        notifySuccess('The texts are in the form. Check them, then save.');
      }} />
  );
}

type EditorProps = Readonly<{ module: Module; product?: Product; onSaved: (id: string) => void; onCancel: () => void }>;

export function ProductEditor({ module, product, onSaved, onCancel }: EditorProps) {
  const { api, org } = useShop();
  const filters = useApi<RecordPage>(withQuery(moduleApi(org, 'filters'), listQuery({ pageSize: 100, sort: { field: 'position', dir: 'asc' } }))).data?.items;
  const record = product?.record;
  const [writing, setWriting] = useState(false);
  const schema = useMemo(() => productSchema(module), [module]);
  const form = useSchemaForm(schema, {
    defaultValues: productForm(module, product),
    onSubmit: async (checked) => {
      const saved = await request<Product>(`${api}/products${record ? `/${record.id}` : ''}`, { method: record ? 'PUT' : 'POST', body: productInput(checked, record?.version, filters) });
      notifySuccess(record ? 'The product was saved.' : 'The product was added.');
      onSaved(saved.record.id);
    },
  });
  const values = form.watch();
  const { setValue } = form;
  useKinds(form);

  const plain = (title: string) => (
    <Row>
      {fieldsOfCard(module, title).map((f) => (
        <Box key={f.key} sx={{ gridColumn: WIDE.includes(f.key) ? '1 / -1' : undefined }}><FormRecordInput field={f} module={module.id} link={record?.refs?.[f.key]} /></Box>
      ))}
    </Row>
  );

  // The dialog stands beside the form, not in it: its own submit must not save the product.
  return (
    <>
      <Form form={form} label="Product" spacing={1.5}>
        <SectionHeader title={record ? `Edit ${text(record, 'name')}` : 'New product'} description="What it is, what it costs and how it is sold."
          actions={record && <Button color="inherit" variant="outlined" startIcon={<AutoAwesome />} onClick={() => setWriting(true)}>Write with AI</Button>} />
        <Card title="Basics">{plain('Basics')}</Card>
        <Card title="Photos">{plain('Photos')}</Card>
        <Kinds values={values} />
        {!!filters?.length && <Filters filters={filters} />}
        <Card title="Stock and tax"><Stack spacing={1.5}>{plain('Stock and tax')}<FormWarehouse none="The main warehouse" /></Stack></Card>
        <Card title="Texts">
          <Stack spacing={1.5}>
            {plain('Texts')}
            <FormText name="highlights" label="Highlights" size="small" hint="One short point per line." multiline minRows={2} />
            <FormText name="howToUse" label="How to use it" size="small" multiline minRows={2} />
            <FormText name="care" label="Care" size="small" multiline minRows={2} />
            <Typography variant="subtitle2">Facts</Typography>
            <Pairs name="specifications" label="Fact" names={['Name', 'Value']} />
            <Typography variant="subtitle2">Questions and answers</Typography>
            <Pairs name="questions" label="Question" names={['Question', 'Answer']} />
          </Stack>
        </Card>
        <Card title="Subscribe and save">
          <Stack spacing={1.5}>
            <FormSwitch name="subscribe.on" label="Shoppers may get it again every few weeks" hint="Only while subscriptions are on in Shop settings." />
            {values.subscribe.on && (
              <Row>
                <FormText name="subscribe.weeks" label="How often (weeks)" size="small" hint="Such as 2, 4, 8. Left empty, as Shop settings say." />
                <FormText name="subscribe.percent" label="Subscribers pay less (%)" size="small" hint="Left empty, as Shop settings say." />
              </Row>
            )}
          </Stack>
        </Card>
        <Card title="Search engines">{plain('Search engines')}</Card>
        <Stack direction="row" spacing={1}>
          <FormSubmit>{record ? 'Save the product' : 'Add the product'}</FormSubmit>
          <Button color="inherit" onClick={onCancel} disabled={form.busy}>Cancel</Button>
        </Stack>
      </Form>
      {writing && <Writer id={record!.id} onTexts={(texts) => writtenTexts(texts).forEach(([key, value]) => setValue(key as 'care', value as string, { shouldDirty: true }))} onClose={() => setWriting(false)} />}
    </>
  );
}

/** The form of a product that exists, once it is loaded. */
export function EditProduct({ id, onSaved, onCancel }: Readonly<{ id: string; onSaved: (id: string) => void; onCancel: () => void }>) {
  const { api } = useShop();
  const module = usePortal().definition.modules.find((m) => m.id === 'products')!;
  const state = useApi<Product>(`${api}/products/${encodeURIComponent(id)}`);
  return <Loaded state={state}>{(product) => <ProductEditor module={module} product={product} onSaved={onSaved} onCancel={onCancel} />}</Loaded>;
}
