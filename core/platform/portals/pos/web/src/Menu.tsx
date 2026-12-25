/** The menu: items by category with a photo, sizes, extras, a kitchen station and serving hours; on the table menu or not. */
import {
  fileUrl, FormDialog, FormFile, FormMoney, FormSelect, FormSwitch, FormText, listQuery, moduleApi, notifySuccess, recordApi, request, rules, StatusChip, useApi, useChoices, usePortal, useSchemaForm, withQuery, y, type FileValue, type InferType, type PortalRecord, type RecordPage, MoreFields, t,
} from '@dashapp/platform-ui';
import Avatar from '@mui/material/Avatar';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { DietMark, Line, Lines, Loaded, money, named, Page, send, Side, useDesk } from './common.tsx';
import { choicesProblem, CLOCK } from './food.ts';

const listed = (label: string) => y.string().trim().max(2000).default('').test(label, (v, ctx) => {
  const problem = choicesProblem(v);
  return problem ? ctx.createError({ message: problem }) : true;
});
const clock = y.string().trim().matches(CLOCK, 'Use a time like 07:30.').default('');

export const menuItemSchema = y.object({
  name: rules.text(200).required('Name the item.'),
  price: rules.money().typeError('Enter a number').min(0, 'Use 0 or more').required('Enter the price.'),
  category: y.string().default(''),
  diet: y.string().default(''),
  station: y.string().default(''),
  description: rules.text(500),
  variants: listed('sizes'),
  modifiers: listed('extras'),
  availableFrom: clock,
  availableTo: clock,
  onMenu: y.boolean().default(true),
  photo: y.array().default([]),
});

const values = (r?: PortalRecord) => {
  const v = r?.values ?? {};
  const text = (key: string) => String(v[key] ?? '');
  return {
    name: text('name'), price: r ? String(v.price) : '', category: text('category'), diet: text('diet'), station: text('station'), description: text('description'),
    variants: text('variants'), modifiers: text('modifiers'), availableFrom: text('availableFrom'), availableTo: text('availableTo'),
    onMenu: r ? v.onMenu === true : true, photo: (Array.isArray(v.photo) ? v.photo : [v.photo].filter(Boolean)) as FileValue[],
  };
};

function ItemDialog({ item, onClose, done }: Readonly<{ item?: PortalRecord; onClose: () => void; done: () => void }>) {
  const { org } = usePortal();
  const categories = useChoices('items', 'category').options;
  const stations = useChoices('items', 'station').options;
  const diets = useChoices('items', 'diet').options;
  const form = useSchemaForm(menuItemSchema, {
    defaultValues: values(item),
    onSubmit: async (v: InferType<typeof menuItemSchema>) => {
      const set = { ...v, photo: v.photo[0] ?? null };
      if (item) await request(recordApi(org.slug, 'items', item.id), { method: 'PUT', body: { values: { ...item.values, ...set }, version: item.version } });
      else await request(moduleApi(org.slug, 'items'), { method: 'POST', body: { values: { ...set, active: true } } });
      notifySuccess('Saved.');
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title={item ? `Edit ${String(item.values.name)}` : 'New menu item'} submitLabel="Save" onClose={onClose}>
      <Side>
        <FormText name="name" label="Name" required />
        <FormMoney name="price" label="Price" required />
        <FormSelect name="category" label="Category" options={categories} />
      </Side>
      <MoreFields title={t('Details')} defaultExpanded={Boolean(item)}>
        <Stack spacing={2}>
          <Side>
            <FormSelect name="diet" label="Diet" options={diets} hint="Guests see the mark on the menu" />
            <FormSelect name="station" label="Made at" options={stations} hint="The kitchen screen that gets it" />
          </Side>
          <FormText name="description" label="Description" multiline minRows={2} />
          <FormFile name="photo" label="Photo" accept={['image/*']} maxSizeMb={5} />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Choices for the guest')} defaultExpanded={Boolean(item?.values.variants || item?.values.modifiers)}>
        <Stack spacing={2}>
          <Side>
            <FormText name="variants" label="Sizes" multiline minRows={2} hint="One a line, with the price it adds: Large | 40" />
            <FormText name="modifiers" label="Extras" multiline minRows={2} hint="One a line, with the price it adds: Cheese | 25" />
          </Side>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Table menu')}>
        <Stack spacing={2}>
          <Side>
            <FormText name="availableFrom" label="Served from" hint="A time like 07:30; empty for all day" />
            <FormText name="availableTo" label="Served until" hint="A time like 11:00" />
          </Side>
          <FormSwitch name="onMenu" label="On the table menu" hint="Guests see it on the table QR" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

export function MenuPage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const categories = useChoices('items', 'category').options;
  const stations = useChoices('items', 'station').options;
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const list = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'items'), listQuery({ filters: {}, pageSize: 100, sort: { field: 'name', dir: 'asc' } })));
  const flip = async (r: PortalRecord) => {
    await request(recordApi(org.slug, 'items', r.id), { method: 'PUT', body: { values: { ...r.values, onMenu: r.values.onMenu !== true }, version: r.version } });
    list.reload();
  };
  const stock = async (r: PortalRecord) => {
    await send('POST', desk.url(`items/${r.id}/sold-out`), { soldOut: r.values.soldOut !== true });
    list.reload();
  };
  return (
    <Page title={title} description="What guests can order at the tables, by category. Sizes and extras add to the price.">
      {desk.boss && <Button onClick={() => setEditing('new')}>New menu item</Button>}
      <Loaded state={list}>
        {(page) => (
          <Stack spacing={2}>
            {[...new Set(page.items.map((r) => String(r.values.category ?? '')))].map((category) => (
              <Lines key={category} title={category ? named(categories, category) : 'No category'} empty="">
                {page.items.filter((r) => String(r.values.category ?? '') === category).map((r) => {
                  const v = r.values;
                  const photo = values(r).photo[0];
                  const hours = v.availableFrom || v.availableTo ? ` · ${String(v.availableFrom || '00:00')}–${String(v.availableTo || '24:00')}` : '';
                  return (
                    <Line
                      key={r.id}
                      main={<Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>{photo && <Avatar variant="rounded" alt={String(v.name)} src={fileUrl(org.slug, photo.id)} />}<DietMark diet={String(v.diet ?? '')} /><span>{String(v.name)}</span></Stack>}
                      detail={`${money(Number(v.price))}${v.station ? ` · ${named(stations, String(v.station))}` : ''}${hours}`}
                      end={(
                        <>
                          <StatusChip label={v.onMenu === true ? 'On the menu' : 'Not on the menu'} tone={v.onMenu === true ? 'good' : 'neutral'} />
                          {v.soldOut === true && <StatusChip label="Sold out" tone="bad" />}
                          <Button onClick={() => void stock(r)}>{v.soldOut === true ? 'Back in stock' : 'Sold out'}</Button>
                          {desk.boss && <Button onClick={() => void flip(r)}>{v.onMenu === true ? 'Take off' : 'Put on'}</Button>}
                          {desk.boss && <Button onClick={() => setEditing(r)}>Edit</Button>}
                        </>
                      )}
                    />
                  );
                })}
              </Lines>
            ))}
            {page.items.length === 0 && <Lines title="Menu" empty="Nothing is on the menu yet.">{[]}</Lines>}
          </Stack>
        )}
      </Loaded>
      {editing && <ItemDialog item={editing === 'new' ? undefined : editing} onClose={() => setEditing(null)} done={list.reload} />}
    </Page>
  );
}
