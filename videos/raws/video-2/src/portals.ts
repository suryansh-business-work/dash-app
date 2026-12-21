// The 27 portals of core/platform/catalog/apps.json, with features taken from their summaries. `at` is when the
// narrator reaches the card.
import {C} from '../../video-1/src/kit';

export type Portal = {id: string; name: string; does: string[]; at: number};
export type Group = {name: string; color: string; from: number; to: number; tagline: string; columns: number; portals: Portal[]};

const p = (id: string, name: string, at: number, ...does: string[]): Portal => ({id, name, at, does});

export const GROUPS: Group[] = [
  {name: 'Growth', color: C.pink, from: 17.2, to: 31.8, tagline: 'Win customers, then sell to them', columns: 4, portals: [
    p('crm', 'CRM', 17.9, 'Leads, deals, contacts', 'Lead quality scoring', 'Calls, reminders, broadcasts'),
    p('marketing', 'Marketing', 21.7, 'Campaigns and audiences', 'Social posts with approval', 'Coupons and short links'),
    p('website', 'Website', 26.5, 'Sites, pages and blog', 'Careers and forms', 'Newsletter subscribers'),
    p('communications', 'Communications', 27.3, 'Email, SMS, WhatsApp', 'Templates and queue', 'Sign-in codes and calls'),
    p('ecomm', 'Online shop', 28.1, 'Products and stock', 'Orders and returns', 'Shipping, tax, loyalty'),
    p('agents', 'Agents', 28.9, 'WhatsApp bots on a canvas', 'Watch chats live', 'Take over from the bot'),
    p('bookings', 'Bookings', 29.7, 'Classes and appointments', 'Tickets and check-in', 'Waiting lists, reminders'),
  ]},
  {name: 'Operations', color: C.green, from: 31.8, to: 42.6, tagline: 'Money, contracts and customer care', columns: 2, portals: [
    p('finance', 'Finance', 33.0, 'Invoices, expenses, budgets', 'Ledger, payments, payouts', 'Payroll and money alerts'),
    p('legal', 'Legal', 36.9, 'Contracts with signing', 'Policies and acceptance logs', 'Grievances and compliance'),
    p('support', 'Support', 38.6, 'Tickets and callbacks', 'Live chat and FAQs', 'First-reply times'),
    p('client', 'Client', 40.3, 'Projects and milestones', 'Invoices and payments', 'Results for your clients'),
  ]},
  {name: 'People', color: C.violet, from: 42.6, to: 49.2, tagline: 'Your team, from hire to exit', columns: 3, portals: [
    p('hr', 'HR', 43.4, 'Hiring and org chart', 'Leave and attendance', 'Payroll with payslips'),
    p('employee', 'Employee', 45.0, 'My record and payslips', 'Leave and expense claims', 'Requests and team calendar'),
    p('tracker', 'Time tracker', 46.7, 'Work hours from a desktop app', 'Approvals and live view', 'Billing by project'),
  ]},
  {name: 'Product', color: '#6fc3ff', from: 49.2, to: 56.8, tagline: 'Build, ship and look after software', columns: 3, portals: [
    p('tech', 'Tech', 50.0, 'Issues, releases, incidents', 'Domains, SSL, backups', 'Feature flags'),
    p('developers', 'Developers', 51.6, 'API clients and keys', 'Request logs', 'Webhooks'),
    p('tests', 'Tests', 52.8, 'Test cases on a board', 'Bugs grouped by error', 'Release confidence'),
    p('localization', 'Localization', 53.8, 'Languages and texts', 'AI translation', 'Your own wording'),
    p('mcp', 'MCP', 54.8, 'Connect Claude, ChatGPT', 'Connected apps and tools', 'Log of every call'),
  ]},
  {name: 'Workspace', color: C.amber, from: 56.8, to: 66.2, tagline: 'Run the whole organization', columns: 4, portals: [
    p('admin', 'Admin', 57.9, 'Members and access', 'Roles and approvals', 'Branding and locations'),
    p('analytics', 'Analytics', 58.7, 'Events, funnels, retention', 'Revenue and costs', 'Goals and reports'),
    p('logs', 'Logs', 59.7, 'Audit trail of every change', 'Errors and blocked requests', 'Alert rules'),
    p('ai', 'AI', 60.6, 'Prompts and agents', 'Model usage and cost', 'Spending limits'),
    p('integrations', 'Integrations', 61.4, 'WhatsApp, SMS, email', 'Calling, social, maps', 'Connect once, used by all'),
    p('uploads', 'Uploads', 62.4, 'One file library', 'Upload links', 'Image tools and rules'),
    p('workflows', 'Workflows', 63.0, 'Steps with AI on a canvas', 'Approvals and schedules', 'Every run kept'),
    p('intel', 'Intelligence', 63.9, 'Ask in plain words', 'Answers with sources', 'Changes need approval'),
  ]},
];
