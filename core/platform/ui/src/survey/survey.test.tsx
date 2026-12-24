import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { ColorModeProvider } from '../colorMode.tsx';
import { SurveyStepper, missingAnswers, wrongAnswers, type SurveyAnswers, type SurveySection, type SurveyStepperProps } from './SurveyStepper.tsx';

const sections: SurveySection[] = [
  {
    key: 'about', title: 'About you', description: 'Tell us about yourself',
    questions: [
      { key: 'name', label: 'Name', kind: 'text', required: true, hint: 'Your full name', maxLength: 40 },
      { key: 'bio', label: 'Bio', kind: 'textarea' },
    ],
  },
  {
    key: 'prefs', title: 'Preferences',
    questions: [
      { key: 'channel', label: 'Channel', kind: 'single', required: true, options: ['Email', 'Phone'] },
      { key: 'topics', label: 'Topics', kind: 'multi', required: true, options: ['Yoga', 'Pets'], hint: 'Pick any' },
    ],
  },
  { key: 'final', title: 'Last step', questions: [{ key: 'notes', label: 'Notes', kind: 'text' }] },
];

function Survey({ onSubmit = () => {}, initial = {}, ...rest }: Readonly<Partial<SurveyStepperProps> & { initial?: SurveyAnswers }>) {
  const [answers, setAnswers] = useState<SurveyAnswers>(initial);
  return (
    <ColorModeProvider initial="light">
      <SurveyStepper sections={sections} {...rest} answers={answers} onChange={setAnswers} onSubmit={onSubmit} />
    </ColorModeProvider>
  );
}

describe('missingAnswers', () => {
  it('lists required questions left empty', () => {
    expect(missingAnswers(sections[1]!, {})).toEqual({ channel: 'Please answer Channel', topics: 'Please answer Topics' });
    expect(missingAnswers(sections[1]!, { channel: '  ', topics: [] })).toEqual({ channel: 'Please answer Channel', topics: 'Please answer Topics' });
    expect(missingAnswers(sections[1]!, { channel: 'Email', topics: ['Yoga'] })).toEqual({});
  });
});

describe('SurveyStepper', () => {
  it('shows a picture with an option that has one', async () => {
    const onSubmit = vi.fn();
    const questions = (['single', 'multi'] as const).map((kind) => ({ key: kind, label: `Bike ${kind}`, kind, options: ['Red', 'Blue'], pictures: ['', 'https://cdn.test/blue.jpg'] }));
    const { container } = render(<Survey sections={[{ key: 'b', title: 'Bikes', questions }]} onSubmit={onSubmit} />);
    expect([...container.querySelectorAll('img')].map((i) => i.getAttribute('src'))).toEqual(['https://cdn.test/blue.jpg', 'https://cdn.test/blue.jpg']);
    await userEvent.click(screen.getByRole('radio', { name: 'Blue' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Blue' }));
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    expect(onSubmit).toHaveBeenCalledWith({ single: 'Blue', multi: ['Blue'] });
  });

  it('asks for an address, a phone number, a number and one of a list, and shows how much is answered', async () => {
    const onSubmit = vi.fn();
    const questions: SurveySection['questions'] = [
      { key: 'mail', label: 'Mail', kind: 'email', placeholder: 'you@green.test' }, { key: 'phone', label: 'Phone', kind: 'phone' },
      { key: 'seats', label: 'Seats', kind: 'number', min: 2, max: 9 }, { key: 'city', label: 'City', kind: 'dropdown', options: ['Delhi', 'Pune'] },
      { key: 'day', label: 'Day', kind: 'dropdown', options: ['Sat'], required: true },
    ];
    render(<Survey progress sections={[{ key: 'x', title: 'All', questions }]} initial={{ mail: 'asha', phone: 'call me', seats: 'many', day: 'Sat' }} onSubmit={onSubmit} />);
    expect(screen.getByRole('progressbar', { name: 'Answered' })).toHaveAttribute('aria-valuenow', '80');
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    for (const problem of ['Enter an email address', 'Enter a phone number', 'Enter a number']) expect(screen.getByText(problem)).toBeInTheDocument();
    expect(screen.getByPlaceholderText('you@green.test')).toHaveFocus();
    await userEvent.type(screen.getByLabelText('Mail'), '@green.test');
    await userEvent.clear(screen.getByLabelText('Phone'));
    await userEvent.clear(screen.getByLabelText('Seats'));
    await userEvent.type(screen.getByLabelText('Seats'), '4');
    await userEvent.click(screen.getByRole('combobox', { name: 'City' }));
    expect(screen.getByRole('option', { name: 'No answer' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: 'Pune' }));
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    expect(onSubmit).toHaveBeenCalledWith({ mail: 'asha@green.test', phone: '', seats: '4', city: 'Pune', day: 'Sat' });
    const bounds = (seats: string) => wrongAnswers({ key: 'x', title: 'All', questions }, { seats });
    expect([bounds('1'), bounds('10'), bounds('9')]).toEqual([{ seats: 'Enter 2 or more' }, { seats: 'Enter 9 or less' }, {}]);
    expect(wrongAnswers({ key: 'x', title: 'All', questions: [{ key: 'n', label: 'N', kind: 'number' }] }, { n: '5' })).toEqual({});
  });

  it('asks for a day', async () => {
    const onSubmit = vi.fn();
    render(<Survey sections={[{ key: 'd', title: 'Dates', questions: [{ key: 'day', label: 'Opening day', kind: 'date', required: true }] }]} onSubmit={onSubmit} />);
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    expect(screen.getByText('Please answer Opening day')).toBeInTheDocument();
    const day = screen.getByLabelText(/Opening day/);
    expect(day).toHaveAttribute('type', 'date');
    await userEvent.type(day, '2027-03-04');
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    expect(onSubmit).toHaveBeenCalledWith({ day: '2027-03-04' });
  });

  it('checks each step, moves between steps and submits the answers', async () => {
    let finish: () => void = () => {};
    const onSubmit = vi.fn(() => new Promise<void>((resolve) => { finish = resolve; }));
    render(<Survey onSubmit={onSubmit} submitLabel="Send" />);
    expect(screen.getByRole('heading', { name: 'About you' })).toBeInTheDocument();
    expect(screen.getByText('Tell us about yourself')).toBeInTheDocument();
    expect(screen.getByText('Step 1 of 3')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Back' })).toBeDisabled();

    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(screen.getByText('Please answer Name')).toBeInTheDocument();
    const name = screen.getByRole('textbox', { name: 'Name' });
    expect(name).toHaveFocus();
    await userEvent.type(name, 'Asha');
    expect(screen.queryByText('Please answer Name')).not.toBeInTheDocument();
    expect(screen.getByText('Your full name')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: 'Bio' }), 'Teacher');

    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    const prefs = screen.getByRole('heading', { name: 'Preferences' });
    await waitFor(() => expect(prefs).toHaveFocus());
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(screen.getByText('Please answer Channel')).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'Email' })).toHaveFocus();
    await userEvent.click(screen.getByRole('radio', { name: 'Phone' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Yoga' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Pets' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Pets' }));
    expect(screen.getByRole('checkbox', { name: 'Yoga' })).toBeChecked();
    expect(screen.queryByText('Please answer Topics')).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole('tab', { name: /About you/ }));
    expect(screen.getByRole('textbox', { name: 'Name' })).toHaveValue('Asha');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(screen.getByRole('heading', { name: 'Last step' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(screen.getByRole('heading', { name: 'Preferences' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Last step/ }));

    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(onSubmit).toHaveBeenCalledWith({ name: 'Asha', bio: 'Teacher', channel: 'Phone', topics: ['Yoga'] });
    expect(screen.getByRole('button', { name: 'Submitting…' })).toBeDisabled();
    await act(async () => finish());
    expect(screen.getByRole('button', { name: 'Send' })).toBeEnabled();
  });

  it('shows a failed submit, and can be disabled', async () => {
    const onSubmit = vi.fn().mockRejectedValue(new Error('Could not save the survey'));
    const view = render(<Survey sections={[sections[2]!]} onSubmit={onSubmit} />);
    await userEvent.click(screen.getByRole('button', { name: 'Submit' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not save the survey');
    view.unmount();
    render(<Survey sections={[sections[1]!]} disabled initial={{ channel: 'Email', topics: 'oops' }} />);
    expect(screen.getByRole('radio', { name: 'Email' })).toBeDisabled();
    expect(screen.getByRole('checkbox', { name: 'Yoga' })).not.toBeChecked();
    expect(screen.getByRole('button', { name: 'Submit' })).toBeDisabled();
  });

  it('copes with a required choice that offers nothing, and with leaving mid-step', async () => {
    const view = render(<Survey sections={[{ key: 's', title: 'Odd', questions: [{ key: 'pick', label: 'Pick', kind: 'single', required: true }] }, sections[2]!]} initial={{ pick: [] }} />);
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(screen.getByText('Please answer Pick')).toBeInTheDocument();
    view.unmount();
    const second = render(<Survey sections={[sections[2]!, sections[2]!]} />);
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    second.unmount();
    await act(() => new Promise((resolve) => requestAnimationFrame(() => resolve(undefined))));
  });

  it('stacks the steps on phones', () => {
    vi.spyOn(window, 'matchMedia').mockImplementation((query: string) => ({ matches: /max-width/.test(query), media: query, addEventListener: () => {}, removeEventListener: () => {}, addListener: () => {}, removeListener: () => {} }) as unknown as MediaQueryList);
    const view = render(<Survey />);
    expect(view.container.querySelector('.MuiStepper-vertical')).not.toBeNull();
  });
});
