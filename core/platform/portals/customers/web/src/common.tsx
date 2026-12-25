/** What the pages of the Customers portal share: finding a customer, how a status looks, and the module lists beside a page. */
import { ModuleSection, RecordChoice, usePortal, type Field, type Tone } from '@dashapp/platform-ui';

export const CUSTOMER: Field = { key: 'customer', label: 'Customer', type: 'ref', required: true, module: 'customers', help: 'Type a name or a phone number.' };

const TONES: Readonly<Record<string, Tone>> = { ready: 'info', used: 'good', cancelled: 'bad', ended: 'warn', new: 'warn', answered: 'good', active: 'good' };

/** A record's choice as a coloured label. */
export const Choice = (props: Readonly<{ module: string; field?: string; value: unknown }>) => <RecordChoice tones={TONES} {...props} />;

/** What a value says, or a dash. */
export const text = (v: unknown): string => String(v ?? '') || '—';

/** Every record of a module, with its filters and forms. */
export function Everything({ module, title }: Readonly<{ module: string; title: string }>) {
  return <ModuleSection module={usePortal().definition.modules.find((m) => m.id === module)!} title={title} />;
}
