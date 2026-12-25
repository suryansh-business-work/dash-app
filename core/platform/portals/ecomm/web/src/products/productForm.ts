/** What a person types for a product, its rules, and the product the server is sent. */
import { recordSchema, rules, y, type Field, type FileValue, type Module, type PortalRecord } from '@dashapp/platform-ui';
import { isAmount, isCount, linesOf, numbersOf, type Pair, type Product, type Texts } from '../api.ts';
import { count, fits } from '../checks.ts';
import { formValues, type Values } from '../values.ts';

/** The plain fields of the form, card by card. */
export const CARDS: Array<[string, string[]]> = [
  ['Basics', ['name', 'slug', 'status', 'productType', 'category', 'brand', 'tags', 'badge', 'featured']],
  ['Photos', ['images', 'video', 'videoFile']],
  ['Texts', ['shortDescription', 'description']],
  ['Stock and tax', ['trackStock', 'allowBackorder', 'lowStockAt', 'returnable', 'noCod', 'taxRate', 'taxCode']],
  ['Search engines', ['seoTitle', 'seoDescription']],
];

export type VariantForm = {
  id: string | null; options: string[]; sku: string; barcode: string; price: string; compareAtPrice: string; cost: string; weight: string; length: string; width: string; height: string; image: string; active: boolean; stock: string;
  batch: string; madeOn: string; expiresOn: string; least: string; most: string;
};
export type OptionForm = { name: string; values: string[] };
/** The module's plain fields stand beside these, under their own keys. */
export type ProductForm = {
  images: FileValue[]; options: OptionForm[]; variants: VariantForm[]; highlights: string; specifications: Pair[]; questions: Pair[]; howToUse: string; care: string;
  /** The chosen values by filter id. */
  facets: Record<string, string[]>;
  subscribe: { on: boolean; weeks: string; percent: string };
  warehouse: string;
};

export const fieldsOf = (module: Module): Field[] => CARDS.flatMap(([, keys]) => keys.map((key) => module.fields.find((f) => f.key === key)!));
export const fieldsOfCard = (module: Module, title: string): Field[] => CARDS.find(([name]) => name === title)![1].map((key) => module.fields.find((f) => f.key === key)!);

const typed = (n: unknown) => (n === null || n === undefined ? '' : String(n));
export const NEW_VARIANT: VariantForm = { id: null, options: [], sku: '', barcode: '', price: '', compareAtPrice: '', cost: '', weight: '', length: '', width: '', height: '', image: '', active: true, stock: '', batch: '', madeOn: '', expiresOn: '', least: '', most: '' };

/** A variant as the form holds it. `v`: of a product, or of a seller's request, which has only what they typed. */
export const variantForm = (v: Partial<Record<string, unknown>>): VariantForm => ({
  id: (v.id as string | undefined) ?? null, options: (v.options as string[] | undefined) ?? [], sku: typed(v.sku), barcode: typed(v.barcode), price: typed(v.price), compareAtPrice: typed(v.compareAtPrice), cost: typed(v.cost), weight: typed(v.weight),
  length: typed(v.length), width: typed(v.width), height: typed(v.height),
  image: typed(v.image), active: v.active !== false, stock: typed(v.stock), batch: typed(v.batch), madeOn: typed(v.madeOn), expiresOn: typed(v.expiresOn), least: typed(v.least), most: typed(v.most),
});

export function productForm(module: Module, product?: Product): ProductForm {
  return {
    ...formValues(fieldsOf(module), product?.record) as Values & { images: FileValue[] },
    options: product?.options ?? [],
    variants: product?.variants.map(variantForm) ?? [NEW_VARIANT],
    ...(product ? { ...product.content, highlights: product.content.highlights.join('\n') } : { highlights: '', specifications: [], questions: [], howToUse: '', care: '' }),
    facets: Object.fromEntries((product?.facets ?? []).map((f) => [f.filter, f.values])),
    subscribe: product ? { on: product.subscribe.on, weeks: product.subscribe.weeks.join(', '), percent: typed(product.subscribe.percent) } : { on: false, weeks: '', percent: '' },
    warehouse: product?.warehouse ?? '',
  };
}

/** Every combination of the options, in order: `[['S','Red'], ['S','Blue'], …]`. */
const combinations = (options: OptionForm[]): string[][] =>
  options.reduce<string[][]>((all, option) => all.flatMap((row) => option.values.map((value) => [...row, value])), [[]]);

/**
 * One variant for each combination. Those that exist keep everything they have; a new one starts with the first
 * variant's prices and parcel. A product that had no options gives what it had to its first combination.
 */
export function withOptions(options: OptionForm[], variants: VariantForm[]): VariantForm[] {
  const usable = options.filter((o) => o.values.length > 0);
  const first = variants[0] ?? NEW_VARIANT;
  const single = variants.length === 1 && first.options.length !== usable.length;
  return combinations(usable).map((row, i) => {
    const known = variants.find((v) => v.options.length === row.length && v.options.every((value, at) => value === row[at]));
    if (known) return known;
    if (single && i === 0) return { ...first, options: row };
    const { price, compareAtPrice, cost, weight, length, width, height } = first;
    return { ...NEW_VARIANT, options: row, price, compareAtPrice, cost, weight, length, width, height };
  });
}

/** The AI's texts as the form holds them; what it left empty is not among them. */
export function writtenTexts({ highlights, ...texts }: Texts): Array<[string, string | Pair[]]> {
  return Object.entries({ ...texts, highlights: highlights.join('\n') }).filter(([, value]) => value.length > 0);
}

/** The values a filter offers. */
export const choicesOf = (filter: PortalRecord): string[] => (filter.values.choices ?? []) as string[];

const price = () => fits(isAmount, 'Enter a price such as 120 or 99.50.');
const side = () => count('Enter whole centimetres.');
const pairs = () => y.array(y.object({ name: rules.text(), value: rules.text(2000) })).defined();

const variantSchema = y.object({
  id: y.string().nullable().defined(), options: y.array(y.string().defined()).defined(), sku: rules.text(), barcode: rules.text(), batch: rules.text(), image: rules.text(), active: y.boolean().defined(),
  price: price().required('Enter a price such as 120 or 99.50.'), compareAtPrice: price(), cost: price(),
  weight: count('Enter whole grams.'), length: side(), width: side(), height: side(), stock: count(), least: count(),
  most: count().test('range', 'Not below the fewest.', (value, { parent }) => !value || Number(value) >= Number(parent.least)),
  madeOn: rules.day(), expiresOn: rules.day().test('after', 'Not before the day it was made.', (value, { parent }) => !value || value >= parent.madeOn),
});

/** The kinds a product comes in, and what each of them costs and holds. */
export const kindsSchema = y.object({
  options: y.array(y.object({ name: rules.text(40).required('Name the option.'), values: y.array(y.string().defined()).min(1, 'Add at least one value.').defined() })).defined(),
  variants: y.array(variantSchema).defined(),
});
const ownSchema = kindsSchema.concat(y.object({
  highlights: rules.text(5000), specifications: pairs(), questions: pairs(), howToUse: rules.text(20_000), care: rules.text(20_000),
  facets: y.mixed<Record<string, string[]>>().defined(),
  subscribe: y.object({ on: y.boolean().defined(), weeks: fits((text) => numbersOf(text).every(isCount), 'Enter whole numbers, such as 2, 4, 8.'), percent: count() }),
  warehouse: y.string().defined(),
}));
type Own = ReturnType<typeof ownSchema.validateSync>;
export const productSchema = (module: Module) => recordSchema(fieldsOf(module)).concat(ownSchema) as unknown as typeof ownSchema;

const number = (text: string) => (text ? Number(text) : null);
/** A variant as the server takes it. `photos`: the ids of the product's photos, one of which may be the variant's. */
export const variantInput = (v: Own['variants'][number], photos: readonly string[]) => ({
  ...(v.id ? { id: v.id } : { stock: Number(v.stock) }),
  options: v.options, sku: v.sku, barcode: v.barcode, price: v.price, compareAtPrice: v.compareAtPrice || null, cost: v.cost || null,
  weight: number(v.weight), length: number(v.length), width: number(v.width), height: number(v.height), image: photos.includes(v.image) ? v.image : null, active: v.active,
  batch: v.batch, madeOn: v.madeOn || null, expiresOn: v.expiresOn || null, least: number(v.least), most: number(v.most),
});

/**
 * The product as the server takes it, from what its rules made of the form. `version`: of the product that is changed.
 * `filters`: the shop's filters; until they are loaded the product keeps what it has of them.
 */
export function productInput(checked: Own, version?: number, filters?: readonly PortalRecord[]): Record<string, unknown> {
  const { options, variants, highlights, specifications, questions, howToUse, care, facets, subscribe, warehouse, ...values } = checked as Own & { images: FileValue[] | null };
  const photos = (values.images ?? []).map((photo) => photo.id);
  // A value that left its filter leaves the product with the next save.
  const kept = filters?.map((f) => ({ filter: f.id, values: (facets[f.id] ?? []).filter((v) => choicesOf(f).includes(v)) })).filter((f) => f.values.length);
  return {
    ...(version === undefined ? {} : { version }),
    values, options, warehouse,
    variants: variants.map((v) => variantInput(v, photos)),
    content: { highlights: linesOf(highlights), specifications, questions, howToUse, care },
    subscribe: { on: subscribe.on, weeks: numbersOf(subscribe.weeks).map(Number), percent: number(subscribe.percent) },
    ...(kept ? { facets: kept } : {}),
  };
}
