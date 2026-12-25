import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { BudgetCard } from './Budget.tsx';
import { API, budget, show } from './fixtures.ts';

describe('The monthly budget of the organization', () => {
  it('says there is none, and sets one', async () => {
    const api = mockApi({ [`POST ${API}/limits/budget`]: budget() });
    const onChanged = vi.fn();
    show(<BudgetCard budget={budget({ limitUsd: null, state: 'unlimited' })} stops onChanged={onChanged} />);
    expect(screen.getByText('No budget is set. Only the allowances below stop AI.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Set a budget' }));
    const dialog = within(screen.getByRole('dialog'));
    await userEvent.type(dialog.getByLabelText('USD per month'), '-5');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Enter 0 or more.')).toBeInTheDocument();
    await userEvent.clear(dialog.getByLabelText('USD per month'));
    await userEvent.type(dialog.getByLabelText('USD per month'), '50');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Budget saved.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/limits/budget`)[0]?.body).toEqual({ limitUsd: 50, warnPercent: 80 });
    expect(onChanged).toHaveBeenCalledTimes(1);
  });

  it('shows how much is used, and takes it away', async () => {
    const api = mockApi({ [`POST ${API}/limits/budget`]: budget({ limitUsd: null }) });
    show(<BudgetCard budget={budget()} stops onChanged={() => {}} />);
    expect(screen.getByText('$5.00 of $20.00')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: '25% of the budget used' })).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Change the budget' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Change the budget' }));
    const dialog = within(screen.getByRole('dialog'));
    await userEvent.clear(dialog.getByLabelText('USD per month'));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The budget is taken away.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/limits/budget`)[0]?.body).toEqual({ limitUsd: null, warnPercent: 80 });
  });

  it('warns when little or nothing is left', () => {
    mockApi({});
    const { unmount } = show(<BudgetCard budget={budget({ state: 'near', percent: 85 })} stops onChanged={() => {}} />);
    expect(screen.getByRole('alert')).toHaveTextContent('The budget is nearly used up.');
    unmount();
    show(<BudgetCard budget={budget({ state: 'reached', percent: 130 })} stops onChanged={() => {}} />);
    expect(screen.getByRole('alert')).toHaveTextContent('AI has stopped for everybody');
  });
});
