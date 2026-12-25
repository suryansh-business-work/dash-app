import { mockApi, record } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { InstallLog, InstallLogLine, InstallsImport } from './api.ts';
import { AppDownloads, importLine, logDays } from './AppDownloads.tsx';
import { API, board, emptyPage, M, member, show, tile, toast, window2 } from './fixtures.ts';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const seen: InstallsImport = { days: 2, first: '2026-11-01', last: '2026-11-02', platforms: ['ios'], installs: 1200, replaced: 1, problems: [], wrong: 0 };
const FILE = 'day,installs\n2026-11-01,1200';
const IMPORT = `POST ${API}/installs/import`;
const line = (over: Partial<InstallLogLine> = {}): InstallLogLine => ({
  at: '2026-12-05T10:00:00Z', via: 'key', by: 'Shop app', ok: true, source: 'Shop app', sourceId: 'app', days: 1, first: '2026-12-04', last: '2026-12-04', installs: 42, problem: '', ...over,
});
const log = (items: InstallLogLine[], total = items.length): InstallLog => ({ total, page: 1, pageSize: 2, items });
const LOG = `GET ${API}/installs/log`;
const routes = {
  [LOG]: log([line()]),
  [`GET ${API}/board/installs`]: { window: window2, board: board([tile('installs-store', 'Downloads', 1200, 600)]) },
  [`GET ${API}/notes`]: { window: window2, notes: [] },
  [`GET ${API}/installs/missing`]: { days: ['2026-12-01', '2026-12-02'] },
  [`GET ${M}/sources`]: { ...emptyPage, items: [record({ name: 'Shop app' }, { id: 'app' })], total: 1 },
};
const openImport = async () => {
  await userEvent.click(await screen.findByRole('button', { name: 'Bring in a file' }));
  const dialog = within(await screen.findByRole('dialog', { name: 'Bring in past downloads' }));
  return {
    dialog,
    check: () => userEvent.click(dialog.getByRole('button', { name: 'Check the file' })),
    pick: async (field: string, option: string) => {
      await userEvent.click(dialog.getByRole('combobox', { name: field }));
      await userEvent.click(await screen.findByRole('option', { name: option }));
    },
  };
};
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('AppDownloads', () => {
  it('says what a file holds', () => {
    expect(importLine(seen)).toBe('1,200 downloads on 2 days, from 2026-11-01 to 2026-11-02. 1 of them already have numbers, which are replaced.');
    expect(importLine({ ...seen, days: 1, last: '2026-11-01', replaced: 0 })).toBe('1,200 downloads on 1 day, from 2026-11-01 to 2026-11-01.');
    expect(importLine({ ...seen, days: 0, first: null, last: null })).toBe('This file has no line that can be used.');
  });

  it('checks a file first and then brings it in', async () => {
    const api = mockApi({ ...routes, [IMPORT]: seen });
    show(<AppDownloads title="App downloads" />);
    expect(await screen.findByLabelText('Downloads')).toHaveTextContent('+100% vs the period before');
    expect(await screen.findByText('2 of the last 31 days have no number yet: 2026-12-01, 2026-12-02.')).toBeInTheDocument();
    const { dialog, check, pick } = await openImport();
    await check();
    for (const text of ['Choose the app', 'Choose a file or paste its lines']) expect(await dialog.findByText(text)).toBeInTheDocument();
    expect(api.to(IMPORT)).toHaveLength(0);
    await pick('App', 'Shop app');
    fireEvent.change(dialog.getByLabelText('File of downloads'), { target: { files: [] } });
    await userEvent.upload(dialog.getByLabelText('File of downloads'), new File([FILE], 'numbers.csv', { type: 'text/csv' }));
    await waitFor(() => expect(dialog.getByRole('textbox', { name: 'Lines of the file' })).toHaveValue(FILE));
    await check();
    expect(await dialog.findByRole('status')).toHaveTextContent('1,200 downloads on 2 days');
    // Another platform makes it another file: it is checked again.
    await pick('Platform', 'Android');
    expect(dialog.queryByRole('status')).not.toBeInTheDocument();
    await check();
    await userEvent.click(await dialog.findByRole('button', { name: 'Bring them in' }));
    await toast('1,200 downloads brought in.');
    expect(api.to(IMPORT).map((c) => c.body)).toEqual([
      { source: 'app', platform: 'ios', file: FILE, preview: true },
      { source: 'app', platform: 'android', file: FILE, preview: true },
      { source: 'app', platform: 'android', file: FILE, preview: false },
    ]);
    await gone();
    expect(api.to(`GET ${API}/board/installs`)).toHaveLength(2);
    expect(api.to(`GET ${API}/installs/missing`)).toHaveLength(2);
  });

  it('names the wrong lines and does not bring them in', async () => {
    const days = Array.from({ length: 9 }, (_, i) => `2026-12-0${i + 1}`);
    const answers: InstallsImport[] = [
      { ...seen, wrong: 1, problems: [{ line: 4, problem: 'Use a day like 2026-12-31.' }] },
      { ...seen, wrong: 2, problems: [{ line: 4, problem: 'x' }, { line: 5, problem: 'y' }] },
      { ...seen, days: 0, first: null, last: null },
    ];
    mockApi({ ...routes, [`GET ${API}/installs/missing`]: { days }, [IMPORT]: () => answers.shift() });
    show(<AppDownloads title="App downloads" />);
    expect(await screen.findByText(/^9 of the last 31 days .* and more\.$/)).toBeInTheDocument();
    const { dialog, check, pick } = await openImport();
    await pick('App', 'Shop app');
    for (const text of ['1 line is wrong. Correct it and check again.Line 4: Use a day like 2026-12-31.', '2 lines are wrong.', 'This file has no line that can be used.']) {
      await userEvent.type(dialog.getByRole('textbox', { name: 'Lines of the file' }), 'x');
      await check();
      expect(await dialog.findByRole('status')).toHaveTextContent(text);
    }
    expect(dialog.queryByRole('button', { name: 'Bring them in' })).not.toBeInTheDocument();
    const broken = new File(['x'], 'numbers.csv', { type: 'text/csv' });
    broken.text = () => Promise.reject(new Error('The file is gone'));
    await userEvent.upload(dialog.getByLabelText('File of downloads'), broken);
    await toast('The file is gone');
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone();
  });

  it('lists how the numbers came in, and why a try was turned away', async () => {
    const api = mockApi({
      ...routes,
      [LOG]: (call: { query: URLSearchParams }) => (call.query.get('page') === '2'
        ? log([line({ via: 'assistant', by: '', source: '', ok: true, days: 0, first: null, last: null, installs: null })], 3)
        : log([
          line({ via: 'file', by: 'a@b.co', first: '2026-12-01', last: '2026-12-07', installs: 1200 }),
          line({ ok: false, problem: 'Use a day like 2026-12-31.', days: null, first: null, last: null, installs: null }),
        ], 3)),
    });
    show(<AppDownloads title="App downloads" />);
    const table = within(await screen.findByRole('table', { name: 'How the numbers came in' }));
    expect(table.getByText('File · a@b.co')).toBeInTheDocument();
    expect(table.getByText('2026-12-01 to 2026-12-07')).toBeInTheDocument();
    expect(table.getByText('1,200')).toBeInTheDocument();
    expect(table.getByText('Taken')).toBeInTheDocument();
    expect(table.getByText('Turned away: Use a day like 2026-12-31.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    expect(await screen.findByText('Assistant')).toBeInTheDocument();
    expect(api.to(LOG).map((c) => c.query.get('page'))).toEqual(['1', '2']);
  });

  it('says when nothing has come in yet, and keeps the log from members', async () => {
    mockApi({ ...routes, [LOG]: log([]) });
    const { unmount } = show(<AppDownloads title="App downloads" />);
    expect(await screen.findByText('No numbers have come in yet.')).toBeInTheDocument();
    unmount();
    const api = mockApi(routes);
    show(<AppDownloads title="App downloads" />, member);
    expect(await screen.findByLabelText('Downloads')).toBeInTheDocument();
    expect(screen.queryByText('How the numbers came in')).not.toBeInTheDocument();
    expect(api.to(LOG)).toHaveLength(0);
  });

  it('names the days of a line of the log', () => {
    expect(logDays({ first: null, last: null })).toBe('—');
    expect(logDays({ first: '2026-12-01', last: '2026-12-01' })).toBe('2026-12-01');
    expect(logDays({ first: '2026-12-01', last: '2026-12-03' })).toBe('2026-12-01 to 2026-12-03');
  });

  it('says when no day is missing, and shows members only the numbers', async () => {
    const api = mockApi({ ...routes, [`GET ${API}/installs/missing`]: { days: [] } });
    const { unmount } = show(<AppDownloads title="App downloads" />);
    expect(await screen.findByText('Every one of the last 31 days has a number.')).toBeInTheDocument();
    unmount();
    show(<AppDownloads title="App downloads" />, member);
    expect(await screen.findByLabelText('Downloads')).toBeInTheDocument();
    expect(screen.queryByText('Numbers of the app stores')).not.toBeInTheDocument();
    expect(api.to(`GET ${API}/installs/missing`)).toHaveLength(1);
  });
});
