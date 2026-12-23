import { mockApi } from '@dashapp/platform-ui/testing';
import { render, screen } from '@testing-library/react';
import { AppFiles, DownloadPage, Downloads } from './Downloads.tsx';
import { at, click, consentText, device, file, nobody, open, release, tracked } from './test/fixtures.ts';

const FILES = 'GET /api/device/releases';
const RELEASES = { releases: [
  release({ files: [file(), file({ arch: 'riscv', url: 'https://files.example.com/r', sha256: '', size: 0 })] }),
  release({ version: '1.1.0', notes: '', publishedAt: null, files: [file({ platform: 'darwin', arch: 'universal', name: 'tt.dmg', url: 'https://files.example.com/tt.dmg' })] }),
] };
const WINDOWS = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)';

test('finds the file for this computer, and shows the others', async () => {
  mockApi({ [FILES]: RELEASES });
  render(<AppFiles userAgent={WINDOWS} />);
  expect(await screen.findByRole('link', { name: 'Download for Windows, 64-bit (Intel, AMD)' })).toHaveAttribute('href', 'https://files.example.com/tt-1.2.0.exe');
  expect(screen.getByRole('link', { name: 'Download for Windows, riscv' })).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Windows (this computer)' })).toHaveAttribute('aria-pressed', 'true');
  click('Windows (this computer)');
  click('macOS');
  expect(screen.getByRole('link', { name: 'Download for macOS, Every processor' })).toBeInTheDocument();
  expect(screen.getByText('Version 1.1.0')).toBeInTheDocument();
  expect(screen.getByText(/^Screen Recording, for screenshots/)).toBeInTheDocument();
  click('Linux');
  expect(screen.getByText('There is no file for this system yet.')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'tt.dmg' })).toBeInTheDocument();
});

test('a phone finds its own app and what the system lets it record, and no release is no error', async () => {
  mockApi({ [FILES]: { releases: [] } });
  const phone = render(<AppFiles userAgent="Mozilla/5.0 (Linux; Android 16)" />);
  expect(await screen.findByRole('button', { name: 'Android (this phone)' })).toHaveAttribute('aria-pressed', 'true');
  expect(screen.getByText(/^Screen capture, asked each time you start/)).toBeInTheDocument();
  click('iPhone');
  expect(screen.getByText(/^Nothing. iPhone lets no app see the screen/)).toBeInTheDocument();
  expect(screen.queryByText('All versions')).toBeNull();
  phone.unmount();
  render(<AppFiles userAgent="Mozilla/5.0 (PlayStation 5)" />);
  expect(await screen.findByText(/^The app runs on computers and phones/)).toBeInTheDocument();
});

test('the public page needs nobody signed in', async () => {
  const api = mockApi({ [FILES]: RELEASES });
  render(<DownloadPage />);
  expect(screen.getByRole('heading', { level: 1, name: 'Get the Time Tracker' })).toBeInTheDocument();
  expect(await screen.findByText('All versions')).toBeInTheDocument();
  expect(api.calls.map((c) => c.path)).toEqual(['/api/device/releases']);
});

test('says what is missing before the first session', async () => {
  const view = open(<Downloads title="Get the app" />, nobody({ login: 'acme' }), { [FILES]: RELEASES });
  expect(await screen.findByText(/^An owner or admin of Acme Corp gives it/)).toBeInTheDocument();
  expect(screen.getAllByTitle('To do')).toHaveLength(3);
  expect(screen.getByText('acme')).toBeInTheDocument();
  view.unmount();
  open(<Downloads title="Get the app" />, tracked({ devices: [device()], consent: { ...consentText(), acceptedAt: at('2026-03-02'), nameRequired: false } }), { [FILES]: RELEASES });
  expect(await screen.findAllByTitle('Done')).toHaveLength(3);
  expect(screen.queryByText(/^When the app asks for your organization/)).toBeNull();
});
