/** Contests that are ready to start from; every word of them can change. */
import { newChoice, newContest, newQuestion, type ContestInput } from './api.ts';

type Start = { label: string; about: string; contest: () => ContestInput };
const options = (...texts: string[]) => texts.map(newChoice);

export const STARTS: Record<string, Start> = {
  quiz: {
    label: 'Product quiz', about: 'Three places win; right answers show after each question.',
    contest: () => ({
      ...newContest('quiz'), name: 'How well do you know us?', about: 'A few quick questions. The best three win.',
      questions: [
        { ...newQuestion(), text: 'In which year did we start?', options: options('2015', '2018', '2021') },
        { ...newQuestion(), text: 'Which of these do we not offer?', options: options('One', 'Two', 'Three') },
      ],
      rewards: [{ from: 1, to: 1, title: 'First prize', about: '' }, { from: 2, to: 3, title: 'A small gift', about: '' }],
    }),
  },
  weekly: {
    label: 'Weekly quiz with a draw', about: 'Everybody with at least 60% of the points is in the draw.',
    contest: () => ({ ...newContest('quiz'), name: 'Quiz of the week', winner: 'draw', winners: 1, drawFrom: 60, reveal: 'end', rewards: [{ from: 1, to: 1, title: 'Prize of the week', about: '' }] }),
  },
  next: {
    label: 'What should we do next?', about: 'A poll without winners; people see the counts after their answer.',
    contest: () => ({ ...newContest('poll'), name: 'What should we do next?', winner: 'none', questions: [{ ...newQuestion(), text: 'What would you like to see next?', options: options('Something new', 'More of the same', 'Longer opening hours') }] }),
  },
  favourite: {
    label: 'Pick the favourite', about: 'One vote each; the counts stay hidden until it ends.',
    contest: () => ({ ...newContest('vote'), name: 'Pick your favourite', results: 'end', questions: [{ ...newQuestion(), text: 'Which one is your favourite?', options: options('First', 'Second', 'Third') }] }),
  },
  stars: {
    label: 'Rate our range', about: 'One to five stars for each of several things.',
    contest: () => ({ ...newContest('rating'), name: 'Rate our range', winner: 'none', questions: [{ ...newQuestion(), text: 'How do you like them?', options: options('First', 'Second', 'Third') }] }),
  },
  draw: {
    label: 'Prize draw', about: 'People enter with their address; the winners are drawn by chance.',
    contest: () => ({ ...newContest('draw'), name: 'Prize draw', about: 'Enter and win.', winners: 1, rewards: [{ from: 1, to: 1, title: 'The prize', about: '' }] }),
  },
};
