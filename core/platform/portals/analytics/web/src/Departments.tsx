import { Dashboard } from './Dashboards.tsx';
import type { DepartmentArea } from './api.ts';

const page = (area: DepartmentArea, description: string, empty: string) => function DepartmentPage({ title }: Readonly<{ title: string }>) {
  return <Dashboard title={title} area={area} description={description} empty={empty} told="records" />;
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
export const Money = page(
  'money',
  'What became of the payments you took: tax, what the payment provider kept, refunds and payouts, and what is left. From the payments, refunds and payouts in Finance.',
  'No payment was taken and nothing was paid back or out in this period.',
);
export const Customers = page(
  'customers',
  'New and active customers, who bought once or more, which city they live in and how complete their profiles are. Nobody is named. From the customers of the shop.',
  'The shop has told nothing about customers yet.',
);
export const Messages = page(
  'messages',
  'Email, WhatsApp and SMS: what arrived and was read, what it cost per purpose, and what one message costs. From the messages in Communications.',
  'No message was written in this period.',
);
export const Campaigns = page(
  'campaigns',
  'How campaigns do on each channel: delivered, read, clicked and failed, and what was spent on them. From the campaigns in Marketing.',
  'No campaign was made and nobody was written to in this period.',
);
export const Content = page(
  'content',
  'How much of the planned content and of the social posts gets published, where it stops on the way, and how long it takes. From the content plan and the posts in Marketing.',
  'No content was planned in this period.',
);
export const ManualTests = page(
  'manual',
  'Runs of test cases by hand: how many ran and finished, the pass rate, failed and blocked cases, what is still left, and per environment. From the manual runs in Tests.',
  'No manual run was started in this period.',
);
export const AutomatedTests = page(
  'automated',
  'Runs your CI reported: how many passed, failed and flaky tests, how long they take, and the newest coverage of each project against the period before. From the test runs in Tests.',
  'No run was reported in this period. Connect your CI in Tests.',
);
export const SocialAccounts = page(
  'social',
  'Followers of your social accounts and what they gained, and the likes, comments, shares and views of the posts written in the period, by network. From the social accounts and posts in Marketing.',
  'No social account is connected in Marketing yet.',
);
export const AppErrors = page(
  'errors',
  'Which release of your apps brought new errors, how often they happened, what is solved and what came back. From the errors in Tech.',
  'No new error was seen in this period.',
);
export const Safety = page(
  'safety',
  'Sign-in checks that failed, exceptions people asked for, and accounts people asked to delete. Nobody is named. From Tech.',
  'Nothing of this happened in this period.',
);
export const StoredFiles = page(
  'files',
  'How much space files take in every portal, which kinds they are, and how much was added. Names of files are not kept. From the files every portal tells about.',
  'No file is stored yet.',
);
