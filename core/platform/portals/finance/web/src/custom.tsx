import { type CustomSections, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import { Access } from './Access.tsx';
import { Alerts } from './Alerts.tsx';
import { BankChecks } from './BankChecks.tsx';
import { Bills } from './Bills.tsx';
import { Budgets } from './Budgets.tsx';
import { Cancellations } from './Cancellations.tsx';
import { RightsProvider, useManager } from './common.tsx';
import { Company } from './Company.tsx';
import { Deductions } from './Deductions.tsx';
import { ExpenseDashboard } from './ExpenseDashboard.tsx';
import { myAccessPath } from './desk.ts';
import { DocSettings } from './DocSettings.tsx';
import { Expenses } from './Expenses.tsx';
import { ExpenseSettings } from './ExpenseSettings.tsx';
import { FailedPayments } from './FailedPayments.tsx';
import { Gateway } from './Gateway.tsx';
import { History } from './History.tsx';
import { Invoices } from './Invoices.tsx';
import { Ledger } from './Ledger.tsx';
import { OrderRefunds } from './OrderRefunds.tsx';
import { PayeeAccounts } from './PayeeAccounts.tsx';
import { Payees } from './Payees.tsx';
import { Payments } from './Payments.tsx';
import { Payouts } from './Payouts.tsx';
import { Payroll } from './Payroll.tsx';
import { ProfitCalculator } from './ProfitCalculator.tsx';
import { Rates } from './Rates.tsx';
import { Receivables } from './Receivables.tsx';
import { Reconcile } from './Reconcile.tsx';
import { Recurring } from './Recurring.tsx';
import { Refunds } from './Refunds.tsx';
import { RentalDesk } from './RentalDesk.tsx';
import { Rentals } from './Rentals.tsx';
import { RoundOffs } from './RoundOffs.tsx';
import { Salaries } from './Salaries.tsx';
import { SendMoney } from './SendMoney.tsx';
import { Startup } from './Startup.tsx';
import { ThisMonth } from './ThisMonth.tsx';
import { Trace } from './Trace.tsx';
import { Withdrawals } from './Withdrawals.tsx';

export const PAGES: CustomSections = {
  budgets: Budgets,
  month: ThisMonth,
  company: Company,
  receivables: Receivables,
  recurring: Recurring,
  bills: Bills,
  'payee-accounts': PayeeAccounts,
  startup: Startup,
  cancellations: Cancellations,
  'expense-dashboard': ExpenseDashboard,
  payments: Payments,
  'failed-payments': FailedPayments,
  refunds: Refunds,
  'order-refunds': OrderRefunds,
  reconcile: Reconcile,
  invoices: Invoices,
  trace: Trace,
  documents: DocSettings,
  history: History,
  'round-offs': RoundOffs,
  payouts: Payouts,
  withdrawals: Withdrawals,
  payees: Payees,
  'bank-checks': BankChecks,
  'send-money': SendMoney,
  payroll: Payroll,
  salaries: Salaries,
  'rental-desk': RentalDesk,
  rentals: Rentals,
  ledger: Ledger,
  expenses: Expenses,
  'expense-settings': ExpenseSettings,
  'profit-calculator': ProfitCalculator,
  rates: Rates,
  gateway: Gateway,
  deductions: Deductions,
  alerts: Alerts,
  access: Access,
};

/** A page for this person: someone who may only read Finance is told so, and gets no buttons that change things. */
function withRights(Page: CustomSections[string]): CustomSections[string] {
  return function Section(props) {
    const { org } = usePortal();
    const manager = useManager();
    const mine = useApi<{ readOnly: boolean }>(manager ? null : myAccessPath(org.slug));
    const reads = mine.data?.readOnly === true;
    // Nothing that changes things is offered before the answer is known; without an answer the server decides.
    const writes = manager || mine.data?.readOnly === false || !!mine.error;
    return (
      <RightsProvider value={writes}>
        {reads && <Alert severity="info" sx={{ mb: 2 }}>You can read Finance but not change it. Ask an owner or admin for more.</Alert>}
        <Page {...props} />
      </RightsProvider>
    );
  };
}

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = Object.fromEntries(Object.entries(PAGES).map(([id, Page]) => [id, withRights(Page)]));
