/** What a seller asks the shop for: a new product, or a change to one of theirs, with its photos, sizes and parcel. */
import { Card, FormDialog, FormFile, FormSelect, FormSwitch, FormText, notifySuccess, rules, useApi, useSchemaForm, y, type FileValue, MoreFields, t } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { Row, useShop } from '../common.tsx';
import { fitted } from '../checks.ts';
import { Kinds, useKinds } from '../products/ProductEditor.tsx';
import { kindsSchema, NEW_VARIANT, variantForm, variantInput, type OptionForm } from '../products/productForm.ts';
import { send } from './parts.tsx';
import type { Lookups, Request } from './types.ts';

export type SellerFull = { record: { values: Record<string, unknown> }; options: OptionForm[]; variants: Array<Record<string, unknown>>; warehouse: string };

const schema = y.object({
  name: rules.text().required('Name the product.'), shortDescription: rules.text(), description: rules.text(), category: rules.text(), brand: rules.text(), returnable: y.boolean().defined(),
  images: y.array(y.mixed<FileValue>().required()).max(12, 'Add at most 12 photos.').defined(), warehouse: rules.text(),
}).concat(kindsSchema);
/** The server names a value of the request by its place in it; the form has the texts flat. */
const inRequest = (key: string, message: string): [string, string] => [key.replace(/^values\./, ''), message];
const idOf = (ref: unknown) => (typeof ref === 'string' ? ref : (ref as { id: string } | null | undefined)?.id ?? '');
const words = (value: unknown) => String(value ?? '');

/** `product`: the one to change; none: a new one. `again`: the request to send again, which the shop gave back. */
export function ProductDialog({ product, again, onSent, onClose }: Readonly<{ product?: string; again?: Request; onSent: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const lookups = useApi<Lookups>(`${api}/seller/lookups`);
  const current = useApi<SellerFull>(product ? `${api}/seller/products/${product}` : null);
  if (!lookups.data || (product && !current.data)) return null;
  return <RequestForm lookups={lookups.data} current={current.data} again={again} product={product} onSent={onSent} onClose={onClose} />;
}

function RequestForm({ lookups, current, again, product, onSent, onClose }: Readonly<{ lookups: Lookups; current: SellerFull | null; again?: Request; product?: string; onSent: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const values = { ...current?.record.values, ...again?.input.values };
  // What was asked for stands over what the product has, such as its stock.
  const kinds = again?.input.variants.map((v) => ({ ...current?.variants.find((c) => c.id === v.id), ...v })) ?? current?.variants;
  const form = useSchemaForm(schema, {
    defaultValues: {
      name: words(values.name), shortDescription: words(values.shortDescription), description: words(values.description), category: idOf(values.category), brand: idOf(values.brand), returnable: values.returnable !== false,
      images: (values.images as FileValue[] | null | undefined) ?? [], warehouse: words(again?.input.warehouse ?? current?.warehouse),
      options: again?.input.options ?? current?.options ?? [], variants: kinds?.map(variantForm) ?? [NEW_VARIANT],
    },
    onSubmit: async ({ options, variants, warehouse, category, brand, images, ...rest }) => {
      const photos = images.map((i) => i.id);
      const input = {
        values: { ...rest, images: photos, ...(category ? { category } : {}), ...(brand ? { brand } : {}) }, options, variants: variants.map((v) => variantInput(v, photos)), ...(warehouse ? { warehouse } : {}),
      };
      await fitted(send(again ? `${api}/seller/listings/${again.id}` : `${api}/seller/listings`, again ? { input } : { product, input }, again ? 'PUT' : 'POST'), inRequest);
      notifySuccess('Sent. The shop will look at it.');
      onSent();
      onClose();
    },
  });
  useKinds(form);
  const named = (items: Array<{ id: string; name: string }>) => items.map((i) => ({ value: i.id, label: i.name }));
  return (
    <FormDialog title={product ? 'Ask for a change' : 'Ask for a new product'} submitLabel="Send to the shop" form={form} onClose={onClose} maxWidth="md"
      description="Nothing changes in the shop until the shop approves it.">
      <FormText name="name" label="Name" size="small" required />
      <Kinds values={form.watch()} seller />
      <MoreFields title={t('Description and photos')}>
        <Stack spacing={2.5}>
          <FormText name="shortDescription" label="Short description" size="small" />
          <FormText name="description" label="Description" size="small" multiline minRows={3} />
          <Card title="Photos"><FormFile name="images" label="Photos" accept={['image/*']} maxSizeMb={8} multiple hint="The first photo is the cover." /></Card>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Category and shipping')}>
        <Stack spacing={2.5}>
          <Row>
            <FormSelect name="category" label="Category" size="small" options={named(lookups.categories)} none="None" />
            <FormSelect name="brand" label="Brand" size="small" options={named(lookups.brands)} none="None" />
          </Row>
          {lookups.places.length > 0 && <FormSelect name="warehouse" label="Ships from" size="small" options={named(lookups.places)} none="Your only place" />}
          <FormSwitch name="returnable" label="Can be returned" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
