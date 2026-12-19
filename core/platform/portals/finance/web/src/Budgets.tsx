/** Budgets: what each department may spend, and what is spent. */
import { Log } from './common.tsx';

export const Budgets = ({ title }: Readonly<{ title: string }>) => <Log module="budgets" title={title} level={1} />;
