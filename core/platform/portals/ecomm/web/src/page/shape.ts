/** The sections of a shop page as staff arrange them: what the server keeps, what the form holds, and what a new page starts with. */
import { formatDateTime, rules, y } from '@dashapp/platform-ui';
import { count } from '../checks.ts';
import type { Named } from '../common.tsx';
import type { SectionKind, ShownItem } from '../store/api.ts';

export type Source = 'chosen' | 'collection' | 'category' | 'bestsellers' | 'new' | 'reduced' | 'featured';
export type Section = {
  id: string; kind: SectionKind; title: string; text: string; button: string; link: string; look: 'grid' | 'row'; items: ShownItem[]; source: Source;
  /** Record ids; no groups are all at the top. */
  collection: string; category: string; groups: string[]; products: string[]; most: number; active: boolean;
  /** Shown from and until, as ISO times. */
  from: string | null; until: string | null;
};
/** A page as `GET sections/{page}` answers it; `names` are those of the records its sections name. */
export type PageView = { page: string; version: number; sections: Section[]; by: string; at: string; names: Record<string, string> };

export const KINDS: Record<SectionKind, { label: string; hint: string }> = {
  slider: { label: 'Slides', hint: 'Large pictures with words over them, one after another.' },
  banners: { label: 'Banners', hint: 'Pictures side by side, each with a link.' },
  products: { label: 'Products', hint: 'Chosen ones, a collection, a category, or bestsellers and the like.' },
  sale: { label: 'Sale', hint: 'Reduced products by how much is off, with the time that is left.' },
  categories: { label: 'Categories', hint: 'With their pictures.' },
  brands: { label: 'Brands', hint: 'With their logos.' },
  points: { label: 'Reasons to buy', hint: 'Short points, each with a small drawing.' },
  text: { label: 'Text', hint: 'Plain text with headings and lists.' },
  delivery: { label: 'Free delivery', hint: 'From which amount on delivery is free. The shipping rates say it.' },
};
export const KIND_OPTIONS = Object.entries(KINDS).map(([value, { label }]) => ({ value, label }));
export const SOURCES: Record<Source, string> = {
  bestsellers: 'What sells best', new: 'The newest', reduced: 'What is reduced', featured: 'Featured products', collection: 'A collection', category: 'A category', chosen: 'Products chosen by hand',
};
/** The kinds that consist of pictures or points. */
export const withItems = (kind: SectionKind): boolean => kind === 'slider' || kind === 'banners' || kind === 'points';

export const NO_ITEM: ShownItem = { eyebrow: '', title: '', text: '', picture: null, phonePicture: null, icon: '', button: '', link: '' };
export const newId = (): string => crypto.randomUUID().replaceAll('-', '');
export const blank = (change: Partial<Section> = {}): Section => ({
  id: newId(), kind: 'products', title: '', text: '', button: '', link: '', look: 'grid', items: [], source: 'bestsellers', collection: '', category: '', groups: [], products: [], most: 8, active: true, from: null, until: null, ...change,
});
/** What most shops begin with. */
export const usual = (): Section[] => [
  blank({ kind: 'categories', title: 'Categories', look: 'row' }), blank({ title: 'Featured', source: 'featured' }), blank({ title: 'New', source: 'new' }),
  blank({ title: 'Reduced', source: 'reduced' }), blank({ title: 'Bestsellers' }),
];

/** Why shoppers do not see a section at `now`, or null. */
export function hiddenBy({ active, from, until }: Pick<Section, 'active' | 'from' | 'until'>, now = Date.now()): string | null {
  if (!active) return 'Turned off';
  if (from && Date.parse(from) > now) return `From ${formatDateTime(from)}`;
  if (until && Date.parse(until) <= now) return `Ended ${formatDateTime(until)}`;
  return null;
}

/* ---- The form ---- */

const picture = () => y.string().nullable().default(null);
export const schema = y.object({
  kind: y.string<SectionKind>().defined(), title: rules.text(120), text: rules.text(5000), button: rules.text(40), link: rules.text(500), look: y.string<'grid' | 'row'>().defined(),
  items: y.array(y.object({ eyebrow: rules.text(40), title: rules.text(120), text: rules.text(240), picture: picture(), phonePicture: picture(), icon: rules.text(), button: rules.text(40), link: rules.text(500) })).defined(),
  source: y.string<Source>().defined(), most: count().required('Enter a whole number from 1 to 24.'), active: y.boolean().defined(), from: rules.text(), until: rules.text(),
  collection: y.array(y.mixed<Named>().required()).max(1, 'Choose one.').defined(), category: y.array(y.mixed<Named>().required()).max(1, 'Choose one.').defined(),
  groups: y.array(y.mixed<Named>().required()).defined(), products: y.array(y.mixed<Named>().required()).defined(),
});

const pad = (n: number) => String(n).padStart(2, '0');
/** An ISO time as a date and time field shows it, and back. */
export function toLocal(iso: string | null): string {
  if (!iso) return '';
  const d = new Date(iso);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
export const fromLocal = (text: string): string | null => (text ? new Date(text).toISOString() : null);

export function formOf(s: Section, names: Record<string, string>) {
  const named = (ids: string[]): Named[] => ids.filter(Boolean).map((id) => ({ id, name: names[id] ?? 'Deleted' }));
  return {
    kind: s.kind, title: s.title, text: s.text, button: s.button, link: s.link, look: s.look, items: s.items.map((i) => ({ ...i })), source: s.source, most: String(s.most), active: s.active,
    from: toLocal(s.from), until: toLocal(s.until), collection: named([s.collection]), category: named([s.category]), groups: named(s.groups), products: named(s.products),
  };
}

/** The section the form describes; what its kind does not have is left empty. */
export function sectionOf(id: string, f: ReturnType<typeof formOf>): Section {
  const ids = (of: Named[], when: boolean) => (when ? of.map((n) => n.id) : []);
  const products = f.kind === 'products';
  return {
    id, kind: f.kind, title: f.title, text: f.text, button: f.button, link: f.link, look: f.look, items: withItems(f.kind) ? f.items : [], source: products ? f.source : 'bestsellers',
    collection: ids(f.collection, products && f.source === 'collection')[0] ?? '', category: ids(f.category, products && f.source === 'category')[0] ?? '',
    products: ids(f.products, products && f.source === 'chosen'), groups: ids(f.groups, f.kind === 'categories' || f.kind === 'brands'),
    most: Number(f.most), active: f.active, from: fromLocal(f.from), until: fromLocal(f.until),
  };
}
