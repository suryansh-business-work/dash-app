// Scene and word times, read from the voice: script.json for the lines, captions.json (Whisper) for the words.
import script from '../script.json';
import captions from './captions.json';

export const L = script.lines.map((line) => line.at);
export const DURATION = script.duration;

/** When `word` is said in line `line`. */
export const w = (line: number, word: string) =>
  captions[line].words.find((x) => x.w.toLowerCase().startsWith(word.toLowerCase()))?.s ?? L[line];

export const IDEA = L[3] - 0.4;
export const BUILD = L[6] - 0.4;
export const RUN = L[10] - 0.3;
export const CONTROL = L[14] - 0.4;
export const CTA = L[16] - 0.5;
