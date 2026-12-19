import { Dashboard } from './Dashboards.tsx';
import type { DepartmentArea } from './api.ts';

const page = (area: DepartmentArea, description: string, empty: string) => function DepartmentPage({ title }: Readonly<{ title: string }>) {
  return <Dashboard title={title} area={area} description={description} empty={empty} told />;
};

/** Dashboards of what the other portals tell about single records: each is counted from when Analytics first heard of them. */
export const Payments = page(
  'payments',
  'Which payments fail, for what reason, and how many are won back by trying again. From the payments and failed payments in Finance.',
  'No payment was started in this period.',
);
export const Payouts = page(
  'payouts',
  'What was paid out, what still waits and what is past its due day, per person or company paid. From the payouts and withdrawals in Finance.',
  'Nothing was paid out or asked for in this period.',
);
export const Support = page(
  'support',
  'How fast tickets get their first reply and are solved, how people rate it, and how each agent does. From the tickets in Support.',
  'No ticket was opened in this period.',
);
export const People = page(
  'people',
  'Who joined and left, and how many of the team leave in a year, by department. Nobody is named. From the employees in HR.',
  'HR has told nothing about employees yet.',
);
export const Staff = page(
  'staff',
  'How much of their targets each department reached in the months of the period, and who reported in time. Nobody is named. From the targets in HR.',
  'No month with a target began in this period. Choose 30 days, or a month.',
);
export const Legal = page(
  'legal',
  'How many people accepted each policy in the wording it has now, and how many accepted only an older one. From the policies and acceptances in Legal.',
  'No policy asks for acceptance yet.',
);
export const Forms = page(
  'forms',
  'Of the people who opened a page with a form, how many sent it. Forms come from the website portal, page views from the tracking of your website: both are needed for the rate.',
  'No form was sent in this period.',
);
export const Links = page(
  'links',
  'Clicks, visits, goals and sales that came from your short links and coupons. Links, clicks and coupons come from Marketing, orders from the shop, visits from the tracking of your website.',
  'Nobody opened a link and no order used a coupon in this period.',
);
